# QEMU 运行 Deepin 25（真实分区 + overlay）

桌面快捷方式 **Deepin 25 (QEMU)** 指向本目录的 `deepin-qemu.exe`（GUI 启动器，无黑色终端框），它调用 `start-deepin.ps1` 启动 QEMU。双击即可启动。

## 这是什么

- **Guest**：已安装在本机 NVMe（Disk 0 / Partition 5）上的 Deepin 25 社区版（x86_64）。
- **不安装 ext4 驱动**：QEMU 直接把分区当裸块设备交给虚拟机；Windows 不读 ext4。
- **安全**：真实分区是 `overlay.qcow2` 的只读 backing，所有写入都落在 `overlay.qcow2` 里，**真实 Deepin 分区没有任何改动**，物理机仍可正常从 UEFI 启动 Deepin。
- 想丢弃 VM 里的全部改动：删掉 `overlay.qcow2` 即可（或从备份重新来）。

## 当前配置

| 项 | 值 |
|---|---|
| 加速 | `-accel whpx`（Windows Hypervisor Platform） |
| 机器 | `q35`、`-cpu max`、8 vCPU、8 GB RAM |
| 显示 | `-display sdl,gl=on` + `virtio-vga-gl,blob=true,hostmem=2G,xres=1440,yres=900` |
| 分辨率 | 1440×900；SDL 用 `SDL_WINDOWS_DPI_AWARENESS=permonitorv2` 做 1:1 像素 |
| 网络 | QEMU user NAT（`virtio-net-pci`） |
| 磁盘 | `overlay.qcow2`（qcow2，backing = `\\.\Harddisk0Partition5`，`cache=unsafe`） |
| 引导 | `deepin-boot.exe` 只读解析真实分区 ext4，按 `/boot/grub/grub.cfg` 第一个 Deepin 启动项把 kernel/initrd 提取到 `boot-cache/`；失败时回退到 `boot/` 旧副本。QEMU 仍用 `-kernel`/`-initrd` 直接引导（参数含 `ostree=auto`） |
| 主机调优 | 启动后自动禁用 QEMU 的 Windows EcoQoS 节流、进程优先级提到 AboveNormal |
| 登录 | VM 内已配置 `jssys` 自动登录（仅 overlay 内） |

## 已写入 overlay 的 guest 调整（不影响真机）

- `/etc/fstab`：注释掉缺失的 `/boot/efi`（原文件备份 `fstab.qemu-orig`），消除 systemd 90 秒设备超时。
- `/persistent/var/lib/dde-daemon/display/config.json`：Virtual-1 统一改为 1440×900（备份 `config.json.qemu-orig`）。
- `~/.config/autostart/`：移除 JetBrains Toolbox / MathWorks / ShanHai / 网盘自启；`uos-ai-assistant` 用 `Hidden=true` 禁用。
- `deepin-anything-index.service` 用户级 mask；`com.home.appstore.daemon.service` 系统级 mask（垫片）。
- 调试/维护用：serial-getty@ttyS0 自动登录、`qemu-rootshell.service`（ttyS1 root shell，端口 5517）、lightdm 自动登录 `jssys`。
- 之前用于诊断的 `10-virtio-noaccel.conf` 已删除（开启 virgl glamor 加速）。

> 注意：Deepin 25 的 `/etc` 是 overlay + 不可变机制，运行时直接改 `/etc` 可能重启后不保留；需要的更改应写入上面的部署 checkout。恢复 `/etc/fstab` 等可参考本目录里的 Alpine 维护脚本。

## 目录里的主要文件

- `overlay.qcow2` — VM 的可写层（所有改动在这里；真实分区只读）
- `deepin-boot.exe` / `boot-extract.rs` — 只读 ext4 解析器：启动时自动从真实分区读取 grub 默认项并同步 `boot-cache/`（内核升级后自动跟随）
- `boot-cache/` — 自动提取的 kernel/initrd 缓存（运行时生成，带 `.meta` 校验）
- `boot/vmlinuz-6.18.63-...`、`boot/initrd.img-6.18.63-...` — 旧的引导文件备份（自动提取失败时的回退）
- `deepin-qemu.exe` / `launcher.rs` — 无控制台窗口的启动器（快捷方式直接指向它）
- `start-deepin.ps1` — 启动脚本（由启动器调用；QEMU 使用 `qemu-system-x86_64w.exe` 窗口版，不出现控制台）
- `tune-qemu.ps1` — 对运行中的 QEMU 应用 EcoQoS/优先级调优
- `qmp.js`、`serial-cli.js`、`alpine-run.js`、`alpine-ro.js` — 维护/诊断小程序
- `iso/alpine-virt-3.25.1-x86_64.iso`、`boot/vmlinuz-virt`、`boot/initramfs-virt` — 离线维护用 Alpine
- `logs/` — 启动日志、串口日志、截图

## 关闭与诊断

- **关闭**：直接关掉 QEMU 窗口，或在 guest 里关机。
- 已有一个 QEMU 在跑时再次双击快捷方式，只会把已有窗口切到前台，不会启动第二个。
- 调试 shell：`node serial-cli.js 5517 - 2000` 可看 ttyS1 输出（配合 `serial-cli.js` 发命令）。
- 若启动失败，`start-deepin.ps1` 会弹窗显示错误；详细日志在 `logs/qemu-stderr.log`、`logs/launcher-serial.log`。

## 仓库不包含的内容（已在 `.gitignore` 中）

由于体积和版权原因，GitHub 仓库只包含脚本与文档；以下文件需要在本机生成，不上传：

- `overlay.qcow2` — 本机 VM 的可写层（含个人数据、数 GB）
- `boot/`、`boot-cache/` — 提取/缓存的内核与 initrd（来自本机 Deepin 分区 `/boot`）
- `iso/alpine-virt-3.25.1-x86_64.iso`、`boot/vmlinuz-virt`、`boot/initramfs-virt` — 离线维护用 Alpine
- `logs/` — 运行日志与截图
- `deepin-qemu.exe`、`deepin-boot.exe` — 由 `launcher.rs`、`boot-extract.rs` 编译生成

## 构建与运行

1. 环境：Windows 11（已启用 Windows Hypervisor Platform / WHPX）、MSYS2 UCRT64 的 QEMU 11.x（`qemu-system-x86_64w.exe` 等）、Node.js（仅维护脚本需要）、Rust（编译启动器）。
2. `start-deepin.ps1` 顶部的 `$Qemu` 路径按本机 QEMU 安装位置调整；`overlay.qcow2`、`boot/` 按上面的说明准备。
3. 编译两个 Rust 工具：
   ```powershell
   rustc -O -o deepin-boot.exe boot-extract.rs   # ext4 只读引导提取器
   rustc -O -o deepin-qemu.exe launcher.rs      # 无控制台启动器
   ```
4. 创建桌面快捷方式指向 `deepin-qemu.exe`（或者直接运行 `powershell -ExecutionPolicy Bypass -File start-deepin.ps1`，后者会保留一个 PowerShell 窗口）。

> `start-deepin.ps1`、`tune-qemu.ps1` 中的进程名、`launcher.rs` 的默认目录等均按本机（`C:\Users\17408\.local\share\qemu-deepin`）配置，换机器时请自行修改。

