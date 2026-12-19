// Read-only ext4 boot extractor for the Deepin 25 QEMU launcher.
//
// Opens the real Linux partition read-only (default \\.\Harddisk0Partition5), reads
// /boot/grub/grub.cfg, picks the first Linux menu entry (Deepin 25 default), resolves its
// /boot/vmlinuz-* and /boot/initrd.img-* files through ext4 extents, caches them under
// ./boot-cache, and prints KERNEL= / INITRD= / APPEND= lines for start-deepin.ps1.
//
// Usage: deepin-boot.exe [--dry-run] [--partition <device-path>]
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

type R<T> = Result<T, String>;

const DEFAULT_PARTITION: &str = r"\\.\Harddisk0Partition5";

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn le64_from(b: &[u8], lo: usize, hi: usize) -> u64 {
    (le32(b, lo) as u64) | ((le32(b, hi) as u64) << 32)
}
fn ext_block(b: &[u8], lo_off: usize, hi_off: usize) -> u64 {
    (le32(b, lo_off) as u64) | ((le16(b, hi_off) as u64) << 32)
}

#[derive(Clone)]
struct Inode {
    ino: u32,
    mode: u16,
    size: u64,
    blocks_lo: u32,
    flags: u32,
    mtime: u32,
    ctime: u32,
    raw: [u8; 60], // i_block
}

impl Inode {
    fn is_dir(&self) -> bool {
        self.mode & 0xF000 == 0x4000
    }
    fn is_reg(&self) -> bool {
        self.mode & 0xF000 == 0x8000
    }
}

struct Ext4 {
    file: File,
    block_size: u64,
    inodes_per_group: u32,
    inode_size: u16,
    inode_tables: Vec<u64>,
    features_incompat: u32,
}

impl Ext4 {
    fn open(path: &str) -> R<Ext4> {
        let mut file = OpenOptions::new()
            .read(true)
            .open(path)
            .map_err(|e| format!("open {}: {}", path, e))?;
        let mut sb = [0u8; 1024];
        file.seek(SeekFrom::Start(1024)).map_err(|e| format!("seek sb: {}", e))?;
        file.read_exact(&mut sb).map_err(|e| format!("read sb: {}", e))?;
        if le16(&sb, 0x38) != 0xEF53 {
            return Err(format!("not ext4 (magic={:04x})", le16(&sb, 0x38)));
        }
        let log_bs = le32(&sb, 0x18);
        if log_bs > 6 {
            return Err(format!("bad block size log {}", log_bs));
        }
        let block_size = 1024u64 << log_bs;
        let inodes_count = le32(&sb, 0x00);
        let first_data_block = le32(&sb, 0x14) as u64;
        let blocks_per_group = le32(&sb, 0x20) as u64;
        let inodes_per_group = le32(&sb, 0x28);
        let incompat = le32(&sb, 0x60);
        let inode_size = {
            let v = le16(&sb, 0x58);
            if v == 0 || v < 128 { 128 } else { v }
        };
        let is64 = incompat & 0x80 != 0;
        let mut blocks_count = le32(&sb, 0x04) as u64;
        if is64 {
            blocks_count |= (le32(&sb, 0x150) as u64) << 32;
        }
        let desc_size = if is64 {
            let v = le16(&sb, 0xFE);
            if v >= 64 { v as u64 } else { 64 }
        } else {
            32
        };
        if blocks_per_group == 0 || inodes_per_group == 0 {
            return Err("invalid superblock geometry".into());
        }
        let groups = ((blocks_count + blocks_per_group - 1) / blocks_per_group)
            .max((inodes_count as u64 + inodes_per_group as u64 - 1) / inodes_per_group as u64) as usize;
        // group descriptor table starts at block first_data_block + 1
        let gdt_off = (first_data_block + 1) * block_size;
        let mut gdt = file::read_at(&mut file, gdt_off, groups * desc_size as usize)?;
        let mut inode_tables = Vec::with_capacity(groups);
        for g in 0..groups {
            let o = g * desc_size as usize;
            let lo = le32(&gdt, o + 8) as u64;
            let hi = if desc_size >= 64 { le32(&gdt, o + 0x28) as u64 } else { 0 };
            inode_tables.push(lo | (hi << 32));
        }
        // silence unused mut warning without changing behavior
        let _ = &mut gdt;
        Ok(Ext4 { file, block_size, inodes_per_group, inode_size, inode_tables, features_incompat: incompat })
    }

