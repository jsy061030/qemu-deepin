# Deepin 25 · QEMU WebUI

在 Windows 上通过 QEMU（WHPX）直接运行已经安装在**真实磁盘分区**上的 Linux（深度 Deepin 25 社区版，x86_64）。
不需要给 Windows 安装 ext4 驱动，不需要把系统复制成虚拟磁盘，不会改动真实分区或物理机引导。

项目提供 **本地 WebUI + 系统托盘**：列出物理磁盘分区供选择，配置内存/vCPU/分辨率，自动读取所选分区里的 GRUB 配置提取最新内核与 initrd，并可实时操作 guest 串口终端。

> GitHub: <https://github.com/jsy061030/qemu-deepin>
> 已验证环境：Windows 11 x64 + AMD Ryzen 9 7940HX + NVIDIA RTX 4070 Laptop + QEMU 11.1.2 (MSYS2 UCRT64) + Deepin 25 社区版（6.18.63 内核）。

---

## 一、这个项目怎么用

### 1. 前置条件
1. **Windows 10/11 x64**，BIOS 中开启 CPU 虚拟化（AMD-V / Intel VT-x）。
2. **启用 Windows 虚拟机监控程序平台（WHPX）**（需管理员 PowerShell + 重启一次）：
   ```powershell
   # 查看状态
   Get-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform
   # 未启用时：
   Enable-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform -All
   bcdedit /set hypervisorlaunchtype auto
   # 重启电脑后生效
   ```
3. **QEMU 11.x for Windows**（推荐 MSYS2 UCRT64 的 QEMU 包）：
   - 安装 MSYS2 后在 UCRT64 终端执行：`pacman -S --needed mingw-w64-ucrt-x86_64-qemu`
   - WebUI 会自动在 `PATH` 与常见目录（`C:\Program Files\qemu`、`C:\msys64\ucrt64\bin` 等）里找 `qemu-system-x86_64w.exe` 和 `qemu-img.exe`；装在别处时在界面里填写路径即可。
4. **一个已安装 Linux 的真实分区**：要求 **ext4 文件系统 + GRUB2 配置**（当前主要面向 Deepin 25；见下方“支持范围”）。这是物理磁盘上的普通分区，不是虚拟磁盘。
5. **Rust（stable）**：仓库不包含 `.exe` 二进制，需要自行编译（装好 rustup 后 `rustc` 即可，无第三方 crate 依赖）。
6. 建议**以管理员身份**运行 WebUI / QEMU（打开物理分区设备需要权限）。若 `deepin-webui.exe` 被杀毒软件拦截，请手动放行。

### 2. 构建
在本项目目录（所有文件都在这里，不散落）打开 PowerShell：
```powershell
rustc -O -o deepin-webui.exe webui.rs     # WebUI + 系统托盘主程序（内嵌 webui.html）
rustc -O -o deepin-boot.exe  boot-extract.rs  # 只读 ext4 引导提取器
rustc -O -o deepin-qemu.exe  launcher.rs      # 可选的旧版直接启动器
```
构建完成后会得到 `deepin-webui.exe`、`deepin-boot.exe`（以及可选的 `deepin-qemu.exe`）。

### 3. 启动与使用
1. 双击 `deepin-webui.exe`（建议先右键“以管理员身份运行”）。
   - 程序**没有黑色控制台窗口**，会驻留到 Windows **系统托盘**，并自动打开浏览器页面：`http://127.0.0.1:17890/`（仅监听本机回环地址，不对外开放）。
   - 关闭浏览器后，**点击托盘图标**（或再次双击 `deepin-webui.exe`）即可重新调出 WebUI。
   - 托盘右键菜单：`打开 WebUI 界面` / `启动虚拟机` / `停止虚拟机` / `退出托盘`。
2. 在 WebUI 中：
   - **选择 Linux 分区**：自动列出物理磁盘分区，GPT 类型为 `Linux filesystem` 的会标记为“Linux 分区候选”，首次会自动预选一个。
   - **虚拟机设置**：QEMU 路径（自动检测/可改）、内存（默认 8192 MB）、vCPU（默认 8）、显示后端（SDL 推荐 / GTK）、分辨率（默认 1440×900）。
   - 点击 **▶ 启动虚拟机**：首次会自动创建 qcow2 overlay 并提取最新内核/initrd；随后出现 QEMU 窗口并自动登录 guest 桌面。
   - 点击 **■ 停止**（QMP 优雅退出）或直接关闭 QEMU 窗口。
