# End the hall's mixer (mm-mixer.exe, master-mixer) properly before a reboot (dasio#410). Nothing is ever killed:
#   exit 0  the mixer has ended (or none was running)
#   exit 1  it did not take the order, or it still runs after -TimeoutSec: no reboot over a running mixer
#
# On this order it closes its outputs, releases the card and writes its settings; it needs no key on the computer
# itself and is gone within 15 s. Its task starts it again within a minute, so run this right before the restart.
# Waited for are the processes that ran when it was told to end, not one that its task starts after them.
param(
    [string]$Name = 'mm-mixer',
    [string]$Url = 'http://127.0.0.1:8500/api/stop',
    [int]$TimeoutSec = 15
)
$ErrorActionPreference = 'Stop'

function Log([string]$m) { "$((Get-Date).ToUniversalTime().ToString('HH:mm:ss.fff'))Z quit-mixer: $m" }

$all = @(Get-Process -Name $Name -ErrorAction SilentlyContinue)
if ($all.Count -eq 0) { Log "no ${Name}.exe runs: nothing to end"; exit 0 }

Log "ending ${Name}.exe ($($all.Id -join ', '))"
try { Invoke-WebRequest -Uri $Url -Method Post -UseBasicParsing -TimeoutSec 5 | Out-Null }
catch { Log "FAILED: it did not take the order to end: $($_.Exception.Message); nothing killed"; exit 1 }

$deadline = (Get-Date).AddSeconds($TimeoutSec)
while (($left = @($all | Where-Object { -not $_.HasExited })).Count -gt 0) {
    if ((Get-Date) -gt $deadline) { Log "FAILED: still running after $TimeoutSec s: $($left.Id -join ', '); nothing killed"; exit 1 }
    Start-Sleep -Milliseconds 100
}
Log "${Name}.exe has ended"
exit 0