    fn read_inode(&mut self, ino: u32) -> R<Inode> {
        if ino == 0 {
            return Err("inode 0".into());
        }
        let idx = (ino - 1) as u64;
        let group = (idx / self.inodes_per_group as u64) as usize;
        let within = idx % self.inodes_per_group as u64;
        let table_block = *self.inode_tables.get(group).ok_or_else(|| format!("group {} out of range", group))?;
        let off = table_block * self.block_size + within * self.inode_size as u64;
        let raw = file::read_at(&mut self.file, off, self.inode_size as usize)?;
        let mode = le16(&raw, 0);
        let size_lo = le32(&raw, 4) as u64;
        let flags = le32(&raw, 32);
        let blocks_lo = le32(&raw, 28);
        let mut raw_block = [0u8; 60];
        raw_block.copy_from_slice(&raw[40..100]);
        let size_high = if mode & 0xF000 == 0x8000 { le32(&raw, 108) as u64 } else { 0 };
        Ok(Inode {
            ino,
            mode,
            size: size_lo | (size_high << 32),
            blocks_lo,
            flags,
            mtime: le32(&raw, 16),
            ctime: le32(&raw, 12),
            raw: raw_block,
        })
    }

    fn collect_extents(&mut self, node: u64, out: &mut Vec<(u32, u32, u64, bool)>) -> R<()> {
        let buf = file::read_at(&mut self.file, node * self.block_size, self.block_size as usize)?;
        if le16(&buf, 0) != 0xF30A {
            return Err("bad extent header magic".into());
        }
        let entries = le16(&buf, 2) as usize;
        let depth = le16(&buf, 6);
        if depth == 0 {
            for i in 0..entries {
                let o = 12 + i * 12;
                if o + 12 > buf.len() { break; }
                let logical = le32(&buf, o);
                let mut len = le16(&buf, o + 4) as u32;
                let mut uninit = false;
                if len > 32768 {
                    len -= 32768;
                    uninit = true;
                }
                let phys = ext_block(&buf, o + 8, o + 6);
                out.push((logical, len, phys, uninit));
            }
        } else {
            for i in 0..entries {
                let o = 12 + i * 12;
                if o + 12 > buf.len() { break; }
                let child = ext_block(&buf, o + 4, o + 8);
                self.collect_extents(child, out)?;
            }
        }
        Ok(())
    }

    fn extents_of(&mut self, inode: &Inode) -> R<Vec<(u32, u32, u64, bool)>> {
        if inode.flags & 0x80000 == 0 {
            return Err(format!("inode {} has no extent flag (flags={:#x})", inode.ino, inode.flags));
        }
        let mut out = Vec::new();
        let root_block = le64_from(&inode.raw, 0, 0); // extent header root lives in i_block bytes, not a block number
        let _ = root_block;
        // parse header directly from i_block (60 bytes)
        if le16(&inode.raw, 0) != 0xF30A {
            return Err(format!("inode {} bad extent header in i_block", inode.ino));
        }
        let entries = le16(&inode.raw, 2) as usize;
        let depth = le16(&inode.raw, 6);
        if depth == 0 {
            for i in 0..entries {
                let o = 12 + i * 12;
                if o + 12 > inode.raw.len() { break; }
                let logical = le32(&inode.raw, o);
                let mut len = le16(&inode.raw, o + 4) as u32;
                let mut uninit = false;
                if len > 32768 {
                    len -= 32768;
                    uninit = true;
                }
                let phys = ext_block(&inode.raw, o + 8, o + 6);
                out.push((logical, len, phys, uninit));
            }
        } else {
            for i in 0..entries {
                let o = 12 + i * 12;
                if o + 12 > inode.raw.len() { break; }
                let child = ext_block(&inode.raw, o + 4, o + 8);
                self.collect_extents(child, &mut out)?;
            }
        }
        out.sort_by_key(|e| e.0);
        Ok(out)
    }

