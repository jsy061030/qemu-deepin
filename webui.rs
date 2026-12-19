// Deepin 25 QEMU WebUI: local web control panel + Windows system tray icon.
// Single-file Rust (std only) Windows GUI app: serves an embedded web UI on 127.0.0.1,
// lists physical partitions, starts/stops the QEMU VM using a selectable Linux partition
// (read-only backing) + qcow2 overlay, and extracts kernel/initrd through deepin-boot.exe.
#![windows_subsystem = "windows"]

use std::ffi::{c_void, OsStr};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PROCESS_SET_INFORMATION: u32 = 0x0200;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PROCESS_TERMINATE: u32 = 0x0001;
const STILL_ACTIVE: u32 = 259;
const BASE_PORT: u16 = 17890;
static SERVER_PORT: AtomicU16 = AtomicU16::new(0);
const HTML: &str = include_str!("webui.html");

// Interactive serial terminal state (ttyS1 root shell, QEMU chardev TCP port 5517)
struct TermState {
    buf: Vec<u8>,
    total: u64,
}
static TERM: Mutex<TermState> = Mutex::new(TermState { buf: Vec::new(), total: 0 });
static TERM_WRITER: Mutex<Option<TcpStream>> = Mutex::new(None);

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            match chars.peek() {
                Some('[') => {
                    chars.next();
                    while let Some(c2) = chars.next() {
                        if c2.is_ascii_alphabetic() || c2 == '~' { break; }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(c2) = chars.next() {
                        if c2 == '\u{07}' { break; }
                        if c2 == '\u{1b}' { if chars.peek() == Some(&'\\') { chars.next(); } break; }
                    }
                }
                _ => { chars.next(); }
            }
            continue;
        }
        if c == '\r' { continue; }
        if c == '\n' || c == '\t' || (c >= ' ' && c != '\u{7f}') { out.push(c); }
    }
    out
}
fn term_thread() {
    loop {
        let conn = TcpStream::connect_timeout(&"127.0.0.1:5517".parse().unwrap(), Duration::from_millis(300));
        let mut rd = match conn {
            Ok(s) => {
                let _ = s.set_read_timeout(None);
                if let Ok(cl) = s.try_clone() {
                    let mut g = TERM_WRITER.lock().unwrap();
                    *g = Some(cl);
                    // Wake the shell so a fresh prompt is printed to the newly connected client.
                    if let Some(w) = g.as_mut() { let _ = w.write_all(b"\n"); }
                }
                s
            }
            Err(_) => { thread::sleep(Duration::from_millis(350)); continue; }
        };
        let mut tmp = [0u8; 4096];
        loop {
            match rd.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let s = String::from_utf8_lossy(&tmp[..n]).to_string();
                    let clean = strip_ansi(&s);
                    if !clean.is_empty() {
                        let mut st = TERM.lock().unwrap();
                        st.buf.extend_from_slice(clean.as_bytes());
                        st.total += clean.as_bytes().len() as u64;
                        let max = 200_000usize;
                        if st.buf.len() > max {
                            let cut = st.buf.len() - max;
                            st.buf.drain(..cut);
                        }
                    }
                }
            }
        }
        *TERM_WRITER.lock().unwrap() = None;
        thread::sleep(Duration::from_millis(250));
    }
}
fn term_input(bytes: &[u8]) -> Result<(), String> {
    let mut guard = TERM_WRITER.lock().unwrap();
    let stream = guard.as_mut().ok_or_else(|| "串口终端未连接（虚拟机可能未运行）".to_string())?;
    for &b in bytes {
        if stream.write_all(&[b]).is_err() {
            *guard = None;
            return Err("写入串口失败".into());
        }
        // Pace characters so the emulated 16550 UART FIFO does not drop bytes.
        if b != 0x03 { thread::sleep(Duration::from_millis(3)); }
    }
    let _ = stream.flush();
    Ok(())
}
fn term_json(after: u64) -> String {
    let st = TERM.lock().unwrap();
    let base = st.total.saturating_sub(st.buf.len() as u64);
    let start = if after <= base { 0usize } else { (after - base).min(st.buf.len() as u64) as usize };
    let slice = if start < st.buf.len() { &st.buf[start..] } else { &st.buf[0..0] };
    let data = String::from_utf8_lossy(slice).to_string();
    format!(r#"{{"offset":{},"next":{},"data":"{}"}}"#, base, st.total, esc(&data))
}

// ---------------------------------------------------------------- Win32 FFI
#[repr(C)]
struct PROCESS_POWER_THROTTLING_STATE {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}
#[repr(C)]
struct POINT {
    x: i32,
    y: i32,
}
#[repr(C)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}
#[repr(C)]
struct NOTIFYICONDATAW {
    cb_size: u32,
    hwnd: *mut c_void,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: *mut c_void,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    u_version: u32,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: GUID,
    h_balloon_icon: *mut c_void,
}
#[repr(C)]
struct WNDCLASSW {
    style: u32,
    lpfn_wnd_proc: unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: *mut c_void,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    h_br_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}
#[repr(C)]
struct MSG {
    hwnd: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: POINT,
    l_private: u32,
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
    fn GetExitCodeProcess(h: *mut c_void, code: *mut u32) -> i32;
    fn TerminateProcess(h: *mut c_void, code: u32) -> i32;
    fn SetProcessInformation(h: *mut c_void, class: i32, info: *mut c_void, size: u32) -> i32;
    fn SetPriorityClass(h: *mut c_void, class: u32) -> i32;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}
#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(wc: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        ex: u32, class: *const u16, title: *const u16, style: u32,
        x: i32, y: i32, w: i32, h: i32,
        parent: *mut c_void, menu: *mut c_void, inst: *mut c_void, param: *mut c_void,
    ) -> *mut c_void;
    fn DefWindowProcW(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize;
    fn GetMessageW(msg: *mut MSG, hwnd: *mut c_void, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const MSG) -> i32;
    fn DispatchMessageW(msg: *const MSG) -> isize;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn LoadIconW(inst: *mut c_void, name: *const u16) -> *mut c_void;
    fn CreatePopupMenu() -> *mut c_void;
    fn AppendMenuW(menu: *mut c_void, flags: u32, id: usize, text: *const u16) -> i32;
    fn TrackPopupMenu(menu: *mut c_void, flags: u32, x: i32, y: i32, reserved: i32, hwnd: *mut c_void, rect: *const c_void) -> i32;
    fn DestroyMenu(menu: *mut c_void) -> i32;
    fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    fn GetCursorPos(pt: *mut POINT) -> i32;
    fn PostMessageW(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> i32;
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(msg: u32, data: *const NOTIFYICONDATAW) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
fn now_str() -> String {
    // local time is not essential in logs; keep a readable UTC+8-ish from unix time
    let secs = now_ms() / 1000;
    let days = secs / 86400;
    let rem = secs % 86400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // civil date from days since 1970 (UTC)
    let z = days as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", yr, mo, d, h, m, s)
}

// ---------------------------------------------------------------- helpers / processes
fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("."))
}
fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}
fn hidden(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null())
}
fn run_capture(cmd: &mut Command) -> Result<(i32, String, String), String> {
    let out = hidden(cmd).stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| format!("spawn failed: {}", e))?;
    Ok((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    ))
}
fn pid_alive(pid: u32) -> bool {
    if pid == 0 { return false; }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() { return false; }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE
    }
}
fn kill_pid(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() { return false; }
        let ok = TerminateProcess(h, 1) != 0;
        CloseHandle(h);
        ok
    }
}
fn tune_process(pid: u32) {
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h.is_null() { return; }
        let mut st = PROCESS_POWER_THROTTLING_STATE { version: 1, control_mask: 1, state_mask: 0 };
        SetProcessInformation(h, 4, &mut st as *mut _ as *mut c_void, std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32);
        SetPriorityClass(h, 0x8000); // ABOVE_NORMAL_PRIORITY_CLASS
        CloseHandle(h);
    }
}
fn open_browser(port: u16) {
    let url = format!("http://127.0.0.1:{}/", port);
    let mut c = Command::new("rundll32.exe");
    c.args(["url.dll,FileProtocolHandler", &url]).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let _ = c.spawn();
}

