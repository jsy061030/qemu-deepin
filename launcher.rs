// GUI-subsystem launcher for the Deepin 25 QEMU VM.
// Spawns start-deepin.ps1 with PowerShell hidden (CREATE_NO_WINDOW), so double-clicking
// the desktop shortcut never shows a console window; the only window is QEMU's SDL window.
#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn show_error(msg: &str) {
    let text = wide(msg);
    let caption = wide("Deepin 25 (QEMU)");
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), 0x10);
    }
}

fn main() {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\17408\.local\share\qemu-deepin"));
    let script = dir.join("start-deepin.ps1");
    if !script.exists() {
        show_error(&format!("Missing launcher script:\n{}", script.display()));
        return;
    }

    let result = Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"])
        .arg(&script)
        .current_dir(&dir)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    if let Err(e) = result {
        show_error(&format!("Failed to start PowerShell launcher:\n{e}"));
    }
}