    fn read_small(&mut self, inode: &Inode) -> R<Vec<u8>> {
        let mut out = Vec::with_capacity(inode.size.min(16 * 1024 * 1024) as usize);
        let exts = self.extents_of(inode)?;
        let bs = self.block_size;
        let mut pos: u64 = 0; // logical byte position
        for (logical, len, phys, uninit) in exts {
            let ext_start = logical as u64 * bs;
            let ext_bytes = len as u64 * bs;
            if ext_start > pos {
                // sparse gap
                let gap = (ext_start - pos).min(inode.size.saturating_sub(pos));
                out.extend(std::iter::repeat(0u8).take(gap as usize));
                pos += gap;
            }
            if pos >= inode.size { break; }
            let read_start = ext_start;
            let mut to_read = ext_bytes.min(inode.size.saturating_sub(ext_start));
            if uninit {
                out.extend(std::iter::repeat(0u8).take(to_read as usize));
            } else {
                let mut off = 0u64;
                let mut cur = phys * bs;
                let mut remain = to_read;
                while remain > 0 {
                    let chunk = remain.min(1024 * 1024) as usize;
                    let data = file::read_at(&mut self.file, cur + off, chunk)?;
                    out.extend_from_slice(&data);
                    off += chunk as u64;
                    remain -= chunk as u64;
                }
            }
            let _ = &mut to_read;
            pos = read_start + ext_bytes;
        }
        if out.len() > inode.size as usize {
            out.truncate(inode.size as usize);
        } else if out.len() < inode.size as usize {
            out.resize(inode.size as usize, 0);
        }
        Ok(out)
    }

    fn extract_to_file(&mut self, inode: &Inode, dest: &Path) -> R<()> {
        let exts = self.extents_of(inode)?;
        let bs = self.block_size;
        let mut tmp_os = dest.as_os_str().to_os_string(); tmp_os.push(".tmp-extract"); let tmp = PathBuf::from(tmp_os);
        {
            let f = File::create(&tmp).map_err(|e| format!("create {}: {}", tmp.display(), e))?;
            let mut w = std::io::BufWriter::with_capacity(1024 * 1024, f);
            let mut pos: u64 = 0;
            for (logical, len, phys, uninit) in exts {
                let ext_start = logical as u64 * bs;
                let ext_bytes = len as u64 * bs;
                if ext_start > pos {
                    let gap = (ext_start - pos).min(inode.size.saturating_sub(pos));
                    write_zeros(&mut w, gap)?;
                    pos += gap;
                }
                if pos >= inode.size { break; }
                let to_write = ext_bytes.min(inode.size.saturating_sub(ext_start));
                if uninit {
                    write_zeros(&mut w, to_write)?;
                } else {
                    let mut off = 0u64;
                    let mut remain = to_write;
                    while remain > 0 {
                        let chunk = remain.min(1024 * 1024) as usize;
                        let data = file::read_at(&mut self.file, phys * bs + off, chunk)?;
                        w.write_all(&data).map_err(|e| format!("write: {}", e))?;
                        off += chunk as u64;
                        remain -= chunk as u64;
                    }
                }
                pos = ext_start + ext_bytes;
            }
            if pos < inode.size {
                write_zeros(&mut w, inode.size - pos)?;
            }
            w.flush().map_err(|e| format!("flush: {}", e))?;
        }
        if dest.exists() {
            let _ = fs::remove_file(dest);
        }
        fs::rename(&tmp, dest).map_err(|e| format!("rename: {}", e))?;
        Ok(())
    }

