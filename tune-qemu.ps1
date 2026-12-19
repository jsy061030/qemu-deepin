# Apply Reims-Go style host tweaks to a running QEMU process:
#  - disable Windows EcoQoS execution-speed power throttling
#  - raise process priority to ABOVE_NORMAL (or pass -Priority high)
param([Parameter(Mandatory=$true)][int]$ProcessId, [ValidateSet('above','high','normal')][string]$Priority = 'above')

Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class QemuTune {
  [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool SetProcessInformation(IntPtr h, int cls, ref POWER_THROTTLING_STATE info, int size);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool SetPriorityClass(IntPtr h, uint cls);
  [StructLayout(LayoutKind.Sequential)] public struct POWER_THROTTLING_STATE { public uint Version; public uint ControlMask; public uint StateMask; }
  public static string Apply(uint pid, uint prio) {
    IntPtr h = OpenProcess(0x0200, false, pid); // PROCESS_SET_INFORMATION
    if (h == IntPtr.Zero) return "OpenProcess failed err=" + Marshal.GetLastWin32Error();
    var st = new POWER_THROTTLING_STATE { Version = 1, ControlMask = 1, StateMask = 0 };
    bool okEco = SetProcessInformation(h, 4, ref st, Marshal.SizeOf(typeof(POWER_THROTTLING_STATE)));
    int errEco = Marshal.GetLastWin32Error();
    bool okPrio = SetPriorityClass(h, prio);
    int errPrio = Marshal.GetLastWin32Error();
    CloseHandle(h);
    return "ecoDisabled=" + okEco + " (err=" + errEco + ") prioritySet=" + okPrio + " (err=" + errPrio + ")";
  }
}
"@

$prioClass = switch ($Priority) { 'high' { 0x80 } 'normal' { 0x20 } default { 0x8000 } }
[QemuTune]::Apply([uint32]$ProcessId, [uint32]$prioClass)
