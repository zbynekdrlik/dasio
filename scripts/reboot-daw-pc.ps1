# The only way dasio reboots or shuts down a DAW PC (dasio#28, owner 6.12.2026): every Live is quit
# through its own close first (quit-live.ps1), and the PC goes down only when none is left running.
# A forced restart over a running Live makes it open with "Live unexpectedly quit ... recover your work?".
#
#   reboot-daw-pc.ps1 -Mode Restart     # mbc, alex-nb
#   reboot-daw-pc.ps1 -Mode Shutdown    # FOH: a shutdown, then Wake-on-LAN from another PC (wol.ps1)
#
# Exit 2 / 1 from quit-live.ps1 (a save dialog, or a Live that did not exit) stops here: nothing goes down.
param(
    [Parameter(Mandatory)][ValidateSet('Restart', 'Shutdown')][string]$Mode,
    [int]$TimeoutSec = 60
)
$ErrorActionPreference = 'Stop'

& (Join-Path $PSScriptRoot 'quit-live.ps1') -TimeoutSec $TimeoutSec
$q = $LASTEXITCODE
if ($q -ne 0) { "reboot-daw-pc: NOT going down: quit-live.ps1 ended with $q (see above)"; exit $q }

$left = @(Get-Process | Where-Object { $_.ProcessName -like 'Ableton Live*' -or $_.ProcessName -like 'AbletonLive*' })
if ($left.Count -gt 0) {
    "reboot-daw-pc: NOT going down: Live still runs without a window: $(($left | ForEach-Object { "$($_.ProcessName) ($($_.Id))" }) -join ', ')"
    exit 1
}

$flag = if ($Mode -eq 'Restart') { '/r' } else { '/s' }
"reboot-daw-pc: no Live left, $Mode in 10 s"
& shutdown.exe $flag /t 10 /c "dasio: $Mode after Live was quit (reboot-daw-pc.ps1)"
if ($LASTEXITCODE -ne 0) { throw "shutdown.exe $flag failed ($LASTEXITCODE)" }
