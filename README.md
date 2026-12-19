# Linux on QEMU WebUI

在 Windows 上通过 QEMU（WHPX）直接运行已经安装在**真实磁盘分区**上的 Linux：不需要给 Windows 安装 ext4 驱动，不需要把系统复制成虚拟磁盘，不会改动真实分区或物理机引导。

项目提供 **本地 WebUI + 系统托盘**：列出物理磁盘分区供选择，配置内存/vCPU/分辨率，启动时只读读取所选分区的引导配置提取最新内核与 initrd，并可在网页里直接操作 guest 串口终端。

> GitHub: <https://github.com/jsy061030/qemu-deepin>
> 已实测环境：Windows 11 x64 + AMD Ryzen 9 7940HX + NVIDIA RTX 4070 Laptop + QEMU 11.1.2（MSYS2 UCRT64）+ **Deepin 25 社区版**（6.18.63 内核）。
> 项目是在 Deepin 25 上开发验证的，但**不是只给 Deepin 用的**：常见 ext4 + GRUB2 的 Linux 发行版（Ubuntu / Debian / Fedora / Arch 等）一般可直接使用；特殊分区/引导布局见下方“支持范围”与“AI Agent 适配”一节。
> （可执行文件沿用 `deepin-*.exe` 的历史命名，功能与发行版无关。）

---

## 一、这个项目怎么用

### 1. 前置条件
1. **Windows 10/11 x64**，BIOS 中开启 CPU 虚拟化（AMD-V / Intel VT-x）。
2. **启用 Windows 虚拟机监控程序平台（WHPX）**（管理员 PowerShell，需要重启一次）：
   ```powershell
   Get-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform   # 查看状态
   # 若未启用：
   Enable-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform -All
   bcdedit /set hypervisorlaunchtype auto
   # 重启电脑后生效
   ```
3. **QEMU 11.x for Windows**（推荐 MSYS2 UCRT64 的 QEMU 包）：
   - 安装 MSYS2 后在 UCRT64 终端执行：`pacman -S --needed mingw-w64-ucrt-x86_64-qemu`
   - WebUI 会自动在 `PATH` 与常见目录（`C:\Program Files\qemu`、`C:\msys64\ucrt64\bin` 等）查找 `qemu-system-x86_64w.exe` 与 `qemu-img.exe`；装在别处时在界面里填写路径。
4. **一个已安装在物理磁盘上的 Linux 分区**（不是虚拟磁盘）。当前提取器要求 **ext4 根分区 + GRUB2 配置**；详见“支持范围”。
5. **Rust（stable）**：仓库不包含 `.exe` 二进制，需要自行编译（rustup 安装后 `rustc` 即可，无第三方 crate 依赖）。
6. 建议**以管理员身份**运行 WebUI / QEMU（读取物理分区设备需要权限）。若可执行文件被 Defender/杀毒软件拦截，请手动放行。

### 2. 构建
在项目目录打开 PowerShell（所有文件都在项目目录内）：
```powershell
rustc -O -o deepin-webui.exe webui.rs        # WebUI + 系统托盘（内嵌 webui.html）
rustc -O -o deepin-boot.exe  boot-extract.rs # 只读 ext4 引导提取器
rustc -O -o deepin-qemu.exe  launcher.rs     # 可选：旧版直接启动器（不经过 WebUI）
```

### 3. 启动与使用
1. 双击 `deepin-webui.exe`（建议右键“以管理员身份运行”）。
   - 没有黑色控制台窗口；程序驻留到 **Windows 系统托盘**，并自动打开浏览器页面 `http://127.0.0.1:17890/`（只监听本机回环地址）。
   - 关闭浏览器后，**点击托盘图标**（或再次双击 `deepin-webui.exe`）重新调出 WebUI。
   - 托盘右键菜单：`打开 WebUI 界面` / `启动虚拟机` / `停止虚拟机` / `退出托盘`。
2. 在 WebUI 中：
   - **选择 Linux 分区**：列出物理磁盘分区；GPT 类型为 `Linux filesystem` 的分区会被标记为候选并默认预选（多块 Linux 分区时请自行确认）。
   - **虚拟机设置**：QEMU 路径（自动检测/可改）、内存（默认 8192 MB）、vCPU（默认 8）、显示后端（SDL 推荐 / GTK）、分辨率（默认 1440×900）。
   - 点击 **▶ 启动虚拟机**：首次自动创建 qcow2 overlay，并用 `deepin-boot.exe` 读取分区里的 GRUB 配置提取最新内核/initrd；随后出现 QEMU 窗口并进入 guest 登录界面。
   - 点击 **■ 停止**（QMP 优雅退出）或直接关闭 QEMU 窗口。
