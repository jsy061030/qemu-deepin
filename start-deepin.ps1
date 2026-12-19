# Launcher for Deepin 25 running in QEMU (WHPX + virtio-gpu virgl + overlay on the real partition)
# Keeps all files inside this folder; can be started from the desktop shortcut.
$ErrorActionPreference = 'Stop'

$Dir     = $PSScriptRoot
$Qemu    = 'C:\Binaries\msys2\ucrt64\bin\qemu-system-x86_64w.exe'
$Kernel  = Join-Path $Dir 'boot-cache\vmlinuz-6.18.63-amd64-desktop-rolling'
$Initrd  = Join-Path $Dir 'boot-cache\initrd.img-6.18.63-amd64-desktop-rolling'
$Overlay = Join-Path $Dir 'overlay.qcow2'
$LogDir  = Join-Path $Dir 'logs'

function Show-Error([string]$msg) {
    try {
        Add-Type -AssemblyName System.Windows.Forms -ErrorAction SilentlyContinue
        [System.Windows.Forms.MessageBox]::Show($msg, 'Deepin 25 (QEMU)', 'OK', 'Error') | Out-Null
    } catch {}
}

try {
    foreach ($p in @($Qemu, $Kernel, $Initrd, $Overlay)) {
        if (-not (Test-Path -LiteralPath $p)) { throw "Missing file: $p" }
    }
    New-Item -ItemType Directory -Force -Path $LogDir | Out-Null

    # If a QEMU VM is already running, just bring its window to the front instead of starting a second one.
    $existing = Get-Process -Name 'qemu-system-x86_64', 'qemu-system-x86_64w' -ErrorAction SilentlyContinue
    if ($existing) {
        try {
            Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class QemuFg {
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
}
"@
            foreach ($q in $existing) {
                $q.Refresh()
                $h = $q.MainWindowHandle
                if ($h -ne [IntPtr]::Zero) {
                    [QemuFg]::ShowWindow($h, 9) | Out-Null
                    [QemuFg]::keybd_event(0x12, 0, 0, [UIntPtr]::Zero)
                    [QemuFg]::keybd_event(0x12, 0, 2, [UIntPtr]::Zero)
                    [QemuFg]::SetForegroundWindow($h) | Out-Null
                    [QemuFg]::BringWindowToTop($h) | Out-Null
                }
            }
        } catch {}
        exit 0
    }

    # SDL2 on Windows is DPI-unaware by default (Windows would stretch the window by 150%).
    # These hints make it per-monitor DPI aware v2 and keep pixel sizes 1:1 with the guest mode.
    $env:SDL_WINDOWS_DPI_AWARENESS = 'permonitorv2'
    $env:SDL_WINDOWS_DPI_SCALING   = '0'
    $env:SDL_VIDEO_CENTERED        = '1'

    $dF = $Dir -replace '\\', '/'
    $serialLog = "$dF/logs/launcher-serial.log"
    Remove-Item (Join-Path $LogDir 'launcher-serial.log') -Force -ErrorAction SilentlyContinue

    # Default boot target (fallback): files extracted earlier. Prefer the on-the-fly ext4 extractor
    # (deepin-boot.exe), which reads the current default entry from /boot/grub/grub.cfg and caches
    # the matching kernel/initrd under boot-cache/, so Deepin kernel updates are picked up automatically.
    $bootKernel = "$dF/boot-cache/vmlinuz-6.18.63-amd64-desktop-rolling"
    $bootInitrd = "$dF/boot-cache/initrd.img-6.18.63-amd64-desktop-rolling"
    $append = 'root=UUID=0b3a1219-8e8e-437d-b941-9be24b01450d ostree=auto locales=zh_CN.UTF-8 rng_core.default_quality=1000 efi-pstore.pstore_disable=N loglevel=4 console=ttyS0,115200'
    $bootSource = 'fallback'

    $extractor = Join-Path $Dir 'deepin-boot.exe'
    if (Test-Path -LiteralPath $extractor) {
        try {
            $lines = & $extractor 2>$null
            if ($LASTEXITCODE -eq 0) {
                $kv = @{}
                foreach ($l in $lines) {
                    if ($l -match '^([A-Z]+)=(.*)$') { $kv[$Matches[1]] = $Matches[2] }
                }
                if ($kv.ContainsKey('KERNEL') -and $kv.ContainsKey('INITRD') -and $kv.ContainsKey('APPEND') -and
                    (Test-Path -LiteralPath $kv['KERNEL']) -and (Test-Path -LiteralPath $kv['INITRD'])) {
                    $bootKernel = ($kv['KERNEL'] -replace '\\', '/')
                    $bootInitrd = ($kv['INITRD'] -replace '\\', '/')
                    $append = $kv['APPEND']
                    $bootSource = 'ext4-auto'
                }
            }
        } catch {}
    }

    $qemuArgs = @(
        '-accel', 'whpx'
        '-machine', 'q35'
        '-cpu', 'max'
        '-smp', '8'
        '-m', '8192'
        '-name', 'deepin25'
        '-display', 'sdl,gl=on'
        '-device', 'virtio-vga-gl,max_outputs=1,blob=true,hostmem=2G,xres=1440,yres=900'
        '-device', 'qemu-xhci', '-device', 'usb-kbd', '-device', 'usb-tablet'
        '-monitor', 'none'
        # ttyS0: log only; ttyS1: root rescue shell (qemu-rootshell.service inside the overlay)
        '-chardev', "socket,id=ser0,host=127.0.0.1,port=5516,server=on,wait=off,logfile=$serialLog,logappend=on"
        '-serial', 'chardev:ser0'
        '-chardev', 'socket,id=ser1,host=127.0.0.1,port=5517,server=on,wait=off'
        '-serial', 'chardev:ser1'
        '-qmp', 'tcp:127.0.0.1:4444,server=on,wait=off'
        '-kernel', $bootKernel
        '-initrd', $bootInitrd
        '-append', "`"$append`""
        '-drive', "file=$dF/overlay.qcow2,format=qcow2,if=virtio,cache=unsafe"
        '-netdev', 'user,id=n0', '-device', 'virtio-net-pci,netdev=n0'
    )

    $proc = Start-Process -FilePath $Qemu -ArgumentList $qemuArgs -WorkingDirectory $Dir `
        -RedirectStandardError (Join-Path $LogDir 'qemu-stderr.log') `
        -RedirectStandardOutput (Join-Path $LogDir 'qemu-stdout.log') `
        -PassThru -WindowStyle Normal

    # Give QEMU a moment to initialize; report early failures instead of vanishing silently.
    Start-Sleep -Seconds 2
    if ($proc.HasExited) {
        $err = Get-Content (Join-Path $LogDir 'qemu-stderr.log') -ErrorAction SilentlyContinue | Select-Object -First 12
        throw "QEMU exited immediately (code $($proc.ExitCode)).`n$($err -join "`n")"
    }

    # Same host tuning as tune-qemu.ps1: disable EcoQoS execution-speed throttling, AboveNormal priority.
    try { & (Join-Path $Dir 'tune-qemu.ps1') -ProcessId $proc.Id | Out-File -Append -Encoding utf8 (Join-Path $LogDir 'launcher.log') } catch {}

    Add-Content -Path (Join-Path $LogDir 'launcher.log') -Encoding utf8 -Value ("{0} started QEMU pid={1} boot={2} kernel={3}" -f (Get-Date -Format 'yyyy-MM-dd HH:mm:ss'), $proc.Id, $bootSource, (Split-Path $bootKernel -Leaf))
    exit 0
} catch {
    Show-Error $_.Exception.Message
    exit 1
}

