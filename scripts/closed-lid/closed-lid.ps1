# Keeps one display on a PC that runs with its lid closed or with no monitor
# (dasio#296). With no display Windows draws nothing: Resolume Arena stops at
# its start-up window, other apps' windows stay blank. While no display is
# attached, RustDesk's virtual one (the usbmmidd driver) is plugged in; once a
# real one is there (the lid opened, a projector) it is taken out, so the
# real displays keep their order.
#   closed-lid.ps1 -Install   the logon task of the user who runs it, started now
#   closed-lid.ps1 -Remove    the task away
#   closed-lid.ps1            the watch itself (the task's action)
# -FunctionsOnly: only the functions, for test-closed-lid.ps1.
param([switch]$Install, [switch]$Remove, [switch]$FunctionsOnly, [int]$EveryS = 2)
$ErrorActionPreference = 'Stop'
$task = 'dasio closed-lid display'
$log = Join-Path $env:LOCALAPPDATA 'dasio\closed-lid.log'

$virtualName = 'USB Mobile Monitor Virtual Display'

# What the attached displays (their adapters' names) ask for: 'in' with none
# at all, 'out' with the virtual one beside a real one, '' otherwise. Windows
# names the stand-in it shows with no display WinDisc.
function Get-Step([string[]]$Attached) {
    $real = @($Attached | Where-Object { $_ -and $_ -notlike "*$virtualName*" -and $_ -ne 'WinDisc' })
    $virtual = @($Attached | Where-Object { $_ -like "*$virtualName*" })
    if ($real.Count -eq 0 -and $virtual.Count -eq 0) { return 'in' }
    if ($real.Count -gt 0 -and $virtual.Count -gt 0) { return 'out' }
    return ''
}
if ($FunctionsOnly) { return }

if ($Remove) {
    Stop-ScheduledTask -TaskName $task
    Unregister-ScheduledTask -TaskName $task -Confirm:$false
    "removed: $task"
    return
}
if ($Install) {
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    $action = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    $logon = New-ScheduledTaskTrigger -AtLogOn -User $me
    # Every 5 minutes too: a watch that ended starts again (a running one stays).
    $again = New-ScheduledTaskTrigger -Once -At (Get-Date).Date -RepetitionInterval (New-TimeSpan -Minutes 5)
    $who = New-ScheduledTaskPrincipal -UserId $me -LogonType Interactive -RunLevel Highest
    $set = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -StartWhenAvailable -Priority 5
    Register-ScheduledTask -TaskName $task -Action $action -Trigger $logon, $again -Principal $who -Settings $set -Force | Out-Null
    Start-ScheduledTask -TaskName $task
    "installed: $task for $me"
    return
}

New-Item -ItemType Directory -Force (Split-Path $log) | Out-Null
function Write-Log([string]$m) {
    if ((Test-Path $log) -and (Get-Item $log).Length -gt 1MB) { Move-Item $log "$log.1" -Force }
    "$((Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')) $m" | Add-Content $log
}
Add-Type -Namespace ClosedLid -Name Native -MemberDefinition @'
[StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
public struct DisplayDevice {
    public int cb;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string DeviceName;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=128)] public string DeviceString;
    public int StateFlags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=128)] public string DeviceID;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=128)] public string DeviceKey;
}
[DllImport("user32.dll", CharSet=CharSet.Unicode)]
static extern bool EnumDisplayDevices(string device, uint index, ref DisplayDevice d, uint flags);
// The adapters attached to the desktop (state flag 1), by name.
public static string[] Attached() {
    var names = new System.Collections.Generic.List<string>();
    for (uint i = 0; ; i++) {
        var d = new DisplayDevice();
        d.cb = Marshal.SizeOf(d);
        if (!EnumDisplayDevices(null, i, ref d, 0)) break;
        if ((d.StateFlags & 1) != 0) names.Add(d.DeviceString);
    }
    return names.ToArray();
}
[DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)]
static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFile(string n, uint a, uint s, IntPtr sa, uint c, uint f, IntPtr t);
[DllImport("kernel32.dll", SetLastError=true)]
static extern bool DeviceIoControl(Microsoft.Win32.SafeHandles.SafeFileHandle h, uint code, byte[] inb, uint inl, IntPtr outb, uint outl, out uint ret, IntPtr ov);
// RustDesk's own call (virtual_display_manager.rs, amyuni_idd). Returns the
// Windows error, 0 when it went through.
public static int Plug(string path, bool on) {
    using (var h = CreateFile(path, 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero)) {
        if (h.IsInvalid) return Marshal.GetLastWin32Error();
        uint ret;
        var cmd = new byte[] { (byte)(on ? 0x10 : 0), 0, 0, 0 };
        return DeviceIoControl(h, 2307084, cmd, 4, IntPtr.Zero, 0, out ret, IntPtr.Zero) ? 0 : Marshal.GetLastWin32Error();
    }
}
'@
$class = 'HKLM:\SYSTEM\CurrentControlSet\Control\DeviceClasses\{b5ffd75f-da40-4353-8ff8-b6daf6f1d8ca}'
Write-Log "watch started, attached: $([ClosedLid.Native]::Attached() -join ', ')"
$want = ''; $seen = 0; $lastError = ''
while ($true) {
    $attached = @([ClosedLid.Native]::Attached())
    $now = Get-Step $attached
    if ($now -ne $want) { $want = $now; $seen = 0 }
    $seen++
    # The same on two looks in a row: a display mode switch passes by.
    if ($want -and $seen -ge 2) {
        $sub = Get-ChildItem $class -ErrorAction SilentlyContinue | Select-Object -First 1
        $why = if ($sub) {
            $e = [ClosedLid.Native]::Plug(('\\?\' + ($sub.PSChildName -replace '^##\?#', '')), $want -eq 'in')
            if ($e) { "Windows error $e" } else { '' }
        } else { 'no usbmmidd virtual display driver (RustDesk installs it)' }
        if ($why -ne $lastError -or -not $why) { Write-Log "virtual display $want$(if ($why) { " FAILED: $why" }), attached before: $($attached -join ', ')" }
        $lastError = $why
        $want = ''; $seen = 0
        Start-Sleep -Seconds 5
    }
    Start-Sleep -Seconds $EveryS
}
