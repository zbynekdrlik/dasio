# Keeps one display on a PC that runs with its lid closed or with no monitor
# (dasio#296). With no display Windows draws nothing: Resolume Arena stops at
# its start-up window, other apps' windows stay blank. While no display is
# attached, or only a panel that Windows forces (dasio#360), a virtual one is
# plugged in; once a real one is there (the lid opened, a projector) it is
# taken out, so the real displays keep their order. The virtual one is a
# device that virtual-display.ps1 installs, at a rate that suits what draws on
# it (dasio#399); plugged in and out means this device switched on and off.
#   closed-lid.ps1 -Install   the logon task of the user who runs it, started now
#   closed-lid.ps1 -Remove    the task away, the virtual display out (it stays
#                             on, and says so, where no other display is)
#   closed-lid.ps1            the watch itself (the task's action)
# Log: C:\Program Files\dasio\closed-lid\closed-lid.log.
# -FunctionsOnly: only the functions, for test-closed-lid.ps1.
param([switch]$Install, [switch]$Remove, [switch]$Unplug, [switch]$FunctionsOnly, [ValidateRange(1, 60)][int]$EveryS = 2)
$ErrorActionPreference = 'Stop'
$task = 'dasio closed-lid display'
# The task runs elevated, so everything it runs, writes or compiles lives
# where only administrators write: the script, its log and Add-Type's TEMP.
# Program Files is read from HKLM, never $env:ProgramFiles: the task runs in
# its user's environment, which HKCU\Environment (writable unelevated) can
# override. What that environment still reaches (COR_PROFILER, PSModulePath)
# gives no rights the user lacks: the task's user is an administrator who
# elevates without a prompt on these PCs (ConsentPromptBehaviorAdmin 0).
$programFiles = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion' -Name ProgramFilesDir).ProgramFilesDir
$dir = Join-Path $programFiles 'dasio\closed-lid'
$log = Join-Path $dir 'closed-lid.log'

# The display this watch switches.
function Test-Ours([string]$Name) { return $Name -like '*Virtual Display Driver*' }
# What counts as no display: the stand-in Windows shows with none (WinDisc) and
# RustDesk's own virtual one, which RustDesk plugs in when somebody connects
# while nothing is shown. It runs at 60 Hz and only RustDesk takes it out.
function Test-StandIn([string]$Name) { return $Name -eq 'WinDisc' -or $Name -like '*USB Mobile Monitor Virtual Display*' }

# Whether Windows only forces a display, from the status of its active targets
# (QueryDisplayConfig): every one has a DISPLAYCONFIG_TARGET_FORCED_AVAILABILITY
# flag (boot 4, path 8, system 16). $null when Windows did not say.
function Test-Forced([uint32[]]$Targets) {
    if ($Targets.Count -eq 0) { return $null }
    return @($Targets | Where-Object { -not ($_ -band 28) }).Count -eq 0
}
# Attached()'s entries as the watch reads them: Name, Forced and the rate.
function ConvertTo-Display([object[]]$Attached) {
    return @($Attached | Where-Object { $_ } | ForEach-Object { [pscustomobject]@{ Name = $_.Name; Forced = Test-Forced $_.Targets; Hz = $_.Hz } })
}
# Whether a look can decide nothing: Windows did not say whether a display is
# forced (never asked for the virtual one and the stand-in, whose names say
# enough). Taking it for a real one would take the virtual display out.
function Test-Unknown([object[]]$Displays) {
    return [bool]@($Displays | Where-Object { $_ -and $null -eq $_.Forced -and -not (Test-Ours $_.Name) -and -not (Test-StandIn $_.Name) }).Count
}
# The names of the displays Windows really shows on. With the lid closed AMD's
# newer driver keeps the panel attached although no monitor answers: Windows
# forces it, there is no vertical blank, and Ableton's window stays black on
# it (mbc, dasio#360). The virtual display counts by its name, whatever its mark.
function Select-Shown([object[]]$Displays) {
    return @($Displays | Where-Object { $_ -and (-not $_.Forced -or (Test-Ours $_.Name)) } | ForEach-Object { $_.Name })
}
# The displays as the log names them, with their rate where Windows said it.
function Format-Displays([object[]]$Displays) {
    return @($Displays | Where-Object { $_ } | ForEach-Object {
        $rate = if ($_.Hz) { ' at {0} Hz' -f ([math]::Round($_.Hz, 1)).ToString([Globalization.CultureInfo]::InvariantCulture) } else { '' }
        "$($_.Name)$rate$(if ($_.Forced) { ' (forced by Windows, no monitor)' } elseif (Test-Unknown $_) { ' (Windows did not say whether it is forced)' })"
    }) -join ', '
}

