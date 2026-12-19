# Deepin 25 · QEMU WebUI

在 Windows 上通过 QEMU（WHPX）直接启动已安装在真实磁盘分区上的 Linux（深度 Deepin 25 社区版，x86_64）——**不需要 ext4 驱动、不需要把系统复制成虚拟磁盘、不改动真实分区**。
提供 **本地 WebUI + 系统托盘图标**，可选分区、配置内存/vCPU/分辨率，自动读取分区里的 GRUB 配置提取内核与 initrd。

> GitHub: <https://github.com/jsy061030/qemu-deepin>

## 工作原理

```
真实 Linux 分区 \\.\HarddiskXPartitionY   （作为只读 backing，Windows 不解析 ext4）
        │
        ├── qcow2 overlay（overlay-dXpY.qcow2 或已有 overlay.qcow2）——所有写入都在这里
        │
        └── deepin-boot.exe：只读解析所选分区的 ext4 → /boot/grub/grub.cfg
                → 取第一个 Linux 启动项的 vmlinuz / initrd / 内核参数
                → 缓存到 boot-cache/
                        │
                        ▼
        QEMU (WHPX + virtio-blk + virtio-gpu-gl virgl blob + SDL) → Deepin 桌面
```

- **真实分区只读 backing**：QEMU 只把分区当裸块设备；所有改动落进 `overlay*.qcow2`。删掉 overlay 即完全回滚，物理机仍可正常从 UEFI 启动原系统。
- **无需 ext4 驱动**：`deepin-boot.exe` 是一个只读 ext4 解析器（Rust，仅用标准库），启动时读取分区 `/boot/grub/grub.cfg`，自动提取默认启动项的内核与 initrd 到 `boot-cache/`，内核升级后自动跟随。
- **图形加速**：`virtio-vga-gl` + `virgl` + `blob=true,hostmem=2G`（guest 内置 Mesa virgl，OpenGL 在宿主独显上执行），Xorg glamor 启用；`SDL` 显示后端做 per-monitor DPI 1:1 呈现。
- **主机调优**：启动 QEMU 后自动禁用其 Windows EcoQoS 节流并把优先级提高到 AboveNormal。

## 快速开始（其他机器）

### 依赖
- Windows 10/11 x64，BIOS 开启虚拟化，**启用 Windows 虚拟机监控程序平台（WHPX）**（需重启）。
- QEMU 11.x for Windows（推荐 MSYS2 UCRT64 的 `mingw-w64-ucrt-x86_64-qemu`，含 `qemu-system-x86_64w.exe`、`qemu-img.exe`）。
  WebUI 会自动在 `PATH` 与常见目录（`C:\Program Files\qemu`、`C:\msys64\ucrt64\bin` 等）查找，也可在界面里手动填写路径。
- 一个已安装的 Linux 分区（当前针对 **ext4 + GRUB2 配置** 测试，主要面向 Deepin 25；LUKS/LVM/btrfs 等未支持）。
- 以管理员身份运行（需要打开物理分区设备）。
- 仅运行已编译的 `deepin-webui.exe` 不需要 Rust；自行编译时需要 Rust。

### 使用
1. 双击 `deepin-webui.exe`（桌面快捷方式 **Deepin 25 (QEMU)** 指向它）。程序没有控制台窗口，会驻留到**系统托盘**并自动打开浏览器页面 `http://127.0.0.1:17890/`。
   - 关闭浏览器后，点击托盘图标（或再次双击快捷方式）即可重新调出 WebUI。
   - 托盘右键菜单：打开 WebUI 界面 / 启动虚拟机 / 停止虚拟机 / 退出托盘。
2. 在 WebUI 里 **选择 Linux 分区**（GPT 类型为 Linux filesystem 的分区会标记为候选，默认自动选第一个）。
3. 按需设置 QEMU 路径、内存（默认 8192 MB）、vCPU（默认 8）、显示后端（SDL/GTK）、分辨率（默认 1440×900），点击 **▶ 启动虚拟机**。
   - 首次启动若 overlay 不存在，会自动用 `qemu-img create -f qcow2 -F raw -b <分区> <overlay>` 创建；
   - 自动运行 `deepin-boot.exe --partition <分区>` 读取最新 GRUB 默认项；
   - 启动后 QEMU 窗口出现，WebUI 实时显示状态与串口日志。