3. **串口终端**：WebUI 右下角可直接在 guest 的 `ttyS1` root shell 里输入命令（`↑↓` 历史、`Ctrl+C`、清屏）；旁边「启动日志」显示 `ttyS0` 启动日志。
4. 想一键打开：创建桌面快捷方式指向 `deepin-webui.exe`，工作目录设为项目目录。

### 4. 数据与安全
- **真实分区只读**：QEMU 把所选分区作为裸块设备（overlay 的只读 backing）；所有写入落在 `overlay-d<盘>p<分区>.qcow2`（若目录已有 `overlay.qcow2` 且 backing 与所选分区一致，则优先复用它）。**不要同时从物理机启动这个 Linux 分区**。
- 想丢弃虚拟机里的全部改动：关闭虚拟机后删除对应 `overlay*.qcow2`；真实分区始终未被修改，物理机仍可从原引导正常启动。
- 不要选择 Windows 系统盘、EFI 或恢复分区；WebUI 会标记这些分区但不禁止选择。
- 首次启动若 overlay 不存在，会自动执行 `qemu-img create -f qcow2 -F raw -b "\\.\HarddiskXPartitionY" overlay-dXpY.qcow2`。
- 配置（`webui.conf`）、日志（`logs/`）、内核缓存（`boot-cache/`）、overlay 都保存在项目目录内。

### 5. 支持范围
| 场景 | 状态 |
|---|---|
| **Deepin 25 社区版**（ext4 + GRUB2，ostree 部署，内核在根分区 `/boot`） | ✅ 已实测 |
| 其他发行版：**ext4 根分区、`/boot` 在根分区内、GRUB2 的 `linux`/`initrd` 或 `linuxefi`/`initrdefi` 启动项**（如 Ubuntu、Debian、Fedora、Arch 的常见安装） | ✅ 通常可用（`deepin-boot.exe` 取 `grub.cfg` 第一个 Linux 启动项，解析 `root=` 等参数并追加 `loglevel=4 console=ttyS0,115200`）；如遇到发行版差异可由 Agent 适配 |
| 单独 `/boot` 分区、`/boot/loader/entries`（systemd-boot）、非 GRUB 引导 | ⚠️ 需适配 `boot-extract.rs`（增加 boot 分区参数/解析其他引导配置） |
| 根分区是 LVM / LUKS 加密 / btrfs / xfs | ❌ 当前不支持（需要扩展只读解析器与 QEMU 参数） |
| guest 内核 initramfs 缺少 `virtio_blk` 驱动 | ⚠️ 需把 QEMU 磁盘改为 NVMe/SATA 设备（改 `webui.rs` 的 `-drive`/`-device`）或给 guest 重建 initramfs |
| Windows 未启用 WHPX / 没有管理员权限 / 重装过 QEMU 路径变化 | 按“常见问题”或让 Agent 检查 |
| ARM64 等其他架构 | ❌ 当前只支持 x86_64（不过内核是原生 x86_64，Windows 上无需模拟 CPU 跨架构） |

说明：发行版差异主要集中在**如何从分区里拿到 `/boot` 的内核、initrd 和启动参数**；只要拿到这三样，QEMU 启动与 WebUI 部分与发行版无关。

### 6. 常见问题
| 现象 | 处理 |
|---|---|
| 启动报 WHPX 错误 | 确认 `HypervisorPlatform` 已启用、`bcdedit` 中 `hypervisorlaunchtype` 为 `auto` 且已重启 |
| 打不开物理分区 / 拒绝访问 | 以管理员身份运行 `deepin-webui.exe` |
| 找不到 QEMU | 在 WebUI 填 `qemu-system-x86_64w.exe` 完整路径（同目录需有 `qemu-img.exe`） |
| 启动失败提示 ext4 / grub.cfg 失败 | 分区不是 ext4、选错分区，或发行版引导布局不同；运行 `.\deepin-boot.exe --partition "\\.\HarddiskXPartitionY"` 看具体错误，或让 Agent 适配 |
| 端口被占用 | WebUI 使用 `17890–17909`，串口 `5516/5517`，QMP `4444` |
| 页面打不开 | 手动访问 `http://127.0.0.1:17890/`，确认托盘图标已出现 |

---

## 二、如何让你的 AI Agent 适配你的电脑

把下面整段复制给你的 AI 编程 Agent（需要本机 PowerShell 执行权限，如 OpenCode / Codex / Claude Code 等）。它会先只读检查你的机器，再给出方案并征得同意后修改。