# The real displays among the attached ones (their adapters' names).
function Get-Real([string[]]$Attached) {
    return @($Attached | Where-Object { $_ -and -not (Test-Ours $_) -and -not (Test-StandIn $_) })
}
# How virtual-display.ps1 leaves the display it installed: 'off' beside a real
# one, 'on' without one, '' where its device has a problem (its driver did not
# start) or Windows shows neither (this session sees no display). One of which Windows did not say whether it
# only forces it is no real one here: the watch takes ours out once it does.
function Get-Leave([object[]]$Displays, [string]$Problem) {
    if ($Problem -ne 'CM_PROB_NONE') { return '' }
    if (-not (Test-Unknown $Displays) -and @(Get-Real @(Select-Shown $Displays)).Count) { return 'off' }
    if (@($Displays | Where-Object { $_ -and (Test-Ours $_.Name) }).Count) { return 'on' }
    return ''
}
# What the attached displays ask for: 'in' with no real one and not ours,
# 'out' with ours beside a real one, '' otherwise.
function Get-Step([string[]]$Attached) {
    $real = @(Get-Real $Attached)
    $virtual = @($Attached | Where-Object { $_ -and (Test-Ours $_) })
    if ($real.Count -eq 0 -and $virtual.Count -eq 0) { return 'in' }
    if ($real.Count -gt 0 -and $virtual.Count -gt 0) { return 'out' }
    return ''
}
# Whether Windows shows anything (a real display or ours): after a
# plug-in the watch waits for this before it ever plugs in again.
function Test-Shown([string[]]$Attached) {
    return [bool]@($Attached | Where-Object { $_ -and -not (Test-StandIn $_) }).Count
}