    fn lookup(&mut self, path: &str) -> R<Inode> {
        let mut cur = self.read_inode(2)?;
        for comp in path.split('/').filter(|s| !s.is_empty()) {
            if !cur.is_dir() {
                return Err(format!("not a directory while resolving {}", path));
            }
            let data = self.read_small(&cur)?;
            let bs = self.block_size as usize;
            let mut found: Option<u32> = None;
            for block_start in (0..data.len()).step_by(bs) {
                let block = &data[block_start..(block_start + bs).min(data.len())];
                let mut off = 0usize;
                while off + 8 <= block.len() {
                    let ino = le32(block, off);
                    let rec_len = le16(block, off + 4) as usize;
                    let name_len = block[off + 6] as usize;
                    if rec_len < 8 || off + rec_len > block.len() {
                        break;
                    }
                    if ino != 0 && name_len > 0 && off + 8 + name_len <= block.len() {
                        let name = &block[off + 8..off + 8 + name_len];
                        if name == comp.as_bytes() {
                            found = Some(ino);
                            break;
                        }
                    }
                    off += rec_len;
                }
                if found.is_some() { break; }
            }
            let ino = found.ok_or_else(|| format!("path component '{}' not found in {}", comp, path))?;
            cur = self.read_inode(ino)?;
        }
        Ok(cur)
    }
}

fn write_zeros<W: Write>(w: &mut W, mut n: u64) -> R<()> {
    let z = [0u8; 65536];
    while n > 0 {
        let c = n.min(z.len() as u64) as usize;
        w.write_all(&z[..c]).map_err(|e| format!("write zeros: {}", e))?;
        n -= c as u64;
    }
    Ok(())
}

mod file {
    use super::{le32, le64_from, R};
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};
    pub fn read_at(file: &mut File, off: u64, len: usize) -> R<Vec<u8>> {
        // Raw Windows block devices reject unaligned seeks/reads with ERROR_INVALID_PARAMETER,
        // so widen the request to 4 KiB-aligned boundaries and slice out the wanted range.
        const ALIGN: u64 = 4096;
        let start = off - (off % ALIGN);
        let delta = (off - start) as usize;
        let total = ((delta + len + ALIGN as usize - 1) / ALIGN as usize) * ALIGN as usize;
        let mut buf = vec![0u8; total];
        file.seek(SeekFrom::Start(start)).map_err(|e| format!("seek {}: {}", start, e))?;
        file.read_exact(&mut buf).map_err(|e| format!("read {} bytes at {}: {}", total, start, e))?;
        Ok(buf[delta..delta + len].to_vec())
    }
    // referenced to keep helper available for future extent variants
    #[allow(dead_code)]
    pub fn _unused(b: &[u8], lo: usize, hi: usize) -> u64 { let _ = le32(b, lo); le64_from(b, lo, hi) }
}

fn parse_grub(cfg: &str) -> R<(String, String, Vec<String>)> {
    let mut kernel: Option<(String, Vec<String>)> = None;
    let mut initrd: Option<String> = None;
    for raw_line in cfg.lines() {
        let line = raw_line.trim();
        if line.starts_with('#') { continue; }
        if kernel.is_none() {
            for prefix in ["linux ", "linuxefi "] {
                if let Some(rest) = line.strip_prefix(prefix) {
                    let mut toks = rest.split_whitespace();
                    if let Some(k) = toks.next() {
                        let args: Vec<String> = toks.map(|s| s.to_string()).collect();
                        kernel = Some((k.to_string(), args));
                        break;
                    }
                }
            }
        } else if initrd.is_none() {
            for prefix in ["initrd ", "initrdefi "] {
                if let Some(rest) = line.strip_prefix(prefix) {
                    if let Some(i) = rest.split_whitespace().next() {
                        initrd = Some(i.to_string());
                        break;
                    }
                }
            }
        }
        if kernel.is_some() && initrd.is_some() { break; }
    }
    let (k, args) = kernel.ok_or_else(|| "no linux entry found in grub.cfg".to_string())?;
    let i = initrd.ok_or_else(|| "no initrd line found in grub.cfg".to_string())?;
    Ok((k, i, args))
}

