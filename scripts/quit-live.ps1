# Quit Ableton Live gracefully before a reboot or a driver install (dasio#28, owner 6.12.2026: a reboot
# that killed a running Live made it open with "Live unexpectedly quit ... recover your work?").
#
# Every visible window whose title matches -Title gets WM_CLOSE (CloseMainWindow), the same as the X
# button. Nothing is ever killed:
#   exit 0  every matching Live has exited (or none was running)
#   exit 2  a Live opened a new window after the close (its "Save changes?" dialog): it is still running,
#           the dialog waits on screen. Decide Save / Don't Save by the Ableton save rule, then run again.
#   exit 1  a Live did not exit within -TimeoutSec and showed no new window
#
#   quit-live.ps1                       # every "Ableton Live" window, 60 s each
#   quit-live.ps1 -Title 'master - Ableton Live' -TimeoutSec 30
param(
    [string]$Title = 'Ableton Live',
    # Only these process images: a browser tab titled "... Ableton Live ..." is never closed.
    [string[]]$Image = @('Ableton Live*', 'AbletonLive*'),
    [int]$TimeoutSec = 60
)
$ErrorActionPreference = 'Stop'

if (-not ('Dasio.QuitLiveWin' -as [type])) {
    Add-Type -Namespace Dasio -Name QuitLiveWin -MemberDefinition @'
public delegate bool EnumProc(System.IntPtr h, System.IntPtr l);
[DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc f, System.IntPtr l);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(System.IntPtr h, out uint pid);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr h);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(System.IntPtr h, System.Text.StringBuilder s, int n);
public static System.Collections.Generic.List<string> Visible(uint pid) {
    var r = new System.Collections.Generic.List<string>();
    EnumWindows(delegate (System.IntPtr h, System.IntPtr l) {
        uint p; GetWindowThreadProcessId(h, out p);
        if (p == pid && IsWindowVisible(h)) {
            var s = new System.Text.StringBuilder(256); GetWindowText(h, s, 256);
            r.Add(h.ToInt64().ToString() + "|" + s.ToString());
        }
        return true;
    }, System.IntPtr.Zero);
    return r;
}
'@
}

function Log([string]$m) { "$((Get-Date).ToUniversalTime().ToString('HH:mm:ss.fff'))Z quit-live: $m" }

$lives = @(Get-Process | Where-Object {
        $n = $_.ProcessName
        $_.MainWindowHandle -ne 0 -and $_.MainWindowTitle -like "*$Title*" -and @($Image | Where-Object { $n -like $_ }).Count -gt 0
    })
if ($lives.Count -eq 0) { Log "no window titled like '*$Title*' of $($Image -join ' / '): nothing to quit"; exit 0 }

$code = 0
foreach ($p in $lives) {
    $name = "$($p.ProcessName) ($($p.Id)) '$($p.MainWindowTitle)'"
    $before = @([Dasio.QuitLiveWin]::Visible([uint32]$p.Id) | ForEach-Object { ($_ -split '\|', 2)[0] })
    Log "closing $name"
    if (-not $p.CloseMainWindow()) { Log "FAILED: $name took no close message"; $code = 1; continue }
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    $done = $false
    while ((Get-Date) -lt $deadline) {
        if ($p.WaitForExit(250)) { Log "$name exited"; $done = $true; break }
        $new = @([Dasio.QuitLiveWin]::Visible([uint32]$p.Id) | Where-Object { $before -notcontains ($_ -split '\|', 2)[0] })
        if ($new.Count -gt 0) {
            $titles = ($new | ForEach-Object { "'" + ($_ -split '\|', 2)[1] + "'" }) -join ', '
            Log "STOPPED: $name opened $titles after the close (a save dialog): it still runs, nothing killed; answer it by the save rule, then run again"
            $done = $true
            if ($code -eq 0) { $code = 2 }
            break
        }
    }
    if (-not $done) { Log "FAILED: $name still runs after $TimeoutSec s and opened no window; nothing killed"; $code = 1 }
}
exit $code