# Switches the virtual display's device on or off. $Switch asks Windows for it
# and returns '' or what it answered, $Problem reads the device's problem after
# that. Only that counts: with the lid closed Windows takes the order to switch
# off its only display and keeps it for its next start (songs-snv, 1.1.2027).
# Returns '' or why the device is not as it was asked for.
function Set-Virtual([bool]$On, [string]$Device, [scriptblock]$Switch, [scriptblock]$Problem) {
    if (-not $Device) { return 'no virtual display on this PC (virtual-display.ps1 installs it)' }
    $said = & $Switch $Device $On
    $is = try { [string](& $Problem $Device) } catch { "unreadable: $($_.Exception.Message)" }
    if ($is -eq $(if ($On) { 'CM_PROB_NONE' } else { 'CM_PROB_DISABLED' })) { return '' }
    return "$Device is not $(if ($On) { 'on' } else { 'off' }) ($is): $(if ($said) { $said } else { 'Windows gave no reason, it may keep the order for its next start' })"
}
# The device virtual-display.ps1 made, by its hardware id; '' without one or
# while it has no driver.
function Get-VirtualDevice {
    $found = @(Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Enum\ROOT\DISPLAY' -ErrorAction SilentlyContinue | Where-Object { @($_.GetValue('HardwareID')) -contains 'Root\MttVDD' -and $_.GetValue('Driver') })
    if ($found.Count) { return "ROOT\DISPLAY\$($found[0].PSChildName)" }
    return ''
}
function Set-Plugged([bool]$On) {
    return Set-Virtual $On (Get-VirtualDevice) {
        param($device, $on)
        # Never pnputil: a device that was off when Windows started is "not
        # connected" to it (1167), and it switches nothing.
        try {
            if ($on) { Enable-PnpDevice -InstanceId $device -Confirm:$false -ErrorAction Stop | Out-Null }
            else { Disable-PnpDevice -InstanceId $device -Confirm:$false -ErrorAction Stop | Out-Null }
            ''
        } catch { $_.Exception.Message.Trim() }
    } {
        param($device)
        (Get-PnpDevice -InstanceId $device).Problem
    }
}
# One pass of the watch. $State holds want, seen (looks in a row),
# pluggedAt (a plug-in nothing has shown yet), tries (plug-ins since a display
# was last shown), failedAt and fails (plug-ins Windows refused) and
# waitLogged. Returns 'in' or 'out' (plug the virtual display in or out now),
# 'stuck' (log once that a plug-in shows nothing) or ''. In after two looks in
# a row (a display mode switch passes by); out only after a real display
# stayed 30 s (a projector that drops its link on standby does not toss the
# windows back and forth). After a plug-in no second one until Windows shows
# a display again, e.g. the virtual one turned back on in its settings; a
# plug-in that showed nothing in 10 min is tried again, 3 times at most (the
# cap: pluggedAt is only cleared below 3 tries). A plug-in Windows refused is
# tried again after 1 min, then every 10 min.
function Step-Watch([hashtable]$State, [string[]]$Attached, [datetime]$Now, [int]$EveryS) {
    if (Test-Shown $Attached) { $State.pluggedAt = $null; $State.tries = 0; $State.failedAt = $null; $State.fails = 0 }
    if ($State.pluggedAt -and $State.tries -lt 3 -and ($Now - $State.pluggedAt).TotalSeconds -ge 600) { $State.pluggedAt = $null }
    $step = Get-Step $Attached
    if ($step -ne $State.want) { $State.want = $step; $State.seen = 0 }
    $State.seen++
    if ($step -eq 'in' -and $State.pluggedAt) {
        if (-not $State.waitLogged -and ($Now - $State.pluggedAt).TotalSeconds -ge 60) {
            $State.waitLogged = $true
            return 'stuck'
        }
        return ''
    }
    if ($step -eq 'in' -and $State.failedAt -and ($Now - $State.failedAt).TotalSeconds -lt $(if ($State.fails -le 1) { 60 } else { 600 })) { return '' }
    $looks = if ($step -eq 'out') { [math]::Ceiling(30 / $EveryS) } else { 2 }
    if ($step -and $State.seen -ge $looks) {
        $State.want = ''; $State.seen = 0
        return $step
    }
    return ''
}
# Whether a process command line is a running watch: the script with no
# switch but -EveryS (not -Install, -Remove, -Unplug, nor the test script).
function Test-WatchLine([string]$CommandLine) {
    return $CommandLine -match '\\closed-lid[^\\]*\.ps1"?(\s+-EveryS\s+\d+)?\s*$'
}

# Records what a plug-in in did: a working one starts the wait for a display
# (and counts a try), a refused one the wait before the next.
function Complete-Plug([hashtable]$State, [string]$Act, [string]$Why, [datetime]$Now) {
    if ($Act -ne 'in') { return }
    if ($Why) { $State.failedAt = $Now; $State.fails++; return }
    $State.pluggedAt = $Now; $State.tries++; $State.waitLogged = $false; $State.failedAt = $null; $State.fails = 0
}
# Plugs for one action of the watch. An 'in' takes the display out first:
# one that is on and shows nothing (turned off in Windows' settings, a driver
# that hangs) comes back only as a new start of its device. Where Windows
# refuses that, switching on is tried all the same.
# $Set plugs in ($true) or out ($false) and returns '' or why it failed.
# Returns why the action failed ('' when it went through) and the log text of
# the take-out.
function Invoke-Act([string]$Act, [scriptblock]$Set) {
    $first = ''
    if ($Act -eq 'in') {
        $outWhy = & $Set $false
        $first = " (one out first: $(if ($outWhy) { "refused, $outWhy" } else { 'call ok' }))"
    }
    $why = & $Set ($Act -eq 'in')
    return @{ why = [string]$why; first = $first }
}
# The log's time format, written and read in the invariant culture (a
# custom format's ':' is the culture's time separator otherwise).
$logTime = "yyyy-MM-dd'T'HH:mm:ss'Z'"
# A time as the log writes it: UTC, whatever the PC's culture.
function Format-LogTime([datetime]$At) {
    return $At.ToUniversalTime().ToString($logTime, [Globalization.CultureInfo]::InvariantCulture)
}
# Whether the log lines hold a watch's start line for that pid written since
# $Since (UTC, as the log's times): -Install waits for it, so a watch that
# died in its start-up (an Add-Type compile refused) is never reported as
# installed. A line whose time does not parse is skipped.
function Test-Started([string[]]$Lines, [int]$WatchPid, [datetime]$Since) {
    if ($Since.Kind -ne 'Utc') { throw "Test-Started wants a UTC time, got $($Since.Kind)" }
    $from = $Since.AddSeconds(-1)
    $inv = [Globalization.CultureInfo]::InvariantCulture
    $styles = [Globalization.DateTimeStyles]'AssumeUniversal, AdjustToUniversal'
    foreach ($l in $Lines) {
        if ($l -notmatch '^(\S+) watch started \(pid (\d+)\)' -or [int]$Matches[2] -ne $WatchPid) { continue }
        $at = [datetime]::MinValue
        if ([datetime]::TryParseExact($Matches[1], $logTime, $inv, $styles, [ref]$at) -and $at -ge $from) { return $true }
    }
    return $false
}
# Windows' display calls, compiled into [ClosedLid.Native]. The caller sees to
# TEMP first: Add-Type compiles there. CI compiles and calls it too.
function Add-Native {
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
// One attached adapter: GDI name, card name, the status of each of its active
// targets (empty when Windows did not say; QueryError is why), and the rate of
// the first of them (0 when unknown).
public class Display { public string Device; public string Name; public uint[] Targets; public double Hz; }
public static int QueryError;
// DISPLAYCONFIG_PATH_INFO, 72 bytes.
[StructLayout(LayoutKind.Sequential)]
public struct PathInfo {
    public uint SourceLuidLow; public int SourceLuidHigh; public uint SourceId; public uint SourceMode; public uint SourceStatus;
    public uint TargetLuidLow; public int TargetLuidHigh; public uint TargetId; public uint TargetMode;
    public uint Technology; public uint Rotation; public uint Scaling; public uint RefreshNumerator; public uint RefreshDenominator;
    public uint ScanLines; public int Available; public uint TargetStatus; public uint Flags;
}
// DISPLAYCONFIG_SOURCE_DEVICE_NAME, 84 bytes.
[StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
public struct SourceName {
    public uint Type; public uint Size; public uint LuidLow; public int LuidHigh; public uint Id;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst=32)] public string Device;
}
[DllImport("user32.dll")]
static extern int GetDisplayConfigBufferSizes(uint flags, out uint paths, out uint modes);
[DllImport("user32.dll")]
static extern int QueryDisplayConfig(uint flags, ref uint paths, [Out] PathInfo[] path, ref uint modes, [Out] byte[] mode, IntPtr topology);
[DllImport("user32.dll")]
static extern int DisplayConfigGetDeviceInfo(ref SourceName name);
// The active targets, by the GDI name that shows on them.
static System.Collections.Generic.Dictionary<string, System.Collections.Generic.List<PathInfo>> ActiveTargets() {
    const uint ActivePaths = 2; const int TooSmall = 122;
    var found = new System.Collections.Generic.Dictionary<string, System.Collections.Generic.List<PathInfo>>();
    for (int look = 0; look < 3; look++) {
        uint paths, modes;
        QueryError = GetDisplayConfigBufferSizes(ActivePaths, out paths, out modes);
        if (QueryError != 0) return found;
        var path = new PathInfo[paths];
        QueryError = QueryDisplayConfig(ActivePaths, ref paths, path, ref modes, new byte[modes * 64], IntPtr.Zero);
        if (QueryError == TooSmall) continue; // the displays changed between the two calls
        if (QueryError != 0) return found;
        for (uint i = 0; i < paths; i++) {
            var n = new SourceName { Type = 1, LuidLow = path[i].SourceLuidLow, LuidHigh = path[i].SourceLuidHigh, Id = path[i].SourceId };
            n.Size = (uint)Marshal.SizeOf(n);
            int e = DisplayConfigGetDeviceInfo(ref n);
            if (e != 0) { QueryError = e; continue; }
            if (!found.ContainsKey(n.Device)) found[n.Device] = new System.Collections.Generic.List<PathInfo>();
            found[n.Device].Add(path[i]);
        }
        return found;
    }
    return found;
}
// The adapters attached to the desktop (state flag 1).
public static Display[] Attached() {
    var shown = new System.Collections.Generic.List<Display>();
    var targets = ActiveTargets();
    for (uint i = 0; ; i++) {
        var d = new DisplayDevice();
        d.cb = Marshal.SizeOf(d);
        if (!EnumDisplayDevices(null, i, ref d, 0)) break;
        if ((d.StateFlags & 1) == 0) continue;
        System.Collections.Generic.List<PathInfo> t;
        if (!targets.TryGetValue(d.DeviceName, out t)) t = new System.Collections.Generic.List<PathInfo>();
        double hz = t.Count > 0 && t[0].RefreshDenominator > 0 ? (double)t[0].RefreshNumerator / t[0].RefreshDenominator : 0;
        shown.Add(new Display { Device = d.DeviceName, Name = d.DeviceString, Targets = t.ConvertAll(p => p.TargetStatus).ToArray(), Hz = hz });
    }
    return shown.ToArray();
}
'@
}
if ($FunctionsOnly) { return }

