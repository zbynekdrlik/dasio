# The virtual display for real (dasio#399): virtual-display.ps1 installs its
# driver here, then the watch's own calls switch it on and off. Windows must
# show it at the rate that was set, once, and nothing of it while it is off.
# Installs a driver and a certificate on the PC it runs on: for CI's runner.
$ErrorActionPreference = 'Stop'
# The mode it takes when none is asked for: the LED wall had 59.8 pictures a
# second at 240 Hz and 57.5 at 165 (songs-snv, 1.1.2027).
$hz = 240
& (Join-Path $PSScriptRoot 'virtual-display.ps1')
. (Join-Path $PSScriptRoot 'closed-lid.ps1') -FunctionsOnly
Add-Native
$name = 'Virtual Display Driver'
function Get-Ours { return @(@([ClosedLid.Native]::Attached()) | Where-Object { $_.Name -eq $name }) }
# Looks every half second until as many are shown as wanted, 30 s at most.
function Wait-Ours([int]$Count) {
    $until = (Get-Date).AddSeconds(30)
    while (@(Get-Ours).Count -ne $Count -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 500 }
    return @(Get-Ours)
}
$failed = 0
function Test-That([string]$What, [bool]$Good, [string]$Saw) {
    if ($Good) { "ok   $What" } else { "FAIL $What`: $Saw"; $script:failed++ }
}
$all = { Format-Displays @(ConvertTo-Display @([ClosedLid.Native]::Attached())) }
Test-That 'installed switched off' (@(Wait-Ours 0).Count -eq 0) (& $all)
# The watch takes the display out before every plug-in, mostly one that is out.
$why = Set-Plugged $false
Test-That 'off twice is no failure' ($why -eq '') "why '$why'"
foreach ($round in 1, 2) {
    $why = Set-Plugged $true
    $shown = @(Wait-Ours 1)
    Test-That "round $round`: on, one display at $hz Hz" ($why -eq '' -and $shown.Count -eq 1 -and [math]::Abs($shown[0].Hz - $hz) -lt 0.5) "why '$why', $(& $all)"
    "     $(& $all)"
    $why = Set-Plugged $false
    Test-That "round $round`: off, gone" ($why -eq '' -and @(Wait-Ours 0).Count -eq 0) "why '$why', $(& $all)"
}
# A second install over the first one keeps one device and its state.
& (Join-Path $PSScriptRoot 'virtual-display.ps1') -Width 2560 -Height 1440 -Hz 165
Test-That 'installed again: still off' (@(Wait-Ours 0).Count -eq 0) (& $all)
$why = Set-Plugged $true
$shown = @(Wait-Ours 1)
Test-That 'installed again: one display at the new rate' ($why -eq '' -and $shown.Count -eq 1 -and [math]::Abs($shown[0].Hz - 165) -lt 0.5) "why '$why', $(& $all)"
$why = Set-Plugged $true
Test-That 'on twice is no failure' ($why -eq '' -and @(Wait-Ours 1).Count -eq 1) "why '$why', $(& $all)"
# Installed over one that is on: off, and the next switching on has the new mode.
& (Join-Path $PSScriptRoot 'virtual-display.ps1') -Width 2560 -Height 1440 -Hz $hz
Test-That 'installed while on: off' (@(Wait-Ours 0).Count -eq 0) (& $all)
$why = Set-Plugged $true
$shown = @(Wait-Ours 1)
Test-That 'then on at the new rate' ($why -eq '' -and $shown.Count -eq 1 -and [math]::Abs($shown[0].Hz - $hz) -lt 0.5) "why '$why', $(& $all)"
# The way back when the lid opens, by the watch itself: ours is on beside the
# runner's own screen, as when the panel comes back, and goes out after that
# one stayed 30 s. Not earlier: a projector drops its link for a moment.
$began = Get-Date
$watch = Start-Process powershell.exe -ArgumentList '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$(Join-Path $PSScriptRoot 'closed-lid.ps1')`"" -WindowStyle Hidden -PassThru
try {
    while (@(Get-Ours).Count -and ((Get-Date) - $began).TotalSeconds -lt 120) { Start-Sleep -Milliseconds 500 }
    $took = ((Get-Date) - $began).TotalSeconds
    Start-Sleep -Seconds 5
    $left = @(@([ClosedLid.Native]::Attached()) | Where-Object { $_.Name -ne $name }).Count
    Test-That 'the watch takes it out beside a real screen, after 30 s' ($took -ge 28 -and $took -lt 120 -and @(Get-Ours).Count -eq 0 -and $left -ge 1) "after $([int]$took) s: $(& $all)"
    "     after $([int]$took) s: $(& $all)"
} finally {
    Get-Content $log -Tail 5 -ErrorAction SilentlyContinue
    Stop-Process -Id $watch.Id -Force -ErrorAction SilentlyContinue
}
[void](Set-Plugged $false)
if ($failed) { throw "$failed checks failed" }
'the virtual display works as set'