fn filter_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for a in args {
        if a.contains('$') { continue; }
        if a == "splash" || a == "quiet" || a == "video=efifb:nobgrt" { continue; }
        if a.starts_with("loglevel=") { continue; }
        out.push(a.clone());
    }
    out.push("loglevel=4".to_string());
    out.push("console=ttyS0,115200".to_string());
    out
}

fn main() {
    if let Err(e) = run() {
        eprintln!("deepin-boot: {}", e);
        std::process::exit(1);
    }
}

fn run() -> R<()> {
    let mut dry_run = false;
    let mut partition = DEFAULT_PARTITION.to_string();
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dry-run" => dry_run = true,
            "--partition" => {
                i += 1;
                if i >= args.len() { return Err("--partition needs a value".into()); }
                partition = args[i].clone();
            }
            "--help" | "-h" => {
                println!("usage: deepin-boot.exe [--dry-run] [--partition <path>]");
                return Ok(());
            }
            other => return Err(format!("unknown argument: {}", other)),
        }
        i += 1;
    }

    let mut fs = Ext4::open(&partition)?;
    let cfg_inode = fs.lookup("/boot/grub/grub.cfg")?;
    if !cfg_inode.is_reg() { return Err("/boot/grub/grub.cfg is not a regular file".into()); }
    let cfg_bytes = fs.read_small(&cfg_inode)?;
    let cfg = String::from_utf8_lossy(&cfg_bytes);
    let (kernel_path, initrd_path, raw_args) = parse_grub(&cfg)?;
    let k_inode = fs.lookup(&kernel_path)?;
    let i_inode = fs.lookup(&initrd_path)?;
    if !k_inode.is_reg() || !i_inode.is_reg() {
        return Err("kernel/initrd is not a regular file".into());
    }

    let exe_dir = env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("."));
    let cache_dir = exe_dir.join("boot-cache");
    if !dry_run {
        fs::create_dir_all(&cache_dir).map_err(|e| format!("create boot-cache: {}", e))?;
    }
    let k_name = Path::new(&kernel_path).file_name().ok_or("bad kernel path")?.to_string_lossy().to_string();
    let i_name = Path::new(&initrd_path).file_name().ok_or("bad initrd path")?.to_string_lossy().to_string();
    let k_dest = cache_dir.join(&k_name);
    let i_dest = cache_dir.join(&i_name);

    if !dry_run {
        ensure_cached(&mut fs, &k_inode, &k_dest, &partition)?;
        ensure_cached(&mut fs, &i_inode, &i_dest, &partition)?;
    }

    let append = filter_args(&raw_args).join(" ");
    // Print as ASCII-safe single lines (paths / args here are ASCII).
    println!("KERNEL={}", k_dest.display());
    println!("INITRD={}", i_dest.display());
    println!("APPEND={}", append);
    Ok(())
}

fn ensure_cached(fs: &mut Ext4, inode: &Inode, dest: &Path, partition: &str) -> R<()> {
    let mut meta_os = dest.as_os_str().to_os_string(); meta_os.push(".meta"); let meta_path = PathBuf::from(meta_os);
    let expected_meta = format!("{} {} {} {} {}", partition, inode.ino, inode.size, inode.mtime, inode.ctime);
    if dest.exists() {
        let ok_size = fs::metadata(dest).map(|m| m.len() == inode.size).unwrap_or(false);
        let ok_meta = fs::read_to_string(&meta_path).map(|s| s.trim().to_string() == expected_meta).unwrap_or(false);
        if ok_size && ok_meta {
            return Ok(());
        }
    }
    fs.extract_to_file(inode, dest)?;
    let _ = fs::write(&meta_path, expected_meta);
    let _ = inode.blocks_lo;
    Ok(())
}



