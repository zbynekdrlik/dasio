# Keeps one display on a PC that runs with its lid closed or with no monitor
# (dasio#296). With no display Windows draws nothing: Resolume Arena stops at
# its start-up window, other apps' windows stay blank. While no display is
# attached, RustDesk's virtual one (the usbmmidd driver) is plugged in; once a
# real one is there (the lid opened, a projector) it is taken out, so the
# real displays keep their order.
#   closed-lid.ps1 -Install   the logon task of the user who runs it, started now
#   closed-lid.ps1 -Remove    the task away, the virtual display out
#   closed-lid.ps1            the watch itself (the task's action)
# -FunctionsOnly: only the functions, for test-closed-lid.ps1.
param([switch]$Install, [switch]$Remove, [switch]$Unplug, [switch]$FunctionsOnly, [int]$EveryS = 2)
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
    # The virtual display goes with it (a real one takes over, or none).
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Unplug
    Unregister-ScheduledTask -TaskName $task -Confirm:$false
    "removed: $task"
    return
}
if ($Install) {
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    # The console's user: an install through another admin's UAC prompt
    # would watch a desktop nobody uses.
    $console = (Get-CimInstance Win32_ComputerSystem).UserName
    if ($console -and $console -ne $me) { throw "run it as the logged-in user $console, not $me; nothing changed" }
    # The task runs a copy no user can change, kept where dasio keeps its tools.
    $toolDir = Join-Path $env:ProgramData 'dasio\tools'
    $script = $PSCommandPath
    if ((Split-Path $script) -ne $toolDir) {
        New-Item -ItemType Directory -Force $toolDir | Out-Null
        Copy-Item $script $toolDir -Force
        $script = Join-Path $toolDir (Split-Path $script -Leaf)
    }
    $action = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$script`""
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
# Plugs the virtual display in or out through each usbmmidd interface
# Windows lists until one takes it (a removed instance can leave a stale
# entry first). Returns '' or why it failed.
function Set-Virtual([bool]$On) {
    $subs = @(Get-ChildItem $class -ErrorAction SilentlyContinue)
    if (-not $subs) { return 'no usbmmidd virtual display driver (RustDesk installs it)' }
    $errors = foreach ($sub in $subs) {
        $e = [ClosedLid.Native]::Plug(('\\?\' + ($sub.PSChildName -replace '^##\?#', '')), $On)
        if (-not $e) { return '' }
        "Windows error $e on $($sub.PSChildName)"
    }
    return ($errors -join '; ')
}
if ($Unplug) { $why = Set-Virtual $false; Write-Log "virtual display out (task removed)$(if ($why) { " FAILED: $why" })"; return }
Write-Log "watch started as $([Security.Principal.WindowsIdentity]::GetCurrent().Name), attached: $([ClosedLid.Native]::Attached() -join ', ')"
$want = ''; $seen = 0; $lastError = ''; $pluggedAt = [datetime]::MinValue; $waitLogged = $false
while ($true) {
    try {
        $attached = @([ClosedLid.Native]::Attached())
        $now = Get-Step $attached
        if ($now -ne $want) { $want = $now; $seen = 0 }
        $seen++
        # In after two looks in a row (a display mode switch passes by); out
        # only after a real display stayed 30 s (a projector that drops its
        # link on standby does not toss the windows back and forth).
        $looks = if ($want -eq 'out') { [math]::Ceiling(30 / $EveryS) } else { 2 }
        if ($want -eq 'in' -and ((Get-Date) - $pluggedAt).TotalSeconds -lt 60) {
            # Plugged in already and not attached yet (or the display was
            # disconnected in Windows' settings): never a second one.
            if (-not $waitLogged) { Write-Log "virtual display plugged in at $($pluggedAt.ToString('HH:mm:ss')), not attached yet: waiting" }
            $waitLogged = $true
        } elseif ($want -and $seen -ge $looks) {
            $why = Set-Virtual ($want -eq 'in')
            if ($why -ne $lastError -or -not $why) { Write-Log "virtual display $want$(if ($why) { " FAILED: $why" }), attached before: $($attached -join ', ')" }
            $lastError = $why
            if ($want -eq 'in' -and -not $why) { $pluggedAt = Get-Date; $waitLogged = $false }
            $want = ''; $seen = 0
        }
    } catch {
        # One failed pass (a locked log, a Windows call) never ends the watch.
        try { Write-Log "pass failed: $($_.Exception.Message)" } catch { }
    }
    Start-Sleep -Seconds $EveryS
}