```text
你是一名熟悉 Windows、WHPX、QEMU 和 Linux 引导的工程师。请帮我在当前 Windows 电脑上部署并适配本项目
“Linux on QEMU WebUI”：用 QEMU（WHPX）启动我电脑真实磁盘分区上的 Linux，真实分区只读、所有写入进 qcow2 overlay，
用 WebUI + 系统托盘操作。不要假设我的系统是 Deepin——请先检测我装的是什么发行版和什么分区/引导布局。

【硬性安全规则】
- 先只读检查并汇报，再做修改；启用 Windows 功能、重启、安装软件前必须先征得我同意。
- 绝对不要格式化、分区、调整分区表、修改 EFI/引导项或挂载写入真实 Linux 分区；不要把 Windows 系统盘/ESP 交给虚拟机；
  不要在 Windows 上安装 ext4 驱动。
- 所有新增/修改文件只放在本项目目录内（桌面快捷方式除外），保持文件整洁，不要散落。
- 启动虚拟机前确认物理机没有同时挂载/使用那个 Linux 分区。

【适配步骤：边做边向我汇报进展和思路】
1. 环境检查：Windows 版本/架构、CPU 虚拟化、内存、磁盘空间、PowerShell 是否管理员。
   - 检查 WHPX：Get-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform
   - 检查 bcdedit /enum {current} 的 hypervisorlaunchtype
   - 若未启用：给出 Enable-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform -All 和
     bcdedit /set hypervisorlaunchtype auto，等我确认后再重启。
2. 检查 QEMU：查找 qemu-system-x86_64w.exe（或 qemu-system-x86_64.exe）、qemu-img.exe 和版本（11.x 已验证）。
   优先检查 PATH、C:\Program Files\qemu、MSYS2 的 ucrt64/mingw64 目录；没有则提出安装方案（MSYS2 UCRT64 的 QEMU 包或官方 Windows 构建）。
3. 检查 Rust：rustc --version；没有则提出安装 rustup。然后在项目目录编译：
   rustc -O -o deepin-webui.exe webui.rs
   rustc -O -o deepin-boot.exe boot-extract.rs
   rustc -O -o deepin-qemu.exe launcher.rs
4. 只读列出物理磁盘/分区（Get-Disk / Get-Partition）：
   找到我安装的 Linux 分区（常见 GPT 类型 {0fc63daf-8483-4772-8e79-3d69d8477de4}，也可能显示 Unknown/无盘符）；
   告诉我它的设备路径 "\\.\HarddiskXPartitionY"、大小、磁盘型号，有多个候选时先问我。禁止选择 Windows 系统/EFI/恢复分区。
5. 测试引导提取：
   .\deepin-boot.exe --partition "\\.\HarddiskXPartitionY"
   成功会输出 KERNEL= / INITRD= / APPEND= 三行。若失败，把完整错误贴给我，并判断原因；根据我的发行版做必要适配
   （改 boot-extract.rs 或启动参数，改完重新编译 rustc -O -o deepin-boot.exe boot-extract.rs），常见情况：
   - 根分区不是 ext4（btrfs / xfs / LVM / LUKS）：当前不支持，先告诉我限制和可选方案，不要乱写分区。
   - /boot 是单独分区：从分区列表中找到它，扩展 boot-extract.rs 支持指定 boot 分区（例如加 --boot-partition），或给出安全方案。
   - 没有 /boot/grub/grub.cfg：可能是 systemd-boot（/boot/loader/entries/*.conf）或其它引导；需要解析对应配置里的
     linux / initrd / options，并适配 boot-extract.rs。
   - grub.cfg 写法不同（如 linuxefi/initrdefi、不同内核路径、root=PARTUUID=、$vt_handoff 等）：检查解析逻辑并针对实际内容修改。
   - initramfs 缺 virtio_blk：改用 NVMe/SATA 控制器（改 webui.rs 中 start_vm() 的 -drive/-device 参数）或给 guest 重建 initramfs。
   - 先做 dry-run / 只读测试，确认拿到的内核版本、initrd、cmdline 合理后再继续。
6. 配置 webui.conf（或让我在 WebUI 确认）：partition、qemu、memory、vcpus、display=sdl、width/height；
   overlay 由程序首次启动自动创建（overlay-dXpY.qcow2，或复用 backing 匹配的 overlay.qcow2）。
   给 deepin-webui.exe 创建桌面快捷方式。
7. 以管理员身份启动 deepin-webui.exe（驻留托盘并打开 http://127.0.0.1:17890/），用 WebUI 或 API 启动虚拟机：
   确认 QEMU 进程出现、WebUI 状态为运行中、guest 能到登录/桌面、串口终端可输入命令；再测试停止与再次启动。
   若 guest 黑屏/分辨率或缩放出问题，检查显示后端（SDL 需 DPI 设置，已内置）、分辨率配置以及 guest 是否支持 virtio-gpu。
8. 最后汇报：本机发行版识别结果、QEMU 路径、分区设备路径、生成的 overlay、对源码做过的任何改动、测试结果、日常启动/停止/回滚方法。
   如果某步失败，给出真实错误和建议，不要假装成功。
```