# Ends every running watch. Stop-ScheduledTask ends only the task's conhost:
# the watch under it (powershell running the script with no switch) runs on
# with its old code.
function Get-Watch {
    Get-CimInstance -ClassName Win32_Process -Filter "Name = 'powershell.exe'" |
        Where-Object { $_.ProcessId -ne $PID -and (Test-WatchLine $_.CommandLine) }
}
function Stop-Watch {
    # The task's instance is stopped only once no watch is left: a watch
    # that cannot be ended (or a failed query) keeps its running instance,
    # so IgnoreNew still blocks a second one when the task goes back on.
    # The callers disabled the task first, so after the instance is stopped
    # only a watch it was just starting can appear: one more pass ends it.
    Stop-Each
    Stop-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue
    Stop-Each
}
function Stop-Each {
    foreach ($w in @(Get-Watch)) {
        try {
            Stop-Process -Id $w.ProcessId -Force -ErrorAction Stop
            # A timeout is no terminating error here: the process is read again.
            Wait-Process -Id $w.ProcessId -Timeout 10 -ErrorAction SilentlyContinue
            if (Get-Process -Id $w.ProcessId -ErrorAction SilentlyContinue) { Write-Warning "watch pid $($w.ProcessId) did not end within 10 s" }
            else { "stopped the running watch (pid $($w.ProcessId))" }
        } catch {
            # Ended since the query: nothing to do. Anything else (access
            # denied) the check below turns into a refusal.
            if ($_.FullyQualifiedErrorId -notlike 'NoProcessFoundForGivenId*') { Write-Warning "watch pid $($w.ProcessId): $($_.Exception.Message)" }
        }
    }
    $left = @(Get-Watch)
    if ($left) { throw "a watch still runs (pid $(@($left.ProcessId) -join ', ')): end it as its user or an administrator, then run this again" }
}