3. **串口终端**：WebUI 右下角可直接操作 guest 的 `ttyS1` root shell（输入命令、↑↓ 历史、Ctrl+C、清屏）；旁边「启动日志」显示 `ttyS0` 启动日志。
4. 想让桌面快捷方式一键启动：新建快捷方式指向 `deepin-webui.exe`，工作目录设为项目目录。

### 4. 数据与安全
- **真实分区只读**：QEMU 把所选分区当裸块设备（overlay 的只读 backing）；所有写入落在 `overlay-d<盘>p<分区>.qcow2`（若目录里已有 `overlay.qcow2` 且 backing 正好是所选分区，则优先复用它）。**不要同时从物理机启动这个 Linux 分区**。
- 想丢弃虚拟机里的全部改动：关闭虚拟机，删除对应的 `overlay*.qcow2` 即可；真实分区始终未被修改，物理机可照常从 UEFI 启动原系统。
- 不要选择 Windows 系统盘、EFI 或恢复分区；WebUI 会标记这些分区但不禁止选择。
- 首次启动会自动创建 overlay（`qemu-img create -f qcow2 -F raw -b "\\.\HarddiskXPartitionY" ...`）；若镜像不存在，说明目录内还没有 `qemu-img.exe` 或路径有误。
- 所有配置文件（`webui.conf`）、日志（`logs/`）、内核缓存（`boot-cache/`）、overlay 都在项目目录内。

### 5. 支持范围
- ✅ 当前已验证：**Deepin 25 社区版（ext4 + GRUB2，ostree 部署）**，内核/initrd 位于根分区 `/boot`。
- ⚠️ 其他发行版（Ubuntu/Debian/Fedora/Arch…）：只要根分区是 ext4、`/boot/grub/grub.cfg` 存在且 GRUB 启动项是常见的 `linux /boot/vmlinuz-… root=…` + `initrd /boot/initrd…` 格式，通常可用；`deepin-boot.exe` 会从命令行读取 `root=` 等参数并追加串口日志参数。
- ❌ 暂不支持：单独 `/boot` 分区、LVM、LUKS 加密、btrfs/xfs 根分区、非 GRUB 引导（systemd-boot 等）；这些需要修改 `boot-extract.rs` 或 QEMU 磁盘配置。
- guest 内核/initramfs 需要带 `virtio_blk` 驱动（目前磁盘是 virtio-blk）；Deepin 25 自带。

### 6. 常见问题
| 现象 | 处理 |
|---|---|
| 启动报 WHPX 错误 | 确认 `HypervisorPlatform` 已启用、`bcdedit` 里 `hypervisorlaunchtype` 为 `auto`，并且已重启 |
| 打不开物理分区 / 拒绝访问 | 用管理员身份运行 `deepin-webui.exe` |
| 找不到 QEMU | 在 WebUI 填写 `qemu-system-x86_64w.exe` 的完整路径（同目录要有 `qemu-img.exe`） |
| 启动失败提示 ext4/grub.cfg 失败 | 分区不是 ext4、分区选错、或发行版 GRUB 格式不同；可在命令行运行 `.\deepin-boot.exe --partition "\\.\HarddiskXPartitionY"` 看具体错误，或让 AI Agent 适配（见下一节） |
| 端口被占用 | WebUI 使用 `17890–17909`，串口 `5516/5517`，QMP `4444`；确认没有其他 QEMU 占用 |
| 没有权限/页面打不开 | 手动访问 `http://127.0.0.1:17890/`，检查托盘图标是否已出现 |

---

## 二、如何让你的 AI Agent 适配你的电脑

把下面整段内容复制给你的 AI 编程 Agent（需要有本机 PowerShell 执行权限，如 OpenCode / Codex / Claude Code 等）。它会先只读检查你的机器，给出方案并征求同意后再修改系统设置。

