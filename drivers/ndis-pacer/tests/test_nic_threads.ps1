# Tests of scripts/nic-threads.ps1: the priority of the card's own threads
# at an install (dasio#24). Windows PowerShell 5.1, as on the PCs (CI:
# pacer-core, Windows).
$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "..\scripts\nic-threads.ps1")

$script:failed = 0
function Check([bool]$Cond, [string]$What) {
    if (-not $Cond) { $script:failed++; Write-Output "FAIL: $What" }
}
function Refused([int]$Asked, $Kept, [string]$What) {
    try {
        $got = Get-NicThreadPriority $Asked $Kept $false "Ethernet's driver x"
        $script:failed++; Write-Output "FAIL (got $got): $What"
    } catch {
        Check ($_.Exception.Message -like "Ethernet's driver x is no NetAdapterCx driver*nothing changed") "$What`: $($_.Exception.Message)"
    }
}

# A NetAdapterCx card: 16 when nobody chose, else what was chosen.
Check ((Get-NicThreadPriority -1 $null $true "x") -eq 16) "a new NetAdapterCx card gets 16"
Check ((Get-NicThreadPriority -1 0 $true "x") -eq -1) "an earlier 0 stays, nothing is written"
Check ((Get-NicThreadPriority -1 18 $true "x") -eq -1) "an earlier 18 stays, nothing is written"
Check ((Get-NicThreadPriority 0 18 $true "x") -eq 0) "0 asked for is written"
Check ((Get-NicThreadPriority 20 $null $true "x") -eq 20) "20 asked for is written"
# Any other card: never one, not even an earlier install's.
Check ((Get-NicThreadPriority -1 $null $false "x") -eq -1) "another card is left alone"
Check ((Get-NicThreadPriority 0 16 $false "x") -eq 0) "0 turns an earlier value off on another card"
Refused 16 $null "16 asked for on another card"
Refused -1 16 "an earlier 16 on another card"

# The driver's file tells: each on a Windows of its own.
Check (-not (Test-NetAdapterCx "")) "a card without a driver service"
Check (-not (Test-NetAdapterCx "Tcpip")) "tcpip.sys names no NetAdapterCx"
Check (Test-NetAdapterCx "NetAdapterCx") "NetAdapterCx.sys names itself"

if ($script:failed) { throw "$script:failed checks failed" }
Write-Output "nic-threads: all checks passed"