if ($Remove) {
    # Disabled first, so the 5-minute trigger cannot start the watch again.
    $registered = Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue
    if ($registered) { Disable-ScheduledTask -TaskName $task | Out-Null }
    Stop-Watch
    # The virtual display goes only when a real one is there: with the lid
    # closed it stays, or the apps would draw nothing again.
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Unplug
    if ($LASTEXITCODE) { Write-Warning "the virtual display was not taken out (exit $LASTEXITCODE); see $log" }
    if ($registered) { Unregister-ScheduledTask -TaskName $task -Confirm:$false }
    "removed: $task (the script stays in $(Split-Path $PSCommandPath))"
    $device = Get-VirtualDevice
    if ($device -and (Get-PnpDevice -InstanceId $device).Problem -ne 'CM_PROB_DISABLED') {
        Write-Warning "the virtual display is still on: there is no other, or Windows did not switch it off ($log). With a screen on: Disable-PnpDevice -InstanceId '$device'"
    }
    return
}
if ($Install) {
    if (-not (Get-VirtualDevice)) { throw 'no virtual display on this PC: run virtual-display.ps1 first; nothing changed' }
    $me = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    # The console's user: an install through another admin's UAC prompt
    # would watch a desktop nobody uses.
    $console = (Get-CimInstance Win32_ComputerSystem).UserName
    if ($console -and $console -ne $me) { throw "run it as the logged-in user $console, not $me; nothing changed" }
    if (-not $console) { "no user at the console (an RDP session?): installing for $me" }
    # The task runs it elevated, so it runs a copy no user can change: under
    # Program Files, where only administrators write (no rights to set, no
    # folder a user could have made first). One fixed name, whatever the
    # file run for -Install is called; dasio's installs leave the folder be.
    New-Item -ItemType Directory -Force $dir | Out-Null
    $target = Join-Path $dir 'closed-lid.ps1'
    # Off first, as for -Remove: the 5-minute trigger must not start the old
    # action between the stop and the new registration (-Force enables it).
    $old = Get-ScheduledTask -TaskName $task -ErrorAction SilentlyContinue
    $oldRuns = if ($old) { "$($old.Actions[0].Execute) $($old.Actions[0].Arguments)" } else { '' }
    if ($old) { Disable-ScheduledTask -TaskName $task | Out-Null }
    $stage = 'end the running watch'
    try {
        # A watch already running would keep its old code (IgnoreNew).
        Stop-Watch
        # The copy goes in beside the target and then takes its place: the
        # task's action runs this fixed path, so it never meets a half-written
        # file. Not Move-Item -Force: on PowerShell 5.1 it deletes the target
        # first when the rename fails, and the task would run no script at
        # all. File.Replace with a backup keeps both under their names then.
        $stage = 'copy the script'
        if ($PSCommandPath -ne $target) {
            Copy-Item -LiteralPath $PSCommandPath "$target.new" -Force
            if (Test-Path -LiteralPath $target) {
                [IO.File]::Replace("$target.new", $target, "$target.old")
                Remove-Item -LiteralPath "$target.old" -Force -ErrorAction SilentlyContinue
            } else { Move-Item -LiteralPath "$target.new" $target }
        }
        $stage = 'register the task'
        $action = New-ScheduledTaskAction -Execute 'conhost.exe' -Argument "--headless powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$target`""
        $logon = New-ScheduledTaskTrigger -AtLogOn -User $me
        # Every 5 minutes too: a watch that ended starts again (a running one stays).
        $again = New-ScheduledTaskTrigger -Once -At (Get-Date).Date -RepetitionInterval (New-TimeSpan -Minutes 5)
        $who = New-ScheduledTaskPrincipal -UserId $me -LogonType Interactive -RunLevel Highest
        $set = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -StartWhenAvailable -Priority 5
        Register-ScheduledTask -TaskName $task -Action $action -Trigger $logon, $again -Principal $who -Settings $set -Force | Out-Null
    } catch {
        # Whatever failed, the old task goes back on and runs (a watch that
        # survived keeps its instance, so it starts no second one): a PC
        # whose lid closes is never left without a watch.
        $why = $_.Exception.Message
        if ($old) { Enable-ScheduledTask -TaskName $task | Out-Null; Start-ScheduledTask -TaskName $task }
        # What the task will run, read from the disk.
        $holds = try {
            if (-not (Test-Path -LiteralPath $target)) { 'no script' }
            elseif ((Get-FileHash -LiteralPath $target).Hash -eq (Get-FileHash -LiteralPath $PSCommandPath).Hash) { 'the new script' }
            else { 'the script as it was' }
        } catch { "a script it could not read ($($_.Exception.Message))" }
        throw "could not $stage`: $why ($(if ($old) { "the old task is on again and runs: $oldRuns" } else { 'no task was there; none is registered' }); $target holds $holds)"
    }
    $since = [datetime]::UtcNow
    Start-ScheduledTask -TaskName $task
    # Exactly one watch, running the installed copy, through its start-up: its
    # start line with its pid is in the log (or in the rotated one, if that
    # line filled it), and it still runs after that.
    $until = (Get-Date).AddSeconds(30); $started = $null
    do {
        Start-Sleep -Seconds 1
        $running = @(Get-Watch)
        $lines = @(Get-Content "$log.1" -Tail 50 -ErrorAction SilentlyContinue) + @(Get-Content $log -Tail 50 -ErrorAction SilentlyContinue)
        if ($running.Count -eq 1 -and (Test-Started $lines $running[0].ProcessId $since)) { $started = $running[0] }
    } while (-not $started -and (Get-Date) -lt $until)
    $running = @(Get-Watch)
    if (-not $started -or $running.Count -ne 1 -or $running[0].ProcessId -ne $started.ProcessId -or $running[0].CommandLine -notlike "*$target*") {
        throw "installed, but no single watch running $target got through its start in 30 s: $($running.Count) running$(@($running | ForEach-Object { "; pid $($_.ProcessId): $($_.CommandLine)" }) -join ''); see $log"
    }
    "installed: $task for $me (watch pid $($started.ProcessId))"
    return
}