// ---------------------------------------------------------------- config
#[derive(Clone)]
struct Config {
    partition: String,
    qemu: String,
    memory: u32,
    vcpus: u32,
    display: String,
    width: u32,
    height: u32,
    overlay: String, // optional explicit overlay filename
}
impl Default for Config {
    fn default() -> Self {
        Config { partition: String::new(), qemu: String::new(), memory: 8192, vcpus: 8, display: "sdl".into(), width: 1440, height: 900, overlay: String::new() }
    }
}
fn conf_path(dir: &Path) -> PathBuf { dir.join("webui.conf") }
fn load_config(dir: &Path) -> Config {
    let mut c = Config::default();
    if let Ok(txt) = fs::read_to_string(conf_path(dir)) {
        for line in txt.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') { continue; }
            if let Some(eq) = line.find('=') {
                let k = line[..eq].trim();
                let v = line[eq + 1..].trim().to_string();
                match k {
                    "partition" => c.partition = v,
                    "qemu" => c.qemu = v,
                    "memory" => c.memory = v.parse().unwrap_or(c.memory),
                    "vcpus" => c.vcpus = v.parse().unwrap_or(c.vcpus),
                    "display" => c.display = if v == "gtk" { "gtk".into() } else { "sdl".into() },
                    "width" => c.width = v.parse().unwrap_or(c.width),
                    "height" => c.height = v.parse().unwrap_or(c.height),
                    "overlay" => c.overlay = v,
                    _ => {}
                }
            }
        }
    }
    if c.qemu.is_empty() || !Path::new(&c.qemu).exists() {
        if let Some(q) = find_qemu(dir) { c.qemu = q; }
    }
    c.memory = c.memory.clamp(1024, 131072);
    c.vcpus = c.vcpus.clamp(1, 64);
    c.width = c.width.clamp(320, 7680);
    c.height = c.height.clamp(200, 4320);
    c
}
fn save_config(dir: &Path, c: &Config) -> Result<(), String> {
    let txt = format!(
        "# Deepin 25 QEMU WebUI settings\npartition={}\nqemu={}\nmemory={}\nvcpus={}\ndisplay={}\nwidth={}\nheight={}\noverlay={}\n",
        c.partition, c.qemu, c.memory, c.vcpus, c.display, c.width, c.height, c.overlay
    );
    fs::write(conf_path(dir), txt).map_err(|e| format!("写入配置失败: {}", e))
}
fn find_qemu(dir: &Path) -> Option<String> {
    let mut cands: Vec<PathBuf> = Vec::new();
    for name in ["qemu-system-x86_64w.exe", "qemu-system-x86_64.exe"] {
        if let Ok(paths) = std::env::var("PATH") {
            for p in std::env::split_paths(&paths) {
                cands.push(p.join(name));
            }
        }
        cands.push(dir.join(name));
        cands.push(dir.join("qemu").join(name));
    }
    let mut dirs: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files\qemu"),
        PathBuf::from(r"C:\Program Files (x86)\qemu"),
        PathBuf::from(r"C:\msys64\ucrt64\bin"),
        PathBuf::from(r"C:\msys64\mingw64\bin"),
        PathBuf::from(r"C:\Binaries\msys2\ucrt64\bin"),
    ];
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        dirs.push(PathBuf::from(&la).join(r"Programs\qemu"));
    }
    if let Ok(up) = std::env::var("USERPROFILE") {
        dirs.push(PathBuf::from(&up).join(r"scoop\apps\qemu\current"));
    }
    for d in dirs {
        cands.push(d.join("qemu-system-x86_64w.exe"));
        cands.push(d.join("qemu-system-x86_64.exe"));
    }
    // prefer the windowed 'w' binary across all candidates
    for c in &cands {
        if c.file_name().map(|n| n.to_string_lossy().to_lowercase().contains("w.exe")).unwrap_or(false) && c.is_file() {
            return Some(c.to_string_lossy().to_string());
        }
    }
    for c in cands {
        if c.is_file() { return Some(c.to_string_lossy().to_string()); }
    }
    None
}
fn qemu_img_for(qemu: &str) -> Option<PathBuf> {
    let p = Path::new(qemu);
    if let Some(dir) = p.parent() {
        let q = dir.join("qemu-img.exe");
        if q.is_file() { return Some(q); }
    }
    if let Ok(paths) = std::env::var("PATH") {
        for d in std::env::split_paths(&paths) {
            let q = d.join("qemu-img.exe");
            if q.is_file() { return Some(q); }
        }
    }
    None
}
fn parse_part_dev(partition: &str) -> Option<(u32, u32)> {
    let s = partition.trim();
    let low = s.to_lowercase();
    let i = low.find("harddisk")?;
    let rest = &s[i + 8..];
    let p = rest.to_lowercase().find("partition")?;
    let disk: u32 = rest[..p].parse().ok()?;
    let part: u32 = rest[p + 9..].parse().ok()?;
    Some((disk, part))
}
fn resolve_overlay(dir: &Path, cfg: &Config, partition: &str) -> PathBuf {
    if !cfg.overlay.trim().is_empty() {
        let p = PathBuf::from(cfg.overlay.trim());
        return if p.is_absolute() { p } else { dir.join(p) };
    }
    let default_ov = dir.join("overlay.qcow2");
    if default_ov.is_file() {
        if let Some(qimg) = qemu_img_for(&cfg.qemu) {
            if let Ok(o) = run_capture(&mut {
                let mut c = Command::new(&qimg);
                c.args(["info", "--output=json", &default_ov.to_string_lossy()]);
                c
            }) {
                if o.0 == 0 && o.1.contains(&partition.replace('\\', "\\\\")) {
                    return default_ov;
                }
            }
        }
    }
    if let Some((d, p)) = parse_part_dev(partition) {
        dir.join(format!("overlay-d{}p{}.qcow2", d, p))
    } else {
        default_ov
    }
}