```text
你是一名熟悉 Windows、WHPX 和 QEMU 的工程师。请帮我在这台 Windows 电脑上部署并适配当前项目“Deepin 25 · QEMU WebUI”：
它的目标是用 QEMU（WHPX）启动我电脑上真实磁盘分区里的 Linux（当前版本面向 ext4 + GRUB2、已用 Deepin 25 验证），真实分区只读，所有写入进 qcow2 overlay，WebUI + 系统托盘操作。

【硬性安全规则】
- 先只读检查并汇报，再做修改；涉及系统功能启用、重启、安装软件前先征得我同意。
- 绝对不要格式化、分区、调整分区表、修改 EFI/引导项或挂载写入真实 Linux 分区；不要把 Windows 系统盘/ESP 交给虚拟机；不要在 Windows 上安装 ext4 驱动。
- 所有新增/修改文件只放在本项目目录内，保持文件整洁，不要散落到桌面或临时目录（桌面快捷方式除外）。
- 每次启动虚拟机前确认物理机没有同时挂载/使用那个 Linux 分区。

【请按以下步骤适配，并随时汇报进展和思路】
1. 检查环境：Windows 版本/架构、CPU 虚拟化、内存、可用磁盘；确认当前 PowerShell 是否管理员。
   - 检查 WHPX：Get-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform
   - 检查 bcdedit /enum {current} 里的 hypervisorlaunchtype
   - 若 WHPX 未启用：给出 Enable-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform -All 和 bcdedit /set hypervisorlaunchtype auto 命令，提醒需要重启一次并等我确认后再执行重启。
2. 检查 QEMU：查找 qemu-system-x86_64w.exe（或 qemu-system-x86_64.exe）、qemu-img.exe 以及版本（需要较新的 QEMU，11.x 已验证）。优先自动检测 PATH、C:\Program Files\qemu、MSYS2 UCRT64/ MINGW64 等目录；若没有，提出安装方案（MSYS2 UCRT64 的 QEMU 包或官方 Windows 构建），安装后验证文件存在。
3. 检查 Rust：rustc --version；若没有，提出安装 rustup 的方案。然后在项目目录编译：
   rustc -O -o deepin-webui.exe webui.rs
   rustc -O -o deepin-boot.exe boot-extract.rs
   rustc -O -o deepin-qemu.exe launcher.rs
4. 只读列出物理磁盘分区（Get-Disk / Get-Partition）：找出已安装 Linux 的分区，通常 GPT 类型为 {0fc63daf-8483-4772-8e79-3d69d8477de4}（Linux filesystem）；给出它的设备路径 "\\.\HarddiskXPartitionY"、大小、磁盘型号。不确定时问我，禁止猜测或选择系统/EFI/恢复分区。
5. 测试引导提取器：
   .\deepin-boot.exe --partition "\\.\HarddiskXPartitionY"
   成功应输出 KERNEL= / INITRD= / APPEND= 三行（首次会在 boot-cache/ 提取内核与 initrd）。
   若失败，把完整错误贴给我；检查分区是否 ext4、/boot/grub/grub.cfg 是否存在、GRUB 写法是否不同。若需要支持其他发行版（如单独 /boot、linuxefi、不同路径等），修改 boot-extract.rs 并重新编译；先说明改动方案。
6. 写入/确认 webui.conf（或让我在 WebUI 里确认）：partition、qemu、memory、vcpus、display=sdl、width/height；overlay 由程序自动生成（overlay-dXpY.qcow2，或复用已匹配的 overlay.qcow2）。给 deepin-webui.exe 创建桌面快捷方式。
7. 以管理员身份启动 deepin-webui.exe（不弹控制台、驻留托盘并打开 http://127.0.0.1:17890/），使用 WebUI/API 启动虚拟机，确认 QEMU 进程出现、guest 能启动、WebUI 状态为运行中、串口终端可输入命令；然后测试停止。
8. 最后输出：本机实际使用的 QEMU 路径、分区设备路径、生成的 overlay 文件名、测试过哪些功能、以及我日常如何启动/停止/回滚（关闭窗口、托盘图标、删除 overlay 等）。若某步失败，给出真实错误和建议，不要假装成功。
```