4. 点击 **■ 停止**（通过 QMP `quit`）或直接关闭 QEMU 窗口。
5. WebUI 右下角是 **串口终端**：直接连接 guest 的 `ttyS1` root shell（QEMU 串口端口 5517），可输入命令并实时看到输出（↑↓ 历史、Ctrl+C、清屏）；旁边「启动日志」标签页显示 `ttyS0` 的启动日志。

### 文件位置
- WebUI 配置保存在同目录 `webui.conf`。
- 若同目录已有 `overlay.qcow2` 且其 backing 正好是所选分区，则优先复用它（保留已有改动）；否则按 `overlay-d<disk>p<part>.qcow2` 命名。
- 日志：`logs/launcher-serial.log`（guest 串口/启动日志）、`logs/qemu-stderr.log`、`logs/webui.log`。

## 从源码构建

需要 Rust（stable）：
```powershell
rustc -O -o deepin-webui.exe webui.rs     # WebUI + 托盘（内嵌 webui.html）
rustc -O -o deepin-boot.exe  boot-extract.rs  # 只读 ext4 引导提取器
rustc -O -o deepin-qemu.exe  launcher.rs      # 旧版直接启动器（保留，可选）
```
`webui.rs` 通过 `include_str!("webui.html")` 内嵌前端页面，所有功能只使用 Rust 标准库（无第三方 crate）。

## 目录结构

| 路径 | 说明 |
|---|---|
| `deepin-webui.exe` / `webui.rs` / `webui.html` | **WebUI 主程序**：本地 HTTP 服务、分区列表、VM 启动/停止、系统托盘 |
| `deepin-boot.exe` / `boot-extract.rs` | 只读 ext4 解析器：按分区 `grub.cfg` 自动提取内核/initrd |
| `boot-cache/` | 自动提取的内核/initrd 缓存（`.meta` 记录分区/inode 元数据，运行时生成） |
| `overlay*.qcow2` | VM 可写层（真实分区只读 backing；运行时生成/已有） |
| `deepin-qemu.exe` / `launcher.rs` | 旧版无控制台直接启动器（不经过 WebUI，保留兼容） |
| `start-deepin.ps1` / `tune-qemu.ps1` | 旧版 PowerShell 启动/调优脚本（直连本机路径，保留兼容） |
| `qmp.js` / `serial-cli.js` / `alpine-run.js` / `alpine-ro.js` / `serve-once.js` | 维护/调试小程序（需 Node.js） |
| `boot/`、`iso/` | 旧版直接引导的备份内核与离线 Alpine 维护环境（可选） |
| `webui.conf`、`logs/` | 运行时配置与日志 |

## WebUI API（本地 127.0.0.1）
- `GET /api/state` — 配置、VM 状态、PID、内核、日志尾部
- `GET /api/partitions` — 物理磁盘分区列表
- `POST /api/config` — 保存设置（form fields: partition/qemu/memory/vcpus/display/width/height）
- `POST /api/start` — 保存设置并启动 VM
- `POST /api/stop` — 停止 VM
- `GET /api/term?after=<n>` — 轮询串口终端输出（ttyS1 root shell）
- `POST /api/term/input` — 向串口终端发送输入（form field `data`）

## 安全与限制
- 真实分区**只读**（QEMU 以它为 backing，所有写入落 overlay）；不向虚拟机暴露 Windows 系统盘或 ESP；不需要安装 ext4 驱动。
- 不要选择 Windows 系统盘/EFI/恢复分区；WebUI 会标记这些分区但不禁止选择。
- 仅支持 Windows + WHPX + QEMU；虚拟磁盘总线为 virtio-blk，因此 guest initramfs 需带 virtio_blk 驱动（Deepin 25 自带）。其他发行版若 `grub.cfg` 结构或内核路径不同，`deepin-boot.exe` 可能需要适配。
- 若 guest 自带 autologin/显示配置等个性化调整，它们只存在于你自己的 overlay 中，仓库不包含这些内容。

## 旧版 CLI 启动（保留）
- `deepin-qemu.exe` + `start-deepin.ps1`：不打开 WebUI 直接启动（当前按本机路径配置，通用请用 `deepin-webui.exe`）。
- 仓库不包含 `overlay*.qcow2`、`boot/`、`boot-cache/`、`iso/`、`logs/`、编译产物 `.exe`（见 `.gitignore`）。