New-Item -ItemType Directory -Force $dir | Out-Null
# Add-Type compiles into TEMP and loads the DLL from there: never the user's.
$tmp = Join-Path $dir 'tmp'
New-Item -ItemType Directory -Force $tmp | Out-Null
$env:TEMP = $tmp; $env:TMP = $tmp
function Write-Log([string]$m) {
    # A rotation refused (a reader holds the file) waits for the next line.
    if ((Test-Path $log) -and (Get-Item $log).Length -gt 1MB) { try { Move-Item $log "$log.1" -Force } catch { } }
    "$(Format-LogTime ([datetime]::UtcNow)) $m" | Add-Content $log
}
Add-Native
function Get-Displays { return @(ConvertTo-Display @([ClosedLid.Native]::Attached())) }
if ($Unplug) {
    $attached = @(Get-Displays)
    if ((Test-Unknown $attached) -or (Get-Step @(Select-Shown $attached)) -ne 'out') { Write-Log "task removed, nothing taken out (the virtual display goes only beside a real one), attached: $(Format-Displays $attached)"; return }
    $why = Set-Plugged $false
    Write-Log "task removed, virtual display out$(if ($why) { " FAILED: $why" })"
    if ($why) { exit 1 }
    return
}
Write-Log "watch started (pid $PID) as $([Security.Principal.WindowsIdentity]::GetCurrent().Name), attached: $(Format-Displays @(Get-Displays))"
$state = @{ want = ''; seen = 0; pluggedAt = $null; tries = 0; failedAt = $null; fails = 0; waitLogged = $false }; $lastError = ''; $wasUnknown = $false
while ($true) {
    try {
        $attached = @(Get-Displays)
        # Such a look decides nothing and leaves the state as it is.
        $unknown = Test-Unknown $attached
        if ($unknown -ne $wasUnknown) {
            Write-Log $(if ($unknown) { "nothing decided until Windows answers (Windows error $([ClosedLid.Native]::QueryError)), attached: $(Format-Displays $attached)" } else { "Windows answers again, attached: $(Format-Displays $attached)" })
            $wasUnknown = $unknown
        }
        $waited = $state.pluggedAt
        $shown = @(Select-Shown $attached)
        $act = if ($unknown) { '' } else { Step-Watch $state $shown (Get-Date) $EveryS }
        if ($waited -and -not $state.pluggedAt -and (Test-Shown $shown)) { Write-Log "shown now: $(Format-Displays $attached)" }
        if ($act -eq 'stuck') {
            Write-Log "virtual display plugged in at $(Format-LogTime $state.pluggedAt) (try $($state.tries) of 3) but Windows shows no display: $(if ($state.tries -lt 3) { 'next try in 10 min' } else { 'no more tries until a display is shown' }) (check Windows' display settings)"
        } elseif ($act) {
            $done = Invoke-Act $act { param($on) Set-Plugged $on }
            $why = $done.why
            # The state first: a failed log line must not lead to a second plug-in.
            Complete-Plug $state $act $why (Get-Date)
            $logIt = $why -ne $lastError -or -not $why
            $lastError = $why
            if ($logIt) { Write-Log "virtual display $act$($done.first)$(if ($why) { " FAILED: $why" }), attached before: $(Format-Displays $attached)" }
        }
    } catch {
        # One failed pass (a locked log, a Windows call) never ends the watch.
        try { Write-Log "pass failed: $($_.Exception.Message)" } catch { }
    }
    Start-Sleep -Seconds $EveryS
}