### 适配其他发行版/特殊分区时，Agent 可能要看的地方
- `boot-extract.rs`：解析器目前假设根分区是 ext4、`/boot` 在根分区内、`/boot/grub/grub.cfg` 中第一个 `linux …` / `initrd …`（也识别 `linuxefi` / `initrdefi`）是目标项，并会从参数中过滤 `splash/quiet/video=efifb:nobgrt/$变量` 后追加 `loglevel=4 console=ttyS0,115200`。
- `webui.rs`：QEMU 参数在 `start_vm()`，分区列表/配置/API/托盘逻辑都在这里；端口 `17890`、串口 `5516/5517`、QMP `4444`。`webui.html` 是前端（内嵌进 exe）。
- 若 guest 的 initramfs 没有 `virtio_blk`，需要把磁盘改成 guest 支持的控制器（如 SATA/NVMe）并同步修改 `start_vm()` 的 `-drive`/`-device` 参数；若 guest 需要其他内核参数（如 LUKS/LVM），也要改 `boot-extract.rs` 或启动参数。

---

## 三、工作原理与目录

```text
真实 Linux 分区 \\.\HarddiskXPartitionY   （只读 backing，Windows 不解析 ext4）
        │
        ├── qcow2 overlay（overlay-dXpY.qcow2 / overlay.qcow2）——所有写入都在这里
        │
        └── deepin-boot.exe：只读解析所选分区的 ext4 → /boot/grub/grub.cfg
                → 取第一个 Linux 启动项的 vmlinuz / initrd / 内核参数
                → 缓存到 boot-cache/
                        │
                        ▼
        QEMU (WHPX + virtio-blk + virtio-gpu-gl virgl blob + SDL) → Deepin 桌面
```

- **图形**：`virtio-vga-gl` + `virgl` + `blob=true,hostmem=2G`，OpenGL 在宿主独显上执行；`SDL` 后端 + `SDL_WINDOWS_DPI_AWARENESS=permonitorv2` 做 1:1 像素呈现（1440×900 默认）。
- **主机调优**：启动 QEMU 后自动关闭其 Windows EcoQoS 节流并把进程优先级提到 AboveNormal。
- **引导提取**：`deepin-boot.exe` 纯 Rust 标准库实现（ext4 superblock / group descriptor / inode / extent / dir 解析），只读操作；内核升级后自动跟随 `grub.cfg` 变化。

| 路径 | 说明 |
|---|---|
| `deepin-webui.exe` / `webui.rs` / `webui.html` | **WebUI + 系统托盘主程序**（构建产物 + 源码） |
| `deepin-boot.exe` / `boot-extract.rs` | 只读 ext4 引导提取器（构建产物 + 源码） |
| `deepin-qemu.exe` / `launcher.rs` | 可选的旧版无控制台直接启动器（不使用 WebUI） |
| `start-deepin.ps1` / `tune-qemu.ps1` | 旧版 PowerShell 启动/调优脚本（保留兼容） |
| `qmp.js` / `serial-cli.js` | 调试小程序（需 Node.js） |
| `boot-cache/` | 自动提取的内核/initrd 缓存（运行时生成，含 `.meta` 校验） |
| `overlay*.qcow2` | VM 可写层（运行时生成/已有；真实分区只读 backing） |
| `webui.conf` | WebUI 保存的配置（运行时生成） |
| `logs/` | 启动日志、串口日志、QEMU stderr（运行时生成） |

## 四、WebUI API（仅本地 127.0.0.1）
- `GET /api/state` — 配置、VM 状态、PID、内核、启动日志尾部
- `GET /api/partitions` — 物理磁盘分区列表
- `POST /api/config` — 保存设置（form: partition/qemu/memory/vcpus/display/width/height）
- `POST /api/start` — 保存设置并启动 VM
- `POST /api/stop` — 停止 VM（QMP quit，失败则终止进程）
- `GET /api/term?after=<n>` — 轮询串口终端输出（ttyS1 root shell）
- `POST /api/term/input` — 向串口终端写入输入（form 字段 `data`）

## 五、仓库说明
- 仓库只包含源码与文档；`overlay*.qcow2`、`boot-cache/`、`logs/`、`webui.conf`、编译产物 `.exe` 等均通过 `.gitignore` 排除，运行时在本机生成。
- 旧版 `start-deepin.ps1` 中的 QEMU 路径按原作者本机配置，仅作参考；通用部署请使用 WebUI 与上面的 Agent 指令。