### Agent 可能用到的本机命令
```powershell
Get-ComputerInfo | Select-Object WindowsProductName,OsArchitecture,CsTotalPhysicalMemory
Get-CimInstance Win32_Processor | Select-Object Name,NumberOfCores,NumberOfLogicalProcessors,VirtualizationFirmwareEnabled
Get-WindowsOptionalFeature -Online -FeatureName HypervisorPlatform
Get-Disk | Format-Table Number,FriendlyName,@{n='GB';e={[math]::Round($_.Size/1GB)}}
Get-Partition | Format-Table DiskNumber,PartitionNumber,DriveLetter,@{n='GB';e={[math]::Round($_.Size/1GB,2)}},Type,GptType
Get-Volume | Format-Table DriveLetter,FileSystemLabel,FileSystem,@{n='GB';e={[math]::Round($_.Size/1GB,1)}}
.\deepin-boot.exe --partition "\\.\HarddiskXPartitionY"
```

### 源码里与“发行版相关”的位置
- `boot-extract.rs`：ext4 只读解析 + `/boot/grub/grub.cfg` 解析（支持 `linux`/`linuxefi`、`initrd`/`initrdefi`，取第一个 Linux 启动项，过滤 `splash/quiet/video=efifb:nobgrt/$变量` 后追加 `loglevel=4 console=ttyS0,115200`）；适配新发行版/引导主要改这里。
- `webui.rs`：QEMU 参数在 `start_vm()`（磁盘 `virtio-blk`、显示 `virtio-vga-gl` + `sdl/gtk,gl=on`、串口 `5516/5517`、QMP `4444`）；分区列表、配置、API、托盘也在这里。
- `webui.html`：前端页面（会被 `include_str!` 内嵌进 `deepin-webui.exe`，改完需重新 `rustc` 编译）。

---

## 三、工作原理与文件

```text
真实 Linux 分区 \\.\HarddiskXPartitionY   （只读 backing，Windows 不解析 ext4）
        │
        ├── qcow2 overlay（overlay-dXpY.qcow2 / overlay.qcow2）——所有写入都在这里
        │
        └── deepin-boot.exe：只读解析所选分区的 ext4 → /boot/grub/grub.cfg
                → 取第一个 Linux 启动项的 vmlinuz / initrd / 内核参数 → 缓存到 boot-cache/
                        │
                        ▼
        QEMU (WHPX + virtio-blk + virtio-vga-gl virgl blob + SDL) → Linux 桌面
```

- **图形**：`virtio-vga-gl` + `virgl` + `blob=true,hostmem=2G`，OpenGL 跑在宿主独显上；`SDL` 后端 + `SDL_WINDOWS_DPI_AWARENESS=permonitorv2` 做 1:1 像素呈现（默认 1440×900）。其他发行版如果桌面是 Wayland/GNOME/KDE，分辨率由 guest 自身设置管理；QEMU 侧同样传递 EDID 与模式。
- **主机调优**：启动 QEMU 后自动关闭其 Windows EcoQoS 节流、优先级提到 AboveNormal。
- **引导提取**：`deepin-boot.exe` 纯 Rust 标准库实现（ext4 superblock / group descriptor / inode / extent / 目录解析），只读操作，不依赖 Windows ext4 驱动。

| 路径 | 说明 |
|---|---|
| `deepin-webui.exe` / `webui.rs` / `webui.html` | **WebUI + 系统托盘主程序**（构建产物 + 源码；文件名沿用历史命名） |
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
- 仓库只包含源码与文档；`overlay*.qcow2`、`boot-cache/`、`logs/`、`webui.conf`、编译产物 `.exe` 等由 `.gitignore` 排除，运行时本机生成。
- 旧版 `start-deepin.ps1` 的 QEMU 路径按原作者本机配置，仅作参考；通用部署请用 WebUI 与上面的 Agent 指令。