// ---------------------------------------------------------------- partitions
struct Part { disk: u32, disk_name: String, part: u32, letter: String, size_gb: String, ptype: String, gpt: String, boot: bool, system: bool }
impl Part {
    fn device(&self) -> String { format!(r"\\.\Harddisk{}Partition{}", self.disk, self.part) }
    fn json(&self) -> String {
        format!(
            r#"{{"disk":{},"disk_name":"{}","part":{},"letter":"{}","size_gb":"{}","type":"{}","gpt":"{}","boot":{},"system":{},"device":"{}"}}"#,
            self.disk, esc(&self.disk_name), self.part, esc(&self.letter), esc(&self.size_gb), esc(&self.ptype), esc(&self.gpt), self.boot, self.system, esc(&self.device())
        )
    }
}
fn list_partitions() -> Vec<Part> {
    let script = r#"$ErrorActionPreference='SilentlyContinue'; Get-Disk | Sort-Object Number | ForEach-Object { $d = $_; Get-Partition -DiskNumber $d.Number | Sort-Object PartitionNumber | ForEach-Object { $p = $_; $size = [math]::Round($p.Size/1GB,2); $dn = ($d.FriendlyName -replace "`t", ' '); "$($d.Number)`t$dn`t$($p.PartitionNumber)`t$($p.DriveLetter)`t$size`t$($p.Type)`t$($p.GptType)`t$($p.IsBoot)`t$($p.IsSystem)" } }"#;
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    let out = match run_capture(&mut c) { Ok(o) => o, Err(_) => return Vec::new() };
    let mut parts = Vec::new();
    for line in out.1.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 9 { continue; }
        let disk = f[0].trim().parse().unwrap_or(999);
        if disk == 999 { continue; }
        parts.push(Part {
            disk,
            disk_name: f[1].trim().to_string(),
            part: f[2].trim().parse().unwrap_or(0),
            letter: f[3].trim().to_string(),
            size_gb: f[4].trim().to_string(),
            ptype: f[5].trim().to_string(),
            gpt: f[6].trim().to_string(),
            boot: f[7].trim().eq_ignore_ascii_case("true"),
            system: f[8].trim().eq_ignore_ascii_case("true"),
        });
    }
    parts
}
fn linux_candidate(parts: &[Part]) -> Option<String> {
    parts.iter().find(|p| p.gpt.eq_ignore_ascii_case("{0fc63daf-8483-4772-8e79-3d69d8477de4}")).map(|p| p.device())
}

