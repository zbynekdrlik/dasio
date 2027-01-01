# The virtual display for real (dasio#399): virtual-display.ps1 installs its
# driver here, then the watch's own calls switch it on and off. Windows must
# show it at the rate that was set, once, and nothing of it while it is off.
# Installs a driver and a certificate on the PC it runs on: for CI's runner.
$ErrorActionPreference = 'Stop'
$hz = 165
& (Join-Path $PSScriptRoot 'virtual-display.ps1') -Width 2560 -Height 1440 -Hz $hz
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
& (Join-Path $PSScriptRoot 'virtual-display.ps1') -Width 1920 -Height 1080 -Hz 120
Test-That 'installed again: still off' (@(Wait-Ours 0).Count -eq 0) (& $all)
$why = Set-Plugged $true
$shown = @(Wait-Ours 1)
Test-That 'installed again: one display at the new rate' ($why -eq '' -and $shown.Count -eq 1 -and [math]::Abs($shown[0].Hz - 120) -lt 0.5) "why '$why', $(& $all)"
$why = Set-Plugged $true
Test-That 'on twice is no failure' ($why -eq '' -and @(Wait-Ours 1).Count -eq 1) "why '$why', $(& $all)"
# Installed over one that is on: off, and the next switching on has the new mode.
& (Join-Path $PSScriptRoot 'virtual-display.ps1') -Width 2560 -Height 1440 -Hz $hz
Test-That 'installed while on: off' (@(Wait-Ours 0).Count -eq 0) (& $all)
$why = Set-Plugged $true
$shown = @(Wait-Ours 1)
Test-That 'then on at the new rate' ($why -eq '' -and $shown.Count -eq 1 -and [math]::Abs($shown[0].Hz - $hz) -lt 0.5) "why '$why', $(& $all)"
[void](Set-Plugged $false)
# Installed while no other display is there, as with a closed lid (songs-snv, 1.1.2027): Windows
# refuses to switch off its only display and then switches the device no more before a restart.
# So it stays on, and when a screen is back the watch's call still takes it out. The runner's own
# display goes as a device: one only taken off the desktop comes back during the install.
function Get-Others { return @(@([ClosedLid.Native]::Attached()) | Where-Object { $_.Name -ne $name }) }
function Wait-Others([bool]$There) {
    $until = (Get-Date).AddSeconds(30)
    while ([bool]@(Get-Others).Count -ne $There -and (Get-Date) -lt $until) { Start-Sleep -Milliseconds 500 }
    return [bool]@(Get-Others).Count
}
$why = Set-Plugged $true
[void](Wait-Ours 1)
$others = @(Get-PnpDevice -Class Display -PresentOnly | Where-Object { $_.FriendlyName -ne $name -and $_.Status -eq 'OK' })
foreach ($d in $others) { & pnputil.exe /disable-device $d.InstanceId | Out-Null; "     $($d.FriendlyName) off: pnputil answered $LASTEXITCODE" }
Test-That 'only the virtual one is shown' (-not (Wait-Others $false)) (& $all)
$threw = ''
try { & (Join-Path $PSScriptRoot 'virtual-display.ps1') -Width 2560 -Height 1440 -Hz $hz } catch { $threw = $_.Exception.Message }
Test-That 'installed with no other display: goes through' ($threw -eq '') $threw
Test-That 'installed with no other display: stays on' (@(Wait-Ours 1).Count -eq 1) (& $all)
foreach ($d in $others) { & pnputil.exe /enable-device $d.InstanceId | Out-Null; "     $($d.FriendlyName) on: pnputil answered $LASTEXITCODE" }
Test-That 'the other display is back' (Wait-Others $true) (& $all)
$why = Set-Plugged $false
Test-That 'then off, gone' ($why -eq '' -and @(Wait-Ours 0).Count -eq 0) "why '$why', $(& $all)"
if ($failed) { throw "$failed checks failed" }
'the virtual display works as set'