// ---------------------------------------------------------------- VM lifecycle
struct VmInfo { running: bool, pid: u32, starting: bool, kernel: String, overlay: String, overlay_exists: bool, started_at: String }
fn pid_file(dir: &Path) -> PathBuf { dir.join("logs").join("vm.pid") }
fn info_file(dir: &Path) -> PathBuf { dir.join("logs").join("vm-info.txt") }
fn read_pid(dir: &Path) -> u32 {
    fs::read_to_string(pid_file(dir)).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}
fn read_info(dir: &Path) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if let Ok(t) = fs::read_to_string(info_file(dir)) {
        for line in t.lines() {
            if let Some(eq) = line.find('=') { v.push((line[..eq].to_string(), line[eq + 1..].to_string())); }
        }
    }
    v
}
fn info_get(dir: &Path, key: &str) -> String {
    read_info(dir).into_iter().find(|(k, _)| k == key).map(|(_, v)| v).unwrap_or_default()
}
fn vm_info(dir: &Path, cfg: &Config) -> VmInfo {
    let pid = read_pid(dir);
    let running = pid != 0 && pid_alive(pid);
    let starting_at: u64 = info_get(dir, "started_ms").parse().unwrap_or(0);
    let starting = !running && starting_at != 0 && now_ms().saturating_sub(starting_at) < 8000 && info_get(dir, "booted") != "1";
    let part = if cfg.partition.is_empty() { info_get(dir, "partition") } else { cfg.partition.clone() };
    let overlay = resolve_overlay(dir, cfg, &part);
    VmInfo {
        running,
        pid: if running { pid } else { 0 },
        starting,
        kernel: info_get(dir, "kernel"),
        overlay: overlay.to_string_lossy().to_string(),
        overlay_exists: overlay.is_file(),
        started_at: info_get(dir, "started_at"),
    }
}
fn log_tail(dir: &Path, max_bytes: usize) -> String {
    let mut paths = vec![dir.join("logs").join("launcher-serial.log"), dir.join("logs").join("qemu-stderr.log")];
    for p in paths.drain(..) {
        if let Ok(mut f) = File::open(&p) {
            if let Ok(m) = f.metadata() {
                if m.len() > 0 {
                    let skip = m.len().saturating_sub(max_bytes as u64);
                    let _ = f.seek(std::io::SeekFrom::Start(skip));
                    let mut buf = Vec::new();
                    let _ = f.read_to_end(&mut buf);
                    let s = String::from_utf8_lossy(&buf).to_string();
                    // strip ANSI escapes and control chars except newline/tab
                    let cleaned: String = {
                        let mut out = String::with_capacity(s.len());
                        let mut chars = s.chars().peekable();
                        while let Some(ch) = chars.next() {
                            if ch == '\u{1b}' {
                                if chars.peek() == Some(&'[') {
                                    chars.next();
                                    while let Some(c2) = chars.next() {
                                        if c2.is_ascii_alphabetic() { break; }
                                    }
                                }
                                continue;
                            }
                            if ch == '\n' || ch == '\t' || (ch >= ' ' && ch != '\u{7f}') { out.push(ch); }
                        }
                        out
                    };
                    // only keep last 120 lines
                    let lines: Vec<&str> = cleaned.lines().collect();
                    let start = lines.len().saturating_sub(120);
                    return lines[start..].join("\n");
                }
            }
        }
    }
    String::new()
}
fn qmp_send_quit() -> bool {
    let addr = "127.0.0.1:4444";
    if let Ok(mut s) = TcpStream::connect_timeout(&addr.parse().unwrap(), Duration::from_millis(800)) {
        let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
        let _ = s.set_write_timeout(Some(Duration::from_millis(500)));
        let mut buf = [0u8; 4096];
        let _ = s.read(&mut buf); // greeting
        let _ = s.write_all(b"{\"execute\":\"qmp_capabilities\"}\r\n");
        let _ = s.read(&mut buf);
        let _ = s.write_all(b"{\"execute\":\"quit\"}\r\n");
        let _ = s.read(&mut buf);
        return true;
    }
    false
}
fn stop_vm(dir: &Path) -> Result<(), String> {
    let pid = read_pid(dir);
    if pid == 0 || !pid_alive(pid) {
        let _ = fs::remove_file(pid_file(dir));
        return Ok(());
    }
    let _ = qmp_send_quit();
    for _ in 0..25 {
        if !pid_alive(pid) { break; }
        thread::sleep(Duration::from_millis(200));
    }
    if pid_alive(pid) {
        let _ = kill_pid(pid);
        thread::sleep(Duration::from_millis(300));
    }
    let _ = fs::remove_file(pid_file(dir));
    let _ = fs::remove_file(info_file(dir));
    Ok(())
}
fn extract_boot(dir: &Path, partition: &str) -> Result<(String, String, String), String> {
    let exe = dir.join("deepin-boot.exe");
    if !exe.is_file() { return Err(format!("找不到引导提取器 {}", exe.display())); }
    let mut c = Command::new(&exe);
    c.args(["--partition", partition]);
    let (code, out, err) = run_capture(&mut c)?;
    if code != 0 {
        let msg = if err.trim().is_empty() { format!("deepin-boot 退出码 {}", code) } else { err.trim().to_string() };
        return Err(format!("读取分区 ext4/grub.cfg 失败：{}", msg));
    }
    let mut k = String::new(); let mut i = String::new(); let mut a = String::new();
    for line in out.lines() {
        if let Some(v) = line.strip_prefix("KERNEL=") { k = v.trim().to_string(); }
        else if let Some(v) = line.strip_prefix("INITRD=") { i = v.trim().to_string(); }
        else if let Some(v) = line.strip_prefix("APPEND=") { a = v.trim().to_string(); }
    }
    if k.is_empty() || i.is_empty() || a.is_empty() {
        return Err("deepin-boot 输出不完整（缺少 KERNEL/INITRD/APPEND）".into());
    }
    Ok((k, i, a))
}
fn start_vm(dir: &Path, cfg: &Config) -> Result<(), String> {
    let partition = cfg.partition.trim().to_string();
    if partition.is_empty() { return Err("请先选择 Linux 分区".into()); }
    if !partition.starts_with(r"\\.\Harddisk") || parse_part_dev(&partition).is_none() {
        return Err(format!("无效的分区设备路径：{}", partition));
    }
    let qemu = cfg.qemu.trim().to_string();
    if qemu.is_empty() || !Path::new(&qemu).is_file() {
        return Err("未找到 QEMU（qemu-system-x86_64w.exe），请检查路径设置".into());
    }
    if read_pid(dir) != 0 && pid_alive(read_pid(dir)) {
        return Err("虚拟机已在运行".into());
    }
    let _ = fs::create_dir_all(dir.join("logs"));

    // choose overlay + create it on first use
    let overlay = resolve_overlay(dir, cfg, &partition);
    if !overlay.is_file() {
        let qimg = qemu_img_for(&qemu).ok_or_else(|| "找不到 qemu-img.exe（应与 QEMU 同目录）".to_string())?;
        let mut c = Command::new(&qimg);
        c.args(["create", "-f", "qcow2", "-F", "raw", "-b", &partition, &overlay.to_string_lossy()]);
        let (code, out, err) = run_capture(&mut c)?;
        if code != 0 { return Err(format!("创建覆盖层失败：{}{}", out.trim(), err.trim())); }
    }

    // extract kernel/initrd from the selected partition (ext4 + /boot/grub/grub.cfg)
    let (kernel, initrd, append) = extract_boot(dir, &partition)?;

    let serial_log = dir.join("logs").join("launcher-serial.log");
    let _ = fs::remove_file(&serial_log);
    let dF = fwd(dir);
    let qemu_dir = Path::new(&qemu).parent().map(|p| p.to_path_buf()).unwrap_or_else(|| dir.to_path_buf());
    let dq = qemu_dir.join("qemu-system-x86_64w.exe");
    let qemu_exe = if dq.is_file() { dq.to_string_lossy().to_string() } else { qemu.clone() };
    let display = if cfg.display == "gtk" { "gtk,gl=on" } else { "sdl,gl=on" };
    let vga = format!("virtio-vga-gl,max_outputs=1,blob=true,hostmem=2G,xres={},yres={}", cfg.width, cfg.height);
    let serial_ch = format!("socket,id=ser0,host=127.0.0.1,port=5516,server=on,wait=off,logfile={}/logs/launcher-serial.log,logappend=on", dF);
    let args: Vec<String> = vec![
        "-accel".into(), "whpx".into(),
        "-machine".into(), "q35".into(),
        "-cpu".into(), "max".into(),
        "-smp".into(), cfg.vcpus.to_string(),
        "-m".into(), cfg.memory.to_string(),
        "-name".into(), "deepin25".into(),
        "-display".into(), display.into(),
        "-device".into(), vga,
        "-device".into(), "qemu-xhci".into(), "-device".into(), "usb-kbd".into(), "-device".into(), "usb-tablet".into(),
        "-monitor".into(), "none".into(),
        "-chardev".into(), serial_ch,
        "-serial".into(), "chardev:ser0".into(),
        "-chardev".into(), "socket,id=ser1,host=127.0.0.1,port=5517,server=on,wait=off".into(),
        "-serial".into(), "chardev:ser1".into(),
        "-qmp".into(), "tcp:127.0.0.1:4444,server=on,wait=off".into(),
        "-kernel".into(), kernel.replace('\\', "/"),
        "-initrd".into(), initrd.replace('\\', "/"),
        "-append".into(), append.clone(),
        "-drive".into(), format!("file={},format=qcow2,if=virtio,cache=unsafe", fwd(&overlay)),
        "-netdev".into(), "user,id=n0".into(),
        "-device".into(), "virtio-net-pci,netdev=n0".into(),
    ];

    let stdout_f = OpenOptions::new().create(true).truncate(true).write(true).open(dir.join("logs").join("qemu-stdout.log")).map_err(|e| format!("log: {}", e))?;
    let stderr_f = OpenOptions::new().create(true).truncate(true).write(true).open(dir.join("logs").join("qemu-stderr.log")).map_err(|e| format!("log: {}", e))?;
    let mut cmd = Command::new(&qemu_exe);
    cmd.args(&args).current_dir(dir).stdout(Stdio::from(stdout_f)).stderr(Stdio::from(stderr_f));
    if cfg.display == "sdl" {
        cmd.env("SDL_WINDOWS_DPI_AWARENESS", "permonitorv2").env("SDL_WINDOWS_DPI_SCALING", "0").env("SDL_VIDEO_CENTERED", "1");
    }
    if qemu_exe.to_lowercase().ends_with("qemu-system-x86_64.exe") {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let started_ms = now_ms();
    fs::write(info_file(dir), format!(
        "partition={}\nkernel={}\ninitrd={}\nappend={}\noverlay={}\nstarted_ms={}\nstarted_at={}\n",
        partition, kernel, initrd, append, overlay.to_string_lossy(), started_ms, now_str()
    )).map_err(|e| format!("write info: {}", e))?;
    let child = cmd.spawn().map_err(|e| format!("启动 QEMU 失败：{}", e))?;
    let pid = child.id();
    fs::write(pid_file(dir), pid.to_string()).map_err(|e| format!("write pid: {}", e))?;
    // let go of the child handle: QEMU stays alive independently
    std::mem::forget(child);

    thread::sleep(Duration::from_millis(1800));
    if !pid_alive(pid) {
        let err = fs::read_to_string(dir.join("logs").join("qemu-stderr.log")).unwrap_or_default();
        let _ = fs::remove_file(pid_file(dir));
        let _ = fs::remove_file(info_file(dir));
        return Err(format!("QEMU 提前退出：\n{}", err.lines().take(8).collect::<Vec<_>>().join("\n")));
    }
    tune_process(pid);
    let mut info = fs::read_to_string(info_file(dir)).unwrap_or_default();
    info.push_str("booted=1\n");
    let _ = fs::write(info_file(dir), info);
    Ok(())
}

// ---------------------------------------------------------------- JSON / HTTP
fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}
fn state_json(dir: &Path) -> String {
    let cfg = load_config(dir);
    let info = vm_info(dir, &cfg);
    let log = log_tail(dir, 16000);
    let qfound = !cfg.qemu.is_empty() && Path::new(&cfg.qemu).is_file();
    format!(
        r#"{{"partition":"{}","qemu":"{}","qemu_found":{},"memory":{},"vcpus":{},"display":"{}","width":{},"height":{},"overlay":"{}","overlay_exists":{},"vm_running":{},"vm_starting":{},"pid":{},"kernel":"{}","started_at":"{}","log_tail":"{}"}}"#,
        esc(&cfg.partition), esc(&cfg.qemu), qfound, cfg.memory, cfg.vcpus, esc(&cfg.display), cfg.width, cfg.height,
        esc(&info.overlay), info.overlay_exists, info.running, info.starting, info.pid, esc(&info.kernel), esc(&info.started_at), esc(&log)
    )
}
fn parts_json(dir: &Path) -> (String, String) {
    let mut cfg = load_config(dir);
    let parts = list_partitions();
    let mut selected = cfg.partition.clone();
    if selected.is_empty() || !parts.iter().any(|p| p.device() == selected) {
        if let Some(c) = linux_candidate(&parts) {
            selected = c.clone();
            cfg.partition = c;
            let _ = save_config(dir, &cfg);
        }
    }
    let arr: Vec<String> = parts.iter().map(|p| p.json()).collect();
    (format!(r#"{{"partitions":[{}],"selected":"{}"}}"#, arr.join(","), esc(&selected)), selected)
}
fn parse_form(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for pair in body.split('&') {
        if pair.is_empty() { continue; }
        let mut it = pair.splitn(2, '=');
        let k = pct_decode(it.next().unwrap_or(""));
        let v = pct_decode(it.next().unwrap_or(""));
        out.push((k, v));
    }
    out
}
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'+' { out.push(b' '); i += 1; }
        else if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| -> Option<u8> { match c { b'0'..=b'9' => Some(c - b'0'), b'a'..=b'f' => Some(c - b'a' + 10), b'A'..=b'F' => Some(c - b'A' + 10), _ => None } };
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) { out.push((h << 4) | l); i += 3; }
            else { out.push(b[i]); i += 1; }
        } else { out.push(b[i]); i += 1; }
    }
    String::from_utf8_lossy(&out).to_string()
}
fn apply_form(dir: &Path, body: &str) -> Result<Config, String> {
    let mut cfg = load_config(dir);
    for (k, v) in parse_form(body) {
        match k.as_str() {
            "partition" => cfg.partition = v.trim().to_string(),
            "qemu" => cfg.qemu = v.trim().to_string(),
            "memory" => cfg.memory = v.trim().parse().map_err(|_| "内存必须是数字".to_string())?,
            "vcpus" => cfg.vcpus = v.trim().parse().map_err(|_| "vCPU 必须是数字".to_string())?,
            "display" => cfg.display = if v.trim() == "gtk" { "gtk".into() } else { "sdl".into() },
            "width" => cfg.width = v.trim().parse().map_err(|_| "宽度必须是数字".to_string())?,
            "height" => cfg.height = v.trim().parse().map_err(|_| "高度必须是数字".to_string())?,
            _ => {}
        }
    }
    if cfg.qemu.is_empty() { if let Some(q) = find_qemu(dir) { cfg.qemu = q; } }
    cfg.memory = cfg.memory.clamp(1024, 131072);
    cfg.vcpus = cfg.vcpus.clamp(1, 64);
    cfg.width = cfg.width.clamp(320, 7680);
    cfg.height = cfg.height.clamp(200, 4320);
    if !cfg.partition.is_empty() && parse_part_dev(&cfg.partition).is_none() {
        return Err("分区路径格式不正确".into());
    }
    save_config(dir, &cfg)?;
    Ok(cfg)
}
fn http_resp(stream: &mut TcpStream, status: &str, ctype: &str, body: &str) {
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status, ctype, body.as_bytes().len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}
fn handle_client(mut stream: TcpStream, dir: PathBuf) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut raw = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&tmp[..n]);
                if let Some(pos) = find_bytes(&raw, b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&raw[..pos]).to_string();
                    let clen: usize = header.lines().find_map(|l| {
                        let l = l.to_lowercase();
                        l.strip_prefix("content-length:").and_then(|v| v.trim().parse().ok())
                    }).unwrap_or(0);
                    if raw.len() >= pos + 4 + clen {
                        raw.truncate(pos + 4 + clen);
                        break;
                    }
                }
                if raw.len() > 1024 * 1024 { break; }
            }
            Err(_) => break,
        }
    }
    if raw.is_empty() { return; }
    let (head_bytes, body_bytes) = match find_bytes(&raw, b"\r\n\r\n") {
        Some(p) => (&raw[..p], &raw[p + 4..]),
        None => return,
    };
    let head = String::from_utf8_lossy(head_bytes).to_string();
    let body = String::from_utf8_lossy(body_bytes).to_string();
    let first = head.lines().next().unwrap_or("");
    let mut sp = first.split_whitespace();
    let method = sp.next().unwrap_or("");
    let target = sp.next().unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");
    let json = "application/json; charset=utf-8";
    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => http_resp(&mut stream, "200 OK", "text/html; charset=utf-8", HTML),
        ("GET", "/api/state") => http_resp(&mut stream, "200 OK", json, &state_json(&dir)),
        ("GET", "/api/term") => {
            let after: u64 = target.split('?').nth(1).and_then(|q| parse_form(q).into_iter().find(|(k, _)| k == "after").and_then(|(_, v)| v.parse().ok())).unwrap_or(0);
            http_resp(&mut stream, "200 OK", json, &term_json(after));
        }
        ("POST", "/api/term/input") => {
            let data = parse_form(&body).into_iter().find(|(k, _)| k == "data").map(|(_, v)| v).unwrap_or_default();
            match term_input(data.as_bytes()) {
                Ok(_) => http_resp(&mut stream, "200 OK", json, r#"{"ok":true}"#),
                Err(e) => http_resp(&mut stream, "200 OK", json, &format!(r#"{{"ok":false,"error":"{}"}}"#, esc(&e))),
            }
        }
        ("GET", "/api/partitions") => { let (j, _) = parts_json(&dir); http_resp(&mut stream, "200 OK", json, &j); }
        ("POST", "/api/config") => match apply_form(&dir, &body) {
            Ok(_) => http_resp(&mut stream, "200 OK", json, r#"{"ok":true}"#),
            Err(e) => http_resp(&mut stream, "200 OK", json, &format!(r#"{{"ok":false,"error":"{}"}}"#, esc(&e))),
        },
        ("POST", "/api/start") => {
            let r = apply_form(&dir, &body).and_then(|cfg| start_vm(&dir, &cfg));
            match r {
                Ok(_) => http_resp(&mut stream, "200 OK", json, r#"{"ok":true}"#),
                Err(e) => http_resp(&mut stream, "200 OK", json, &format!(r#"{{"ok":false,"error":"{}"}}"#, esc(&e))),
            }
        }
        ("POST", "/api/stop") => match stop_vm(&dir) {
            Ok(_) => http_resp(&mut stream, "200 OK", json, r#"{"ok":true}"#),
            Err(e) => http_resp(&mut stream, "200 OK", json, &format!(r#"{{"ok":false,"error":"{}"}}"#, esc(&e))),
        },
        _ => http_resp(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "not found"),
    }
}
fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() { return None; }
    hay.windows(needle.len()).position(|w| w == needle)
}

// ---------------------------------------------------------------- tray icon
const WM_APP: u32 = 0x8000;
const WM_TRAY: u32 = WM_APP + 1;
const WM_DESTROY: u32 = 0x0002;
const WM_NULL: u32 = 0x0000;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
const NIF_INFO: u32 = 0x10;
const NIIF_INFO: u32 = 1;
const IDI_APPLICATION: *const u16 = 32512 as *const u16;

static mut TRAY_HWND: *mut c_void = std::ptr::null_mut();
static mut TRAY_NID: *mut NOTIFYICONDATAW = std::ptr::null_mut();
static mut TASKBAR_CREATED: u32 = 0;

unsafe fn add_tray_icon(hwnd: *mut c_void) -> bool {
    let mut nid = Box::new(NOTIFYICONDATAW {
        cb_size: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hwnd,
        u_id: 1,
        u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        u_callback_message: WM_TRAY,
        h_icon: LoadIconW(std::ptr::null_mut(), IDI_APPLICATION),
        sz_tip: [0; 128], dw_state: 0, dw_state_mask: 0, sz_info: [0; 256], u_version: 0,
        sz_info_title: [0; 64], dw_info_flags: 0, guid_item: GUID { data1: 0, data2: 0, data3: 0, data4: [0; 8] },
        h_balloon_icon: std::ptr::null_mut(),
    });
    let tip = wide("Deepin 25 · QEMU WebUI");
    for (i, ch) in tip.iter().take(127).enumerate() { nid.sz_tip[i] = *ch; }
    let ok = Shell_NotifyIconW(NIM_ADD, &*nid) != 0;
    let ptr = Box::into_raw(nid);
    if !TRAY_NID.is_null() { drop(Box::from_raw(TRAY_NID)); }
    TRAY_NID = ptr;
    ok
}
unsafe fn tray_balloon(title: &str, msg: &str) {
    if TRAY_NID.is_null() { return; }
    let nid = &mut *TRAY_NID;
    nid.u_flags |= NIF_INFO;
    nid.sz_info = [0; 256];
    nid.sz_info_title = [0; 64];
    for (i, ch) in wide(title).iter().take(63).enumerate() { nid.sz_info_title[i] = *ch; }
    for (i, ch) in wide(msg).iter().take(255).enumerate() { nid.sz_info[i] = *ch; }
    nid.dw_info_flags = NIIF_INFO;
    Shell_NotifyIconW(NIM_MODIFY, &*nid);
    nid.u_flags &= !NIF_INFO;
}
unsafe fn show_menu(hwnd: *mut c_void) {
    let menu = CreatePopupMenu();
    if menu.is_null() { return; }
    let dir = exe_dir();
    let running = read_pid(&dir) != 0 && pid_alive(read_pid(&dir));
    let m_open = wide("打开 WebUI 界面");
    let m_start = wide("启动虚拟机");
    let m_stop = wide("停止虚拟机");
    let m_exit = wide("退出托盘");
    AppendMenuW(menu, 0, 1, m_open.as_ptr());
    AppendMenuW(menu, 0x800, 0, std::ptr::null());
    AppendMenuW(menu, if running { 1 } else { 0 }, 2, m_start.as_ptr());
    AppendMenuW(menu, if running { 0 } else { 1 }, 3, m_stop.as_ptr());
    AppendMenuW(menu, 0x800, 0, std::ptr::null());
    AppendMenuW(menu, 0, 4, m_exit.as_ptr());
    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(menu, 0x2 | 0x100, pt.x, pt.y, 0, hwnd, std::ptr::null());
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    match cmd {
        1 => { let port = SERVER_PORT.load(Ordering::Relaxed); if port != 0 { open_browser(port); } }
        2 => {
            thread::spawn(move || {
                let cfg = load_config(&exe_dir());
                match start_vm(&exe_dir(), &cfg) {
                    Ok(_) => unsafe { tray_balloon("Deepin 25 (QEMU)", "虚拟机已启动") },
                    Err(e) => unsafe { tray_balloon("启动失败", &e) },
                }
            });
        }
        3 => {
            thread::spawn(move || {
                match stop_vm(&exe_dir()) {
                    Ok(_) => unsafe { tray_balloon("Deepin 25 (QEMU)", "虚拟机已停止") },
                    Err(e) => unsafe { tray_balloon("停止失败", &e) },
                }
            });
        }
        4 => {
            unsafe {
                if !TRAY_NID.is_null() { Shell_NotifyIconW(NIM_DELETE, &*TRAY_NID); }
            }
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}
unsafe extern "system" fn wnd_proc(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_TRAY {
        let ev = (lp as usize) & 0xFFFF;
        match ev as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => { let port = SERVER_PORT.load(Ordering::Relaxed); if port != 0 { open_browser(port); } }
            WM_RBUTTONUP => show_menu(hwnd),
            _ => {}
        }
        return 0;
    }
    if TASKBAR_CREATED != 0 && msg == TASKBAR_CREATED {
        if !TRAY_NID.is_null() {
            Shell_NotifyIconW(NIM_ADD, &*TRAY_NID);
        }
        return 0;
    }
    if msg == WM_DESTROY {
        unsafe { if !TRAY_NID.is_null() { Shell_NotifyIconW(NIM_DELETE, &*TRAY_NID); } }
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
fn run_tray() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = wide("DeepinQemuWebUITray");
        let title = wide("Deepin 25 QEMU WebUI");
        let wc = WNDCLASSW {
            style: 0,
            lpfn_wnd_proc: wnd_proc,
            cb_cls_extra: 0, cb_wnd_extra: 0,
            h_instance: hinst,
            h_icon: LoadIconW(std::ptr::null_mut(), IDI_APPLICATION),
            h_cursor: std::ptr::null_mut(),
            h_br_background: std::ptr::null_mut(),
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class.as_ptr(),
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null_mut());
        if hwnd.is_null() { return; }
        TRAY_HWND = hwnd;
        let tc = wide("TaskbarCreated");
        TASKBAR_CREATED = RegisterWindowMessageW(tc.as_ptr());
        add_tray_icon(hwnd);
        tray_balloon("Deepin 25 · QEMU", "WebUI 已在托盘运行，点击图标打开界面");
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

// ---------------------------------------------------------------- main / server
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let no_browser = args.iter().any(|a| a == "--no-browser");
    let dir = exe_dir();
    let _ = fs::create_dir_all(dir.join("logs"));

    // Single instance: if a WebUI server is already listening, open it and exit.
    for port in BASE_PORT..BASE_PORT + 20 {
        if TcpStream::connect_timeout(&format!("127.0.0.1:{}", port).parse().unwrap(), Duration::from_millis(120)).is_ok() {
            if !no_browser { open_browser(port); }
            return;
        }
    }
    // Bind the first free port.
    let mut listener = None;
    let mut port = BASE_PORT;
    for p in BASE_PORT..BASE_PORT + 20 {
        if let Ok(l) = TcpListener::bind(("127.0.0.1", p)) { listener = Some(l); port = p; break; }
    }
    let listener = match listener { Some(l) => l, None => { unsafe { let t = wide("无法绑定本地端口 17890-17909"); let c = wide("Deepin 25 QEMU WebUI"); MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), 0x10); } return; } };
    SERVER_PORT.store(port, Ordering::Relaxed);
    // Start first-run defaults: pick a Linux partition candidate if config has none.
    let mut cfg = load_config(&dir);
    if cfg.partition.is_empty() {
        let parts = list_partitions();
        if let Some(c) = linux_candidate(&parts) { cfg.partition = c; }
        save_config(&dir, &cfg).ok();
    }

    // tiny log line for diagnostics
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(dir.join("logs").join("webui.log")) {
        let _ = writeln!(f, "{} server on 127.0.0.1:{}", now_str(), port);
    }

    // Serial terminal bridge thread (ttyS1 root shell via QEMU chardev port 5517)
    thread::spawn(term_thread);

    // HTTP server thread
    let dir_for_server = dir.clone();
    thread::spawn(move || {
        for conn in listener.incoming() {
            match conn {
                Ok(s) => {
                    let d = dir_for_server.clone();
                    thread::spawn(move || handle_client(s, d));
                }
                Err(_) => {}
            }
        }
    });

    if !no_browser { open_browser(port); }
    // Tray icon + message loop blocks the main thread.
    run_tray();
}



