# CI (bundle job, windows-2025, administrator): the bundle installed as the PC
# installs it, run as its service, killed and brought back by the SCM, then
# removed. The device runs on the runner's routed IPv4 (the PC's own address;
# install.ps1 adds none) with the stack's test clock (no dantesync on
# a runner).
#   .\ci-service-test.ps1 -Bundle <staged bundle> -DeviceConfig <test-dante-device.toml>
param(
    [Parameter(Mandatory)][string]$Bundle,
    [Parameter(Mandatory)][string]$DeviceConfig
)
$ErrorActionPreference = "Stop"

$instance = 14
$service = "dasio-$instance"
$exe = Join-Path $env:ProgramFiles "dasio\dasio.exe"

function Wait-Until([scriptblock]$Condition, [int]$Seconds, [string]$What) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Condition)) {
        if ((Get-Date) -gt $deadline) { throw "$What not within $Seconds s" }
        Start-Sleep -Milliseconds 200
    }
}

function Get-ServicePid {
    (Get-CimInstance Win32_Service -Filter "Name='$service'").ProcessId
}

# The bundle and the configs as the PC keeps them: in a folder only SYSTEM
# and administrators may change, users read (install.ps1 refuses any other,
# dasio#28 E19).
function New-AdminOnlyFolder([string]$Path) {
    New-Item -ItemType Directory -Force $Path | Out-Null
    & icacls.exe $Path /inheritance:r /grant:r "*S-1-5-18:(OI)(CI)F" "*S-1-5-32-544:(OI)(CI)F" "*S-1-5-32-545:(OI)(CI)RX" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "icacls $Path failed ($LASTEXITCODE)" }
}
$data = Join-Path $env:ProgramData "dasio"
$bundles = Join-Path $data "bundles"
$staged = Join-Path $bundles "ci"
New-AdminOnlyFolder $staged
Copy-Item -Force (Join-Path $Bundle "*") $staged
$Bundle = $staged

$route = Find-NetRoute -RemoteIPAddress 192.0.2.1 | Where-Object { $_.IPAddress } | Select-Object -First 1
$ip = $route.IPAddress
# The first instance is installed by its interface's name (-Iface, dasio#29):
# the device takes that interface's one IPv4 address at its start.
$iface = $route.InterfaceAlias
$ifaceAddrs = @(Get-NetIPAddress -InterfaceAlias $iface -AddressFamily IPv4)
if ($ifaceAddrs.Count -ne 1 -or $ifaceAddrs[0].IPAddress -ne $ip) { throw "the runner's interface '$iface' does not hold exactly ${ip}: $($ifaceAddrs.IPAddress -join ', ')" }
Write-Output "runner address $ip on '$iface'"
# install.ps1's NIC driver step (dasio#298, skipped by the test-clock installs
# below) reads the Dante NIC's hardware IDs and driver service through PnP:
# the same two reads on the runner's adapter, the service checked against its
# Enum key, then dasio's verdict on them (a runner NIC is of no pinned family).
$runnerNic = Get-NetAdapter | Where-Object { $_.Name -ceq $iface } | Select-Object -First 1
if (-not $runnerNic) { throw "no adapter named '$iface' on the runner" }
$runnerIds = @((Get-PnpDeviceProperty -InstanceId $runnerNic.PnPDeviceID -KeyName DEVPKEY_Device_HardwareIds).Data)
$runnerSvc = (Get-PnpDeviceProperty -InstanceId $runnerNic.PnPDeviceID -KeyName DEVPKEY_Device_Service).Data
$enumSvc = (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Enum\$($runnerNic.PnPDeviceID)" -Name Service).Service
if ($runnerIds.Count -eq 0 -or -not $runnerSvc -or $runnerSvc -ne $enumSvc) {
    throw "the runner NIC's PnP reads: hardware IDs '$($runnerIds -join ', ')', service '$runnerSvc', its Enum key's Service '$enumSvc'"
}
$driverArgs = @("pc-profile", "nic-driver")
foreach ($id in $runnerIds) { $driverArgs += @("--hardware-id", $id) }
$driverArgs += @("--service", $runnerSvc)
$driverVerdict = @(& (Join-Path $Bundle "dasio.exe") @driverArgs)
$driverExit = $LASTEXITCODE
if ($driverExit -ne 0 -or -not ($driverVerdict -match "is of no family the baseline pins a driver for")) {
    throw "dasio's verdict on the runner NIC's driver (exit $driverExit): $($driverVerdict -join ' ')"
}
Write-Output "runner NIC: driver $runnerSvc, $($runnerIds.Count) hardware IDs; $($driverVerdict -join ' ')"
# The guard of install.ps1's NIC driver step (dasio#298, PR #314 review):
# the bundle's own nic-driver-guard.ps1, the functions install.ps1 runs, on
# the runner. Its adapter carries the runner's address, so it is up with
# TCP/IP bound; the INF read is checked against its class key.
. (Join-Path $Bundle "nic-driver-guard.ps1")
$nicState = Get-NicState
$mine = $nicState[$runnerNic.InterfaceGuid]
if (-not $mine) {
    throw "the NIC guard's read: '$iface' ($($runnerNic.InterfaceGuid)) is not among the physical NICs: $(($nicState.Values | ForEach-Object { $_.Name }) -join ', ')"
}
$classKey = (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Enum\$($runnerNic.PnPDeviceID)" -Name Driver).Driver
$classInf = (Get-ItemProperty -LiteralPath "HKLM:\SYSTEM\CurrentControlSet\Control\Class\$classKey" -Name InfPath).InfPath
if (-not $mine.Up -or $mine.Bindings -notcontains "ms_tcpip" -or $mine.HardwareId -ne $runnerIds[0] -or $mine.Name -cne $iface -or
    -not $mine.Inf -or $mine.Inf -ne $classInf -or -not (Test-Path -LiteralPath (Join-Path $env:windir "INF\$($mine.Inf)"))) {
    throw "the NIC guard's read of '$iface': up $($mine.Up), bindings '$($mine.Bindings -join ', ')', hardware ID '$($mine.HardwareId)', INF '$($mine.Inf)' (class key: '$classInf')"
}
Write-Output "runner NIC: $($nicState.Count) physical; '$iface' up, INF $($mine.Inf), bindings $($mine.Bindings -join ', ')"
# The install's log line per NIC, and how the Dante address was given (the
# runner's from Azure's DHCP or set by hand: a PrefixOrigin either way).
$logged = @(Format-NicState $nicState)
$mineLine = "'$iface' ($($runnerNic.InterfaceGuid)): up True, INF $($mine.Inf), hardware ID $($mine.HardwareId), bindings $($mine.Bindings -join ', ')"
if ($logged.Count -ne $nicState.Count -or $logged -cnotcontains $mineLine) { throw "the NIC guard's log lines: $($logged -join ' | ')" }
$origin = Get-NicOrigin $iface $ip
if (@("Dhcp", "Manual", "WellKnown", "Other", "RouterAdvertisement") -cnotcontains $origin) { throw "the NIC guard's read of how '$iface' got $ip`: '$origin'" }
if ((Get-NicOrigin $iface "192.0.2.77") -ne "") { throw "the NIC guard reads an origin for an address '$iface' does not hold" }
Write-Output "runner NIC: '$iface' holds $ip from $origin"
# Nothing missing on an unchanged runner; each loss named on its own.
function Copy-NicState($State) {
    $copy = @{}
    foreach ($key in $State.Keys) { $copy[$key] = $State[$key].PSObject.Copy() }
    $copy
}
function Assert-NicMiss($After, [string]$Address, [string[]]$Want, [string]$What) {
    $got = @(Get-NicMiss $nicState $After $iface $Address)
    if (($got -join "|") -cne ($Want -join "|")) { throw "the NIC guard, ${What}: '$($got -join '|')', not '$($Want -join '|')'" }
}
$guid = $runnerNic.InterfaceGuid
Assert-NicMiss (Get-NicState) $ip @() "an unchanged runner"
$cut = Copy-NicState $nicState
$cut[$guid].Bindings = @($cut[$guid].Bindings | Where-Object { $_ -ne "ms_tcpip" })
Assert-NicMiss $cut $ip @("'$iface' no longer has ms_tcpip bound") "TCP/IP unbound"
$down = Copy-NicState $nicState
$down[$guid].Up = $false
Assert-NicMiss $down $ip @("'$iface' is not up") "the link down"
$gone = Copy-NicState $nicState
$gone.Remove($guid)
Assert-NicMiss $gone $ip @("'$iface' ($guid) is gone") "the adapter gone"
Assert-NicMiss $nicState "192.0.2.77" @("'$iface' does not hold 192.0.2.77") "another address"
$kept = @(Wait-NicKept $nicState $iface $ip { $true } 10)
if ($kept.Count) { throw "the NIC guard's wait on an unchanged runner: $($kept -join '; ')" }
# A read that fails in every poll is a miss at the deadline, never a throw.
$failed = @(Wait-NicKept $nicState $iface $ip { throw "a read failed" } 3)
if (($failed -join "|") -cne "reading the NICs failed: a read failed") { throw "the NIC guard's wait with a failing read: '$($failed -join '|')'" }
# Only the first read fails: the wait goes on and ends with nothing missing.
$script:polls = 0
$recovered = @(Wait-NicKept $nicState $iface $ip { $script:polls++; if ($script:polls -eq 1) { throw "a read failed" }; $true } 10)
if ($recovered.Count -or $script:polls -lt 2) { throw "the NIC guard's wait stopped at a failing read: '$($recovered -join '|')' after $script:polls polls" }
if (@(Get-NicMoved $nicState).Count) { throw "the NIC guard sees a driver INF moved on an unchanged runner" }
if ((Read-NicInf $runnerNic.PnPDeviceID) -ne $mine.Inf) { throw "the rollback's read of '$iface''s driver INF: '$(Read-NicInf $runnerNic.PnPDeviceID)', not '$($mine.Inf)'" }
# The driver store's third-party packages before an install, by published
# name: the rollback deletes one only when the install staged it.
$storeNames = @(Get-NicStaged)
$notOem = @($storeNames | Where-Object { $_ -notlike "oem*.inf" })
if ($notOem.Count) { throw "the driver store's published names: $($notOem -join ', '), not oemNN.inf" }
Write-Output "runner NIC: $($storeNames.Count) third-party driver packages in the store"
# The rollback's sweep (no NIC moved) finds a package by its INF's file
# name: read here on the runner's real packages, read only.
$third = @(Get-WindowsDriver -Online)
if (-not $third.Count) { throw "the runner's driver store has no third-party package to check the rollback's sweep on" }
foreach ($pkg in $third) {
    $name = [IO.Path]::GetFileName("$($pkg.OriginalFileName)")
    if (@(Get-NicStagedOf @() $name) -notcontains "$($pkg.Driver)") { throw "the rollback's sweep does not find $($pkg.Driver) by its INF $name ('$($pkg.OriginalFileName)')" }
    if (@(Get-NicStagedOf $storeNames $name).Count) { throw "the rollback's sweep finds a package of $name that was in the store before: $(@(Get-NicStagedOf $storeNames $name) -join ', ')" }
}
Write-Output "runner NIC: the rollback's sweep finds each of the $($third.Count) third-party packages by its INF's file name"
# A forced install moves every present device with the hardware ID: the
# rollback forces only when each was recorded on the same INF.
$noDevice = $mine.PSObject.Copy()
$noDevice.HardwareId = "PCI\VEN_FFFF&DEV_FFFF&SUBSYS_FFFFFFFF&REV_FF"
$noSelf = Get-NicForceBlock $nicState $noDevice
if ($noSelf -cne "'$iface' ($($mine.PnpId)) is not among the present devices with $($noDevice.HardwareId)") { throw "the NIC guard, a forced install that misses its own NIC: '$noSelf'" }
$base = Get-NicForceBlock $nicState $mine
Write-Output "runner NIC: a forced install by '$iface''s hardware ID: $(if ($base) { $base } else { 'every device it moves was recorded on its INF' })"
$unrecorded = Copy-NicState $nicState
$unrecorded.Remove($guid)
$why1 = Get-NicForceBlock $unrecorded $mine
$otherInf = Copy-NicState $nicState
$otherInf[$guid].Inf = "oem99999.inf"
$why2 = Get-NicForceBlock $otherInf $mine
$runnerDev = (Get-PnpDevice -InstanceId $runnerNic.PnPDeviceID).InstanceId
if (-not $base) {
    if ($why1 -cne "forcing $($mine.Inf) by $($mine.HardwareId) would also move $runnerDev, which was not recorded") { throw "the NIC guard, the runner NIC not recorded: '$why1'" }
    if ($why2 -cne "forcing $($mine.Inf) by $($mine.HardwareId) would also move '$iface', which ran oem99999.inf") { throw "the NIC guard, the runner NIC recorded on another INF: '$why2'" }
} elseif (-not $why1 -or -not $why2) {
    throw "the NIC guard allows a forced install with less recorded than on the runner: '$why1' / '$why2'"
}
$undo = Undo-NicDriver $nicState $iface $ip $storeNames "dasio-no-package.inf"
if ($undo -cne "nothing to roll back (no NIC's driver changed), back as before") { throw "the NIC guard's rollback on an unchanged runner: $undo" }
# The rollback's forced install compiles in an admin-only TEMP (TEMP and TMP
# back after it) and reaches newdev.dll: a hardware ID no device has fails
# with ERROR_NO_SUCH_DEVINST and changes nothing.
$guardTemp = Join-Path $bundles "ci-guard-tmp"
New-AdminOnlyFolder $guardTemp
$tempBefore = "$env:TEMP|$env:TMP"
Initialize-NicRollback $guardTemp
if ("$env:TEMP|$env:TMP" -ne $tempBefore) { throw "Initialize-NicRollback left TEMP/TMP at $env:TEMP|$env:TMP, not $tempBefore" }
# It forces from the package's own driver store copy (the INF folder holds
# only the published INF), resolved here for the runner NIC's driver, read
# only: the hardware ID no device has moves nothing.
$storeInf = Resolve-NicInf $mine.Inf
if ($storeInf -notlike "$env:windir\System32\DriverStore\FileRepository\*" -or -not (Test-Path -LiteralPath $storeInf)) { throw "the driver store copy of $($mine.Inf): '$storeInf'" }
Write-Output "runner NIC: $($mine.Inf) is $storeInf in the driver store"
$noPackage = ""
try { Resolve-NicInf "oem99999.inf" | Out-Null } catch { $noPackage = $_.Exception.Message }
if ($noPackage -notlike "the driver store holds 0 packages published as oem99999.inf*") { throw "the driver store copy of a package it does not hold: '$noPackage'" }
$forced = Invoke-NicForce "PCI\VEN_FFFF&DEV_FFFF&SUBSYS_FFFFFFFF&REV_FF" $mine.Inf
if ($forced.Error -ne -536870389 -or $forced.Inf -ne $storeInf -or $forced.Reboot) { throw "the forced install for a hardware ID no device has: $('0x{0:X8}' -f $forced.Error) from '$($forced.Inf)', not ERROR_NO_SUCH_DEVINST 0xE000020B from $storeInf" }
if (@(Get-NicMoved $nicState).Count) { throw "the forced install for no device moved a driver INF" }
if ((@(Get-NicStaged | Sort-Object) -join "|") -ne (@($storeNames | Sort-Object) -join "|")) { throw "the forced install for no device changed the driver store's packages" }
Write-Output "runner NIC: the NIC guard reads and judges as install.ps1 does, its rollback finds nothing to undo here, and the forced install reaches newdev.dll"
# The bundle ships dstack's Dante-leg script (dasio#298).
if (-not (Select-String -LiteralPath (Join-Path $Bundle "dante-leg.ps1") -SimpleMatch "dstack Dante leg" -Quiet)) { throw "the bundle's dante-leg.ps1 is not dstack's" }

# The test device at 10 ms (a shared runner's scheduling), its config and
# state file in an admin-only folder.
$work = Join-Path $bundles "ci-service"
New-AdminOnlyFolder $work
$state = (Join-Path $work "state.toml") -replace '\\', '/'
$text = (Get-Content $DeviceConfig) | Where-Object { $_ -notmatch '^state_file' } | ForEach-Object {
    if ($_ -match '^latency_ns') { 'latency_ns = 10000000' } else { $_ }
}
$text += "state_file = `"$state`""
$cfg = Join-Path $work "device.toml"
Set-Content -Path $cfg -Value $text

# Refused before anything changes: an address the PC does not have (no
# extra addresses), then a config whose ports clash with an installed
# instance's (several instances share the PC's address).
# The firewall lets in what comes for an instance's program, and nothing
# stays of a program that is gone (dasio#290): on a PC with one network
# Windows drops it otherwise, and the device gives no flow.
function Assert-ProgramRule([string]$Exe, [int]$Want, [string]$When) {
    $rules = @(Get-NetFirewallApplicationFilter -Program $Exe, $Exe.Replace($env:ProgramFiles, "%ProgramFiles%") -ErrorAction SilentlyContinue | Get-NetFirewallRule)
    if ($rules.Count -ne $Want) { throw "${When}: $($rules.Count) firewall rules of $Exe, not $Want" }
    foreach ($r in $rules) {
        $udp = ($r | Get-NetFirewallPortFilter).Protocol
        if ("$($r.Direction) $($r.Action) $($r.Enabled) $($r.Profile) $udp" -ne "Inbound Allow True Any UDP") { throw "${When}: the rule of $Exe is $($r.Direction) $($r.Action) enabled=$($r.Enabled) $($r.Profile) $udp" }
    }
}
# The rig service's own rule (dasio#392): one TCP port, only with a rig.toml.
function Assert-RigRule([string]$Exe, [int]$Want, [string]$When) {
    $rules = @(Get-NetFirewallRule -Name "dasio-rig-in-$(Split-Path -Leaf $Exe)" -ErrorAction SilentlyContinue)
    if ($rules.Count -ne $Want) { throw "${When}: $($rules.Count) rig service rules of $Exe, not $Want" }
    foreach ($r in $rules) {
        $port = $r | Get-NetFirewallPortFilter
        $is = "$($r.Direction) $($r.Action) $($r.Enabled) $($port.Protocol) $($port.LocalPort) $(($r | Get-NetFirewallApplicationFilter).Program)"
        if ($is -ne "Inbound Allow True TCP 8795 $Exe") { throw "${When}: the rig service's rule is $is" }
    }
}
function Assert-Refused([scriptblock]$Install, [string]$Why) {
    $refused = $false
    try { & $Install } catch { $refused = $_.Exception.Message -match $Why; Write-Output "refused: $($_.Exception.Message)" }
    if (-not $refused) { throw "install was not refused for: $Why" }
    if (Get-Service -Name $service -ErrorAction SilentlyContinue) { throw "a refused install made $service" }
}
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip 192.0.2.77 -Config $cfg -Name "ci-asio-dante" -TestClock } "not one of this PC's addresses"
$other = Join-Path $env:ProgramData "dasio\instance-15"
New-Item -ItemType Directory -Force $other | Out-Null
Set-Content -Path (Join-Path $other "device.toml") -Value "arc_port = 4441`ncmc_port = 8800`nflows_port = 4456`nprocess_id = 1"
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock } "cmc_port 8800 is taken by instance-15"
Remove-Item -Recurse -Force $other
# -Ip or -Iface: exactly one; an interface without exactly one IPv4 address.
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Iface $iface -Config $cfg -Name "ci-asio-dante" -TestClock } "exactly one of -Ip <address> and -Iface"
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Config $cfg -Name "ci-asio-dante" -TestClock } "exactly one of -Ip <address> and -Iface"
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Iface "dasio-no-such-interface" -Config $cfg -Name "ci-asio-dante" -TestClock } "has 0 IPv4 addresses"
# A real clock needs dasio's NDIS filter bound to the adapter (dasio#125); the runner has none.
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" } "dasio_pacer\) is not bound to"
# The NIC driver step's guard runs from the bundle only when SHA256SUMS lists
# it, its hash and writers checked like every bundle file's (dasio#298).
$unlisted = Join-Path $bundles "ci-unlisted"
New-AdminOnlyFolder $unlisted
Copy-Item -Force (Join-Path $Bundle "*") $unlisted
Get-Content (Join-Path $Bundle "SHA256SUMS") | Where-Object { $_ -notmatch "  nic-driver-guard\.ps1$" } | Set-Content -Path (Join-Path $unlisted "SHA256SUMS")
Assert-Refused { & (Join-Path $unlisted "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock } "SHA256SUMS does not list nic-driver-guard\.ps1"

# Elevated, the install runs only what non-administrators cannot change
# (dasio#28 E19). Refused before anything changes: a bundle in a folder
# users may change (a folder made directly under C:\ inherits Authenticated
# Users: Modify, as FOH's C:\dasio-runs did), a config in one, and an
# admin-only bundle inside a folder users may delete (renamed away, a
# folder of their own takes its place).
$open = "C:\dasio-ci-open"
New-Item -ItemType Directory -Force $open | Out-Null
& icacls.exe $open /grant "*S-1-5-32-545:(OI)(CI)M" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "icacls $open failed ($LASTEXITCODE)" }
$openBundle = Join-Path $open "bundle"
New-Item -ItemType Directory -Force $openBundle | Out-Null
Copy-Item -Force (Join-Path $Bundle "*") $openBundle
Assert-Refused { & (Join-Path $openBundle "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock } ("the bundle folder .+" + [regex]::Escape("BUILTIN\Users (on $openBundle)"))
$openCfg = Join-Path $open "device.toml"
Copy-Item -Force $cfg $openCfg
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Config $openCfg -Name "ci-asio-dante" -TestClock } "the config .+ can be changed by BUILTIN\\Users"
$inner = Join-Path $open "inner"
New-AdminOnlyFolder $inner
Copy-Item -Force (Join-Path $Bundle "*") $inner
Assert-Refused { & (Join-Path $inner "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock } ([regex]::Escape("BUILTIN\Users (on $open)"))
Remove-Item -Recurse -Force $open
# A path through a link: the checks would read the target's permissions,
# never those of the folders above the target.
$viaLink = Join-Path $env:ProgramData "dasio-ci-via-link"
New-Item -ItemType Junction -Path $viaLink -Target $Bundle | Out-Null
Assert-Refused { & (Join-Path $viaLink "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock } ([regex]::Escape("goes through a link ($viaLink)"))
[System.IO.Directory]::Delete($viaLink)
# dasio's data folder becomes admin-only; refused with nothing else changed:
# a folder in it users may change (a rollback folder made before the
# install: the exe the install keeps there goes back into Program Files on
# a failure, and the LocalSystem service runs it), and a link in it (this
# elevated script would follow it).
$planted = Join-Path $data "instance-$instance\rollback"
New-Item -ItemType Directory -Force $planted | Out-Null
& icacls.exe $planted /grant "*S-1-5-32-545:(OI)(CI)M" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "icacls $planted failed ($LASTEXITCODE)" }
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock } ([regex]::Escape("BUILTIN\Users (on $planted)"))
if ((Get-Acl $data).AreAccessRulesProtected) { throw "the refused install changed the permissions of $data" }
Remove-Item -Recurse -Force $planted
# An entry a folder in it only passes down (inherit-only): its items carry it
# as inherited, and protecting the data folder would not remove it.
$passer = Join-Path $data "instance-$instance\passer"
New-Item -ItemType Directory -Force $passer | Out-Null
& icacls.exe $passer /grant "*S-1-5-32-545:(OI)(CI)(IO)M" | Out-Null
if ($LASTEXITCODE -ne 0) { throw "icacls $passer failed ($LASTEXITCODE)" }
Set-Content -Path (Join-Path $passer "device.toml") -Value "x"
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock } ([regex]::Escape("BUILTIN\Users (on $passer)"))
if ((Get-Acl $data).AreAccessRulesProtected) { throw "the refused install changed the permissions of $data" }
Remove-Item -Recurse -Force $passer
$link = Join-Path $data "instance-$instance\link"
New-Item -ItemType Junction -Path $link -Target $env:TEMP | Out-Null
Assert-Refused { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock } ([regex]::Escape("links under $data"))
# The junction only, never what it points to.
[System.IO.Directory]::Delete($link)
Write-Output "refused: a bundle, a config or a data folder others may change, and a link in the data folder"

# A state file another device left at this config's state path (1.11.2026,
# FOH PC: the new config came up under the old device's name with its
# subscriptions): the install moves it aside, the device starts as the
# config names it.
$stateWin = $state -replace '/', '\'
Set-Content -Path $stateWin -Value "name = `"foreign-device`"`nconfig_name = `"foreign-device`""

# A failed native command just before (FOH 3.11.2026: the install stopped
# the band's service and threw, as dtray.exe, a GUI program, leaves the
# exit code of whatever ran before it).
cmd /c exit 7
# dasio#211: a per-user dtray Run value as an earlier install left it (FOH,
# mbc): the machine-wide one replaces it, so the install removes it.
$runKey = "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run"
$runAll = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run"
$wantRun = '"' + (Join-Path $env:ProgramFiles "dasio\dtray.exe") + '"'
# Ours in SYSTEM's hive (what a SYSTEM install left on mbc and dsg): another
# hive than the installer's, so an install that cleared only its own HKCU
# fails here. Another dtray's value in the installer's own hive: kept.
$runSystem = "Registry::HKEY_USERS\S-1-5-18\Software\Microsoft\Windows\CurrentVersion\Run"
$otherRun = '"C:\dasio-ci-other\dtray.exe"'
foreach ($k in $runKey, $runSystem) { if (-not (Test-Path $k)) { New-Item -Path $k | Out-Null } }
Set-ItemProperty -Path $runSystem -Name "dtray" -Value $wantRun
Set-ItemProperty -Path $runKey -Name "dtray" -Value $otherRun
# The rule dasio 1.0.19 to 1.0.24 made for the name service (dasio#372).
New-NetFirewallRule -Name "dasio-udp-in-dmdns.exe" -DisplayName "dmdns.exe (UDP in)" -Direction Inbound -Action Allow -Protocol UDP -Program (Join-Path $env:ProgramFiles "dstack\dmdns.exe") -Profile Any | Out-Null
& (Join-Path $Bundle "install.ps1") -Instance $instance -Iface $iface -Config $cfg -Name "ci-asio-dante" -TestClock
# dasio's data folder: protected from what ProgramData passes down (users
# may add files and folders there); users read it and change nothing in it.
$rootAcl = Get-Acl $data
if (-not $rootAcl.AreAccessRulesProtected) { throw "$data still inherits ProgramData's permissions" }
$others = @("S-1-5-32-545", "S-1-5-11", "S-1-1-0", "S-1-5-4")
foreach ($path in $data, (Join-Path $data "instance-$instance"), (Join-Path $data "instance-$instance\device.toml")) {
    foreach ($rule in (Get-Acl $path).GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])) {
        if ($rule.AccessControlType -eq "Allow" -and $others -contains $rule.IdentityReference.Value -and ([int]$rule.FileSystemRights -band 0x500D0046)) {
            throw "$($rule.IdentityReference.Value) may change $path ($($rule.FileSystemRights))"
        }
    }
}
Write-Output "the data folder is admin-only, users read"
# The instance runs its own binary, named after its device.
$own = Join-Path $env:ProgramFiles "dasio\dasio-test-device.exe"
if ((Get-CimInstance Win32_Service -Filter "Name='$service'").PathName -notmatch [regex]::Escape("`"$own`"")) { throw "$service does not run $own" }
if ((Get-CimInstance Win32_Service -Filter "Name='$service'").PathName -notmatch [regex]::Escape("--iface `"$iface`"")) { throw "$service does not run on its interface's name" }
$aside = @(Get-ChildItem $work -Filter "state.toml.replaced-*")
if ($aside.Count -ne 1) { throw "the foreign state was not moved aside ($($aside.Count) copies)" }
if ((Get-Content $aside[0].FullName -Raw) -notmatch 'foreign-device') { throw "the moved-aside file is not the foreign state" }
# The device writes its state only when something in it changes, so none
# may be there yet; one that is there is its own.
if ((Test-Path $stateWin) -and ((Get-Content $stateWin -Raw) -match 'foreign-device')) { throw "the device runs under the foreign state" }
Write-Output "a foreign state file was moved aside: $($aside[0].Name)"
# dstack's shared Dante name service (dasio#361): installed as its own
# service, well, named after this PC, and the device answers through it.
function Get-Hub { (Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 "http://127.0.0.1:8712/api/status").Content | ConvertFrom-Json }
$hubExe = Join-Path $env:ProgramFiles "dstack\dmdns.exe"
if ((Get-FileHash $hubExe).Hash -ne (Get-FileHash (Join-Path $Bundle "dmdns.exe")).Hash) { throw "the installed dmdns is not the bundle's" }
$hub = Get-Hub
if ($hub.app -ne "dmdns" -or $hub.health -ne "ok") { throw "the name service is not well: $($hub | ConvertTo-Json -Compress)" }
if ($hub.machine.name -cne $env:COMPUTERNAME.ToLower()) { throw "the name service calls this PC '$($hub.machine.name)'" }
Wait-Until { (Get-Hub).apps -contains "dasio-test-device" } 20 "the device on the shared name service"
Write-Output "the shared name service: $((Get-Hub).line)"
# ... and is let in by the firewall through its own rule: the one an older
# install.ps1 made for it is gone (dasio#372).
Assert-ProgramRule $hubExe 1 "after the install"
# The PC profile check reads the same service: silent while the device is on
# it, named when it does not run.
$hubSite = Join-Path $env:ProgramData "dasio\pc-profile.toml"
if (Test-Path $hubSite) { throw "a site profile is there already: this step would overwrite it" }
Set-Content -Path $hubSite -Value @('name = "ci"', "nic_guid = ""$((Get-NetAdapter -Name $iface).InterfaceGuid)""")
function Get-HubProblem { @(& (Join-Path $env:ProgramFiles "dasio\dasio.exe") pc-profile check | Where-Object { $_ -match "dmdns" }) }
$well = @(Get-HubProblem)
if ($well.Count) { throw "the check names a well name service: $well" }
Stop-Service dmdns
# @() again: a function hands its one line over as a plain string.
$gone = @(Get-HubProblem)
if ($gone.Count -ne 1 -or $gone[0] -notmatch "no answer") { throw "the check does not name a missing name service: $gone" }
Start-Service dmdns
Wait-Until { (Get-Hub).apps -contains "dasio-test-device" } 20 "the device back on the shared name service"
Remove-Item $hubSite
$hubPid = (Get-CimInstance Win32_Service -Filter "Name='dmdns'").ProcessId
# dtray (dstack's tray): installed, started at the user's logon, the instance
# expected, and its line read from the running device's status.
$dtray = Join-Path $env:ProgramFiles "dasio\dtray.exe"
if (-not (Test-Path $dtray)) { throw "no dtray installed" }
# dtray-cli: the console twin scripts call; its output and exit code reach us.
$dtrayCli = Join-Path $env:ProgramFiles "dasio\dtray-cli.exe"
if (-not (Test-Path $dtrayCli)) { throw "no dtray-cli installed" }
# dasio#211: one machine-wide Run value, so every user's logon starts dtray,
# whoever ran the install (the PCs: SYSTEM, whose HKCU is its own hive): the
# quoted path, dtray's own run_value text. A user's second dtray exits at once
# (dtray's per-session mutex), and the install removed the per-user duplicate.
$gotRun = (Get-ItemProperty $runAll -Name "dtray" -ErrorAction SilentlyContinue).dtray
if ($gotRun -ne $wantRun) { throw "dtray does not start at every user's logon: HKLM Run dtray is '$gotRun', not '$wantRun' (dasio#211)" }
if (Get-ItemProperty $runSystem -Name "dtray" -ErrorAction SilentlyContinue) { throw "the install left SYSTEM's per-user dtray Run value next to the machine-wide one (dasio#211)" }
if ((Get-ItemProperty $runKey -Name "dtray" -ErrorAction SilentlyContinue).dtray -ne $otherRun) { throw "the install removed another dtray's per-user Run value (dasio#211)" }
Remove-ItemProperty -Path $runKey -Name "dtray"
if (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" -Name "dasio-tray" -ErrorAction SilentlyContinue) { throw "the former dasio-tray still starts at logon" }
$expected = Join-Path $env:ProgramData "dstack\devices\test-device.device"
if (-not (Test-Path $expected)) { throw "no expected-device file $expected" }
# Windows PowerShell 5.1 turns a native program's stderr into an error
# record, which "Stop" throws on even when it goes to $null: dtray-cli warns
# there of a lookup the hub refused, and still prints.
function Read-Tray {
    $ErrorActionPreference = "Continue"
    & $dtrayCli --print 2>$null | Out-String
}
Wait-Until { (Read-Tray) -match "(no DAW|DAW attached) .+ @ \d+ kHz .+ in [\d.]+ / out [\d.]+ ms .+ late \d+/min" } 30 "dtray's dasio line for the instance"
$trayOut = Read-Tray
if ($LASTEXITCODE -ne 0) { throw "dtray-cli --print exit $LASTEXITCODE" }
# The same stderr rule: this call's refusal is expected.
$ErrorActionPreference = "Continue"
$refused = & $dtrayCli --switch nosuch band 2>&1 | Out-String
$code = $LASTEXITCODE
$ErrorActionPreference = "Stop"
if ($code -ne 1) { throw "dtray-cli --switch to an unknown switch: exit $code, not 1" }
if ($refused -notmatch "no switch nosuch") { throw "dtray-cli's refusal does not say why: $refused" }
Write-Output "dtray:`n$trayOut"
if ($trayOut -notmatch "test-device") { throw "dtray does not name the device" }
$svc = Get-CimInstance Win32_Service -Filter "Name='$service'"
if ($svc.StartMode -ne "Auto") { throw "start mode $($svc.StartMode), not Auto" }
if ($svc.StartName -ne "LocalSystem") { throw "account $($svc.StartName), not LocalSystem" }
$failure = (& sc.exe qfailure $service) -join "`n"
foreach ($delay in 2000, 5000, 30000) {
    if ($failure -notmatch "RESTART -- Delay = $delay") { throw "no restart after $delay ms:`n$failure" }
}
$flag = (& sc.exe qfailureflag $service) -join "`n"
if ($flag -notmatch "TRUE") { throw "no restart after an error exit:`n$flag" }

# The device drives a host on the driver: the probe through the service.
Wait-Until { Test-Path (Join-Path $env:ProgramData "dasio\instance-$instance\dasio.log") } 20 "the device's log"
# Which dasio runs (dasio#346): the installed program says the workspace's
# version, and the running instance logged the same one at its start.
$saidVersion = (& (Join-Path $env:ProgramFiles "dasio\dasio.exe") --version | Out-String).Trim()
if ($saidVersion -notmatch '^dasio \d+\.\d+\.\d+$') { throw "dasio --version says '$saidVersion'" }
$startLine = 'dasio starts version="' + ($saidVersion -replace '^dasio ', '') + '"'
Wait-Until { Select-String -LiteralPath (Join-Path $env:ProgramData "dasio\instance-$instance\dasio.log") -SimpleMatch $startLine -Quiet -ErrorAction SilentlyContinue } 20 "the log's line '$startLine'"
# The test clock never waits for a calm Windows after a boot (dasio#28): a
# fresh runner is minutes past its boot.
Wait-Until { (Get-Content (Join-Path $env:ProgramData "dasio\instance-$instance\dasio.log") -ErrorAction SilentlyContinue) -match 'the wait for a calm Windows is over: the device starts its media reason="?test-clock"? waited_s=0' } 20 "the test clock's start without the boot wait"
# The shape record for the ASIO driver (dasio#269): the service writes it
# before any wait, 28 bytes (shm::record), from the config the device reads
# (the test device: 32 RX, 16 TX, 96 kHz). Every user may read it; only SYSTEM
# and the administrators may change it.
$record = Join-Path $env:ProgramData "dasio\instance-$instance\shape.rec"
Wait-Until { Test-Path -LiteralPath $record } 20 "the shape record"
Wait-Until { (Get-Content (Join-Path $env:ProgramData "dasio\instance-$instance\dasio.log") -ErrorAction SilentlyContinue) -match "the shape record for the ASIO driver is in place" } 20 "the shape record's log line"
$recordBytes = [System.IO.File]::ReadAllBytes($record)
if ($recordBytes.Length -ne 28) { throw "the shape record is $($recordBytes.Length) bytes, not 28" }
if ([System.Text.Encoding]::ASCII.GetString($recordBytes, 0, 4) -ne "DSHP") { throw "the shape record has no DSHP magic" }
$recordWords = 0..6 | ForEach-Object { [System.BitConverter]::ToUInt32($recordBytes, 4 * $_) }
if ($recordWords[1] -ne 1 -or $recordWords[2] -ne 32 -or $recordWords[3] -ne 16 -or $recordWords[5] -ne 96000) {
    throw "the shape record says version $($recordWords[1]), $($recordWords[2]) in, $($recordWords[3]) out, $($recordWords[5]) Hz; the test device has 32 in, 16 out at 96000 Hz"
}
if (@(16, 32, 64, 128, 256) -notcontains $recordWords[4]) { throw "the shape record's block $($recordWords[4]) is not a device block" }
$changeRights = [System.Security.AccessControl.FileSystemRights]"WriteData, AppendData, Delete, ChangePermissions, TakeOwnership, WriteExtendedAttributes, WriteAttributes"
$readers = @()
foreach ($entry in (Get-Acl -LiteralPath $record).Access) {
    $who = $entry.IdentityReference.Value
    if ($entry.AccessControlType -ne "Allow") { continue }
    if ($who -eq "NT AUTHORITY\SYSTEM" -or $who -eq "BUILTIN\Administrators") { continue }
    if ($entry.FileSystemRights -band $changeRights) { throw "the shape record can be changed by $who ($($entry.FileSystemRights))" }
    $readers += $who
}
if ($readers -notcontains "BUILTIN\Users") { throw "the shape record cannot be read by users (readers: $($readers -join ', ')): a DAW as another user would not see it" }
# On its interface's address, its control ports the first free slot (its
# config names none, dasio#89; nothing else holds slot 0 on the runner).
Wait-Until { (Get-Content (Join-Path $env:ProgramData "dasio\instance-$instance\dasio.log") -ErrorAction SilentlyContinue) -match "the device's address ip=$([regex]::Escape($ip)) place=" } 20 "the device on its interface's address"
Wait-Until { (Get-Content (Join-Path $env:ProgramData "dasio\instance-$instance\dasio.log") -ErrorAction SilentlyContinue) -match "the device's control ports: the set it had last time, else the first free on its address arc=4440 cmc=8800 flows=4455 process_id=0" } 20 "the device's picked control ports"
Start-Sleep -Seconds 2
$probe = (& $exe probe --instance $instance --seconds 3) -join "`n"
if ($LASTEXITCODE -ne 0) { throw "probe failed ($LASTEXITCODE):`n$probe" }
Write-Output $probe
# The host must reach the SERVICE's device (session 0) from this session: a
# driver that cannot see the device free-runs and reports its block as both
# latencies; the device reports B + P in and W + its TX latency out.
if ($probe -notmatch "block (\d+) latency_in (\d+) latency_out (\d+)") { throw "no latencies in the probe's line" }
$block, $in, $out = [int]$Matches[1], [int]$Matches[2], [int]$Matches[3]
if ($in -le $block -or $out -le $block) { throw "the probe ran without the service's device (latency $in/$out at block $block)" }
if ($probe -notmatch "switches (\d+)") { throw "no switches in the probe's line" }
$switches = [int]$Matches[1]
# 3 s at the test device's block (at most 256 frames at 96 kHz): over 1000.
if ($switches -lt 1000) { throw "only $switches switches in 3 s" }

# A crash: the SCM's recovery starts it again within its 2 s delay.
$before = Get-ServicePid
Stop-Process -Id $before -Force
Wait-Until { (Get-Service $service).Status -eq "Running" -and (Get-ServicePid) -ne $before -and (Get-ServicePid) -ne 0 } 15 "a restart after the kill"
Write-Output "restarted: pid $before -> $(Get-ServicePid)"

# A second instance installed while the first runs: each runs its own
# binary, so the first keeps running.
$second = 15
$work2 = Join-Path $bundles "ci-service-2"
New-AdminOnlyFolder $work2
$state2 = (Join-Path $work2 "state.toml") -replace '\\', '/'
$text2 = $text | Where-Object { $_ -notmatch '^state_file' } | ForEach-Object {
    if ($_ -match '^name ') { 'name = "dasio-ci-2"' } else { $_ }
}
$text2 += "state_file = `"$state2`""
$text2 += "arc_port = 4441", "cmc_port = 8801", "flows_port = 4456", "process_id = 1"
$cfg2 = Join-Path $work2 "device.toml"
Set-Content -Path $cfg2 -Value $text2
$first = Get-ServicePid
& (Join-Path $Bundle "install.ps1") -Instance $second -Ip $ip -Config $cfg2 -Name "ci-asio-dante-2" -TestClock -SpareBlocks 1
if ((Get-Service "dasio-$second").Status -ne "Running") { throw "the second instance is not running" }
# The test clock is the only one that runs without dasio_pacer (dasio#125);
# it says so in its log.
Wait-Until { (Get-Content (Join-Path $env:ProgramData "dasio\instance-$second\dasio.log") -ErrorAction SilentlyContinue) -match "test clock: audio TX on the UDP sockets, without dasio's NDIS filter" } 20 "the second instance's test-clock UDP TX"
if ((Get-CimInstance Win32_Service -Filter "Name='dasio-$second'").PathName -notmatch '--spare-blocks 1') { throw "the second instance runs without its spare block" }
Wait-Until { (Get-Content (Join-Path $env:ProgramData "dasio\instance-$second\dasio.log") -ErrorAction SilentlyContinue) -match 'spare_blocks=1' } 20 "the second instance serving with a spare block"
Wait-Until { (Get-Content (Join-Path $env:ProgramData "dasio\instance-$second\dasio.log") -ErrorAction SilentlyContinue) -match "the device's control ports: from its config arc=4441 cmc=8801 flows=4456 process_id=1" } 20 "the second instance on its config's ports"
if ((Get-ServicePid) -ne $first) { throw "the same binary restarted the first instance: pid $first -> $(Get-ServicePid)" }
Write-Output "second instance installed beside the first (pid $first kept)"

# An install while files come and go under the data folder: a running
# device writes its state through a .tmp it renames, its log rotates
# (main CI 42801226358: the protection pass read a .tmp that had just
# gone, and the install failed).
$churnDir = Join-Path $data "instance-$instance"
$churn = Start-Job -ArgumentList $churnDir -ScriptBlock {
    param($d)
    $end = (Get-Date).AddSeconds(90)
    $i = 0
    while ((Get-Date) -lt $end) {
        $f = Join-Path $d "churn-$($i % 50).tmp"
        Set-Content -Path $f -Value "x"
        Remove-Item -LiteralPath $f -ErrorAction SilentlyContinue
        $i++
    }
}
try {
    foreach ($k in 1..3) {
        & (Join-Path $Bundle "install.ps1") -Instance $second -Ip $ip -Config $cfg2 -Name "ci-asio-dante-2" -TestClock | Out-Null
    }
} finally {
    # A job whose pipeline ended in that moment throws ObjectDisposed from
    # Stop-Job (PR #272's run 46542348902): it has stopped, which is all
    # this asks. Any other error still fails the test.
    try { Stop-Job $churn } catch [System.Management.Automation.PSObjectDisposedException] { Write-Output "the churn job had already ended" }
    Remove-Job $churn -Force
    Get-ChildItem $churnDir -Filter "churn-*.tmp" -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue
}
if ((Get-Service "dasio-$second").Status -ne "Running") { throw "dasio-$second is not running after the installs beside the churn" }
Write-Output "three installs while files came and went in the data folder"

# A new binary for the second instance while both run: only it restarts;
# the first runs its own binary until its own install.
$newer = Join-Path $bundles "ci-newer"
New-AdminOnlyFolder $newer
Copy-Item -Force (Join-Path $Bundle "*") $newer
# One byte past the image: a different file Windows still runs.
[System.IO.File]::AppendAllText((Join-Path $newer "dasio.exe"), " ")
$sums = Get-Content (Join-Path $newer "SHA256SUMS") | ForEach-Object {
    $hash, $file = $_ -split "  ", 2
    "$((Get-FileHash (Join-Path $newer $file) -Algorithm SHA256).Hash.ToLower())  $file"
}
Set-Content -Path (Join-Path $newer "SHA256SUMS") -Value $sums
# A device already named dasio-*: its binary keeps the name (no doubled prefix).
$own2 = Join-Path $env:ProgramFiles "dasio\dasio-ci-2.exe"
Assert-RigRule $own2 0 "before its rig.toml"
$rig2 = Join-Path $data "instance-$second\rig.toml"
Set-Content -Path $rig2 -Value "machine = 'ci'", "addr = '127.0.0.1:8795'"
& (Join-Path $newer "install.ps1") -Instance $second -Ip $ip -Config $cfg2 -Name "ci-asio-dante-2" -TestClock
Assert-RigRule $own2 1 "after the update"
Remove-Item -LiteralPath $rig2
$want = (Get-FileHash (Join-Path $newer "dasio.exe")).Hash
if ((Get-FileHash $exe).Hash -ne $want) { throw "the installed binary is not the new one" }
if ((Get-FileHash $own2).Hash -ne $want) { throw "the second instance's binary is not the new one" }
if ((Get-FileHash $own).Hash -eq $want) { throw "the first instance's binary changed without its install" }
if ((Get-ServicePid) -ne $first) { throw "the second instance's update restarted the first (pid $first -> $(Get-ServicePid))" }
& (Join-Path $newer "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock
if ((Get-FileHash $own).Hash -ne $want) { throw "the first instance's binary is not the new one after its install" }
foreach ($n in $instance, $second) {
    if ((Get-Service "dasio-$n").Status -ne "Running") { throw "dasio-$n is not running after the update" }
}
if ((Get-ServicePid) -eq $first) { throw "the first instance still runs the old binary (pid $first)" }
Write-Output "each instance runs the new binary after its own install"

# A device renamed in its config (dasio#271, dcontroller#169: venue
# suffixes): the install runs it from its new binary and leaves nothing of
# the old name, neither dtray's expected-device file nor the old binary.
# The ASIO name (-Name) stays: a new one is a new device to the DAW.
$devicesDir = Join-Path $env:ProgramData "dstack\devices"
$oldMarker2 = Join-Path $devicesDir "dasio-ci-2.device"
if (-not (Test-Path -LiteralPath $oldMarker2)) { throw "no expected-device file for dasio-ci-2 before the rename" }
# A rule somebody made by hand for the old program goes with it.
New-NetFirewallRule -DisplayName "dasio ci by hand" -Direction Inbound -Action Allow -Protocol UDP -Program $own2.Replace($env:ProgramFiles, "%ProgramFiles%") | Out-Null
$renamed2 = (Get-Content $cfg2) | ForEach-Object { if ($_ -match '^name ') { 'name = "dasio-ci-2-snv"' } else { $_ } }
Set-Content -Path $cfg2 -Value $renamed2
# Its state as dcontroller's rename leaves it: the new name in Dante, still
# the old config's, and a subscription. The same device (dasio#290, the keys
# notebook 24.12.2026: the install moved the file aside, the subscription
# was gone).
$rxNames2 = @($renamed2 | Where-Object { $_ -match '^\s*"RX \d+",?\s*$' } | ForEach-Object { $_.Trim().TrimEnd(',') })
$txNames2 = @($renamed2 | Where-Object { $_ -match '^\s*"TX \d+",?\s*$' } | ForEach-Object { $_.Trim().TrimEnd(',') })
if (-not $rxNames2.Count -or -not $txNames2.Count) { throw "the test config's channel lists were not read ($($rxNames2.Count) RX, $($txNames2.Count) TX)" }
$stateWin2 = $state2 -replace '/', '\'
Set-Content -Path $stateWin2 -Value @(
    'name = "dasio-ci-2-snv"', 'config_name = "dasio-ci-2"',
    ('rx = [' + ($rxNames2 -join ', ') + ']'), ('tx = [' + ($txNames2 -join ', ') + ']'),
    '', '[[subscriptions]]', 'rx = 1', 'tx_channel = "CI 1"', 'tx_device = "ci-no-such-device"')
$first2 = Get-ServicePid
& (Join-Path $newer "install.ps1") -Instance $second -Ip $ip -Config $cfg2 -Name "ci-asio-dante-2" -TestClock
$renamedExe2 = Join-Path $env:ProgramFiles "dasio\dasio-ci-2-snv.exe"
Assert-ProgramRule $renamedExe2 1 "after the rename"
Assert-ProgramRule $own2 0 "after the rename"
Assert-RigRule $own2 0 "after the rename"
Assert-RigRule $renamedExe2 0 "after the rename"
if ((Get-Service "dasio-$second").Status -ne "Running") { throw "dasio-$second is not running after its rename" }
if ((Get-CimInstance Win32_Service -Filter "Name='dasio-$second'").PathName -notlike "`"$renamedExe2`"*") { throw "dasio-$second does not run its renamed binary" }
if (Test-Path -LiteralPath $own2) { throw "the rename left the old binary $own2 (dasio#271)" }
if (Test-Path -LiteralPath $oldMarker2) { throw "the rename left dtray's old expected-device file $oldMarker2 (dasio#271)" }
if (-not (Test-Path -LiteralPath (Join-Path $devicesDir "dasio-ci-2-snv.device"))) { throw "no expected-device file for the new name" }
if ((Get-Content -LiteralPath (Join-Path $data "instance-$second\dtray-device") -Raw).Trim() -ne "dasio-ci-2-snv") { throw "dtray-device does not name the new device" }
if (-not (Test-Path "HKLM:\SOFTWARE\ASIO\ci-asio-dante-2")) { throw "the rename changed the ASIO name" }
if ((Get-ServicePid) -ne $first2) { throw "the second instance's rename restarted the first" }
if (@(Get-ChildItem $work2 -Filter "state.toml.replaced-*").Count) { throw "the rename moved the device's own state aside (dasio#290)" }
# The device saves the config's new name into the state at its start.
# It replaces the file then, so a read may find it in use.
Wait-Until { (Get-Content $stateWin2 -Raw -ErrorAction SilentlyContinue) -match 'config_name = "dasio-ci-2-snv"' } 30 "the state following the renamed config (dasio#290)"
if ((Get-Content $stateWin2 -Raw) -notmatch 'tx_device = "ci-no-such-device"') { throw "the rename lost the device's subscription (dasio#290)" }
$own2 = $renamedExe2
Write-Output "a renamed device: new binary and expected-device file, the old ones removed, ASIO name, state and subscription kept"

# A re-install given the instance's own installed config (dasio#148,
# iem-snv 16.11: Copy-Item refused to copy the file onto itself and the
# install rolled back). Written in upper case: Windows paths match in any case.
$installedCfg = Join-Path $data "instance-$instance\device.toml"
$cfgBefore = (Get-FileHash $installedCfg).Hash
& (Join-Path $newer "install.ps1") -Instance $instance -Ip $ip -Config $installedCfg.ToUpperInvariant() -Name "ci-asio-dante" -TestClock
if ((Get-Service "dasio-$instance").Status -ne "Running") { throw "dasio-$instance is not running after the re-install with its installed config" }
if ((Get-FileHash $installedCfg).Hash -ne $cfgBefore) { throw "the re-install with its installed config changed it" }
Write-Output "a re-install with the instance's installed config keeps it and runs"

# The shared dasio.exe held open (a scanner, a probe still exiting;
# CI run 46089759633 once failed "being used by another process", dasio#28):
# the update install retries the copy and succeeds.
$held = Join-Path $bundles "ci-held"
New-AdminOnlyFolder $held
Copy-Item -Force (Join-Path $Bundle "*") $held
[System.IO.File]::AppendAllText((Join-Path $held "dasio.exe"), "  ")
$sums = Get-Content (Join-Path $held "SHA256SUMS") | ForEach-Object {
    $hash, $file = $_ -split "  ", 2
    "$((Get-FileHash (Join-Path $held $file) -Algorithm SHA256).Hash.ToLower())  $file"
}
Set-Content -Path (Join-Path $held "SHA256SUMS") -Value $sums
# The test holds the handle itself and lets go only after the install's own
# retry warning shows: the copy has met the held file, whatever the timing.
$holdLog = Join-Path ([IO.Path]::GetTempPath()) "dasio-held-install.log"
Remove-Item $holdLog -Force -ErrorAction SilentlyContinue
$handle = [System.IO.File]::Open($exe, "Open", "Read", "Read")
try {
    $installJob = Start-Job -ArgumentList (Join-Path $held "install.ps1"), $second, $ip, $cfg2, $holdLog -ScriptBlock {
        param($script, $inst, $addr, $config, $log)
        & $script -Instance $inst -Ip $addr -Config $config -Name "ci-asio-dante-2" -TestClock *> $log
    }
    Wait-Until { try { (Test-Path $holdLog) -and ((Get-Content $holdLog -Raw) -match "copy to .* failed \(try 1") } catch { $false } } 90 "the install's retry warning over the held dasio.exe"
} catch {
    if ($installJob) { Stop-Job $installJob; Remove-Job $installJob -Force }
    $why = $_.Exception.Message
    throw "$why`n$(Get-Content $holdLog -Raw -ErrorAction SilentlyContinue)"
} finally {
    $handle.Dispose()
}
if (-not (Wait-Job $installJob -Timeout 120)) {
    Stop-Job $installJob; Remove-Job $installJob -Force
    throw "the install over the held dasio.exe did not end within 120 s:`n$(Get-Content $holdLog -Raw)"
}
$installLog = Get-Content $holdLog -Raw
Write-Output $installLog
Receive-Job $installJob | Out-Null
Remove-Job $installJob -Force
if ($installLog -notmatch "copy to .* failed \(try") { throw "the install never met the held dasio.exe" }
$heldWant = (Get-FileHash (Join-Path $held "dasio.exe")).Hash
if ((Get-FileHash $exe).Hash -ne $heldWant) { throw "the install did not replace dasio.exe held open" }
if ((Get-Service "dasio-$second").Status -ne "Running") { throw "dasio-$second is not running after the install over a held dasio.exe" }
Write-Output "an install over a dasio.exe held open retries the copy and succeeds"

# Updates back and forth, each instance in turn, as an update of the PC
# runs them: each new binary pauses the other instance, and the device
# managing the address stops while the other is a member. No instance may
# end on its own (1.11.2026, iem-snv: with dstack v0.4.21 every such
# replay ended the member with os error 10054 and the SCM restarted it).
$mark = Get-Date
foreach ($round in 1..3) {
    foreach ($from in $Bundle, $newer) {
        & (Join-Path $from "install.ps1") -Instance $instance -Ip $ip -Config $cfg -Name "ci-asio-dante" -TestClock | Out-Null
        & (Join-Path $from "install.ps1") -Instance $second -Ip $ip -Config $cfg2 -Name "ci-asio-dante-2" -TestClock | Out-Null
    }
}
Start-Sleep -Seconds 5
$exits = @(Get-WinEvent -FilterHashtable @{ LogName = "System"; ProviderName = "Service Control Manager"; StartTime = $mark } -ErrorAction SilentlyContinue |
    Where-Object { $_.Id -in 7024, 7031, 7034 -and $_.Message -match "dasio instance" })
if ($exits.Count -gt 0) {
    $exits | ForEach-Object { Write-Output "$($_.TimeCreated) $($_.Id) $($_.Message)" }
    throw "$($exits.Count) service error exits during the updates"
}
foreach ($n in $instance, $second) {
    if ((Get-Service "dasio-$n").Status -ne "Running") { throw "dasio-$n is not running after the updates" }
}
Write-Output "six updates in turn: no instance ended on its own"
# A DAW holds the installed driver (it keeps it loaded until it quits). An
# update with the DAW open (dasio#357, the keys notebook 24.12.2026: three
# updates, still the driver of the first) puts the new driver in place: the
# DAW goes on with the one it loaded, its next start loads the new one.
function Set-BundleSums([string]$Dir) {
    $sums = Get-Content (Join-Path $Dir "SHA256SUMS") | ForEach-Object {
        $hash, $file = $_ -split "  ", 2
        "$((Get-FileHash (Join-Path $Dir $file) -Algorithm SHA256).Hash.ToLower())  $file"
    }
    Set-Content -Path (Join-Path $Dir "SHA256SUMS") -Value $sums
}
$newest = Join-Path $bundles "ci-newest"
New-AdminOnlyFolder $newest
Copy-Item -Force (Join-Path $newer "*") $newest
foreach ($file in "dasio_driver.dll", "dtray.exe") { [System.IO.File]::AppendAllText((Join-Path $newest $file), " ") }
Set-BundleSums $newest
$binDir = Join-Path $env:ProgramFiles "dasio"
$dll = Join-Path $binDir "dasio_driver.dll"
function Get-AsideDrivers { Get-ChildItem $binDir -Filter "dasio_driver.dll.old-*" }
# The DAW of this test: a process with the installed driver loaded.
$loaded = Join-Path $work2 "driver-loaded.txt"
$holder = Join-Path $work2 "hold-driver.ps1"
Set-Content -Path $holder -Value @'
param([string]$Dll, [string]$Ready)
$ErrorActionPreference = "Stop"
Add-Type -Namespace CI -Name Load -MemberDefinition '[DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern IntPtr LoadLibraryW(string path);'
if ([CI.Load]::LoadLibraryW($Dll) -eq [IntPtr]::Zero) { throw "LoadLibrary: $([Runtime.InteropServices.Marshal]::GetLastWin32Error())" }
Set-Content -Path $Ready -Value "loaded"
Start-Sleep -Seconds 600
'@
$daw = Start-Process powershell.exe -PassThru -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$holder`" -Dll `"$dll`" -Ready `"$loaded`""
# dtray runs in the session, as from a user's logon: an update starts it
# anew from its new file (24.12.2026: it ran on from the file moved aside).
$tray = Start-Process $dtray -PassThru
try {
    Wait-Until { Test-Path $loaded } 60 "the driver loaded in a process"
    Start-Sleep -Seconds 3
    if ($tray.HasExited) { throw "dtray does not stay in this session (exit $($tray.ExitCode))" }
    & (Join-Path $newest "install.ps1") -Instance $second -Ip $ip -Config $cfg2 -Name "ci-asio-dante-2" -TestClock
    if ((Get-FileHash $dll).Hash -ne (Get-FileHash (Join-Path $newest "dasio_driver.dll")).Hash) { throw "an update with the driver loaded left the old driver file (dasio#357)" }
    if ($daw.HasExited) { throw "the update ended the process that has the driver loaded" }
    if (@(Get-AsideDrivers).Count -ne 1) { throw "$(@(Get-AsideDrivers).Count) drivers moved aside, not the loaded one" }
    if (-not $tray.HasExited) { throw "the update left the old dtray running (pid $($tray.Id), dasio#357)" }
    Wait-Until { @(Get-Process dtray -ErrorAction SilentlyContinue).Count -eq 1 } 20 "dtray running again after the update"
    $trayNow = Get-Process dtray
    if ((Get-FileHash $trayNow.Path).Hash -ne (Get-FileHash (Join-Path $newest "dtray.exe")).Hash) { throw "dtray runs from $($trayNow.Path), which is not the update's" }
    if (Get-ChildItem $binDir -Filter "dtray*.old-*") { throw "the update left the dtray it moved aside" }
    if ($trayNow.SessionId -ne $daw.SessionId) { throw "dtray came back in session $($trayNow.SessionId), not $($daw.SessionId)" }
    if (Get-ScheduledTask -TaskName "dasio-dtray-*" -ErrorAction SilentlyContinue) { throw "the update left the task it started dtray with" }
    # A loaded driver of another shared-memory protocol would not find the
    # new service's memory: refused, also when it is one an EARLIER update
    # moved aside, so that the installed file itself is free.
    $other = Join-Path $bundles "ci-protocol"
    New-AdminOnlyFolder $other
    Copy-Item -Force (Join-Path $newest "*") $other
    [System.IO.File]::AppendAllText((Join-Path $other "dasio_driver.dll"), " ")
    $script99 = Join-Path $other "install.ps1"
    $text99 = [System.IO.File]::ReadAllText($script99) -replace '(?m)^\$ShmProtocol = \d+', '$$ShmProtocol = 99'
    if ($text99 -notmatch '(?m)^\$ShmProtocol = 99') { throw "install.ps1's protocol line was not found" }
    [System.IO.File]::WriteAllText($script99, $text99)
    Set-BundleSums $other
    $pid2 = (Get-CimInstance Win32_Service -Filter "Name='dasio-$second'").ProcessId
    $refused = $false
    try { & $script99 -Instance $second -Ip $ip -Config $cfg2 -Name "ci-asio-dante-2" -TestClock } catch { $refused = $_.Exception.Message -match "speaks shared-memory protocol \d+; this service speaks 99"; Write-Output "refused: $($_.Exception.Message)" }
    if (-not $refused) { throw "a new protocol beside a loaded driver was not refused" }
    if ((Get-CimInstance Win32_Service -Filter "Name='dasio-$second'").ProcessId -ne $pid2) { throw "the refused install stopped dasio-$second" }
} finally {
    Stop-Process -Id $daw.Id -Force -ErrorAction SilentlyContinue
    Get-Process dtray -ErrorAction SilentlyContinue | Stop-Process -Force
}
Wait-Until { $daw.HasExited } 15 "the end of the process that had the driver loaded"
# The updates so far brought the same name service: it was left running. One
# that was stopped and disabled runs again after the next update (dasio#361).
if ((Get-CimInstance Win32_Service -Filter "Name='dmdns'").ProcessId -ne $hubPid) { throw "an update started the name service of the same version anew" }
Stop-Service dmdns
Set-Service dmdns -StartupType Disabled
# The DAW has quit: the next update clears the file it held.
& (Join-Path $newest "install.ps1") -Instance $second -Ip $ip -Config $cfg2 -Name "ci-asio-dante-2" -TestClock
if (@(Get-AsideDrivers).Count) { throw "a later update left the old driver nobody runs" }
if (Get-Process dtray -ErrorAction SilentlyContinue) { throw "an update started dtray where none ran" }
$hubNow = Get-Service dmdns
if ($hubNow.Status -ne "Running" -or $hubNow.StartType -ne "Automatic") { throw "an update left the name service $($hubNow.Status), $($hubNow.StartType) (dasio#361)" }
if ((Get-Hub).machine.name -cne $env:COMPUTERNAME.ToLower()) { throw "the name service lost its PC's name" }
$legInstalled = Join-Path $env:ProgramFiles "dasio\dante-leg.ps1"
if ((Get-FileHash $legInstalled).Hash -ne (Get-FileHash (Join-Path $Bundle "dante-leg.ps1")).Hash) { throw "the install did not put dante-leg.ps1 beside dasio.exe (dasio#298)" }
Write-Output "an update with the driver loaded: the new driver in place, the process alive, dtray anew, another protocol refused, the old file gone later"

# An install that fails after it stopped the instance (dasio#28 A37/E20):
# the instance runs again as it was (its binary, config and service
# command), and the failure says so. The installed config held open for
# reading makes the config copy fail, past the stop and the new binary. The
# config names another device: nothing of the new name stays (dasio#290).
$ownExe = (Get-CimInstance Win32_Service -Filter "Name='$service'").PathName
$cmdBefore = $ownExe
$ownExe = [regex]::Match($ownExe, '^"([^"]+)"').Groups[1].Value
$exeBefore = (Get-FileHash $ownExe).Hash
$cfgInstalled = Join-Path $env:ProgramData "dasio\instance-$instance\device.toml"
$cfgBefore = (Get-FileHash $cfgInstalled).Hash
$cfgOther = Join-Path (Split-Path -Parent $cfg) "other-name.toml"
Set-Content -Path $cfgOther -Value ((Get-Content $cfg) | ForEach-Object { if ($_ -match '^name ') { 'name = "dasio-ci-other"' } else { $_ } })
$otherExe = Join-Path $env:ProgramFiles "dasio\dasio-ci-other.exe"
$lock = [System.IO.File]::Open($cfgInstalled, "Open", "Read", "Read")
try {
    $why = $null
    try { & (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Config $cfgOther -Name "ci-asio-dante" -TestClock } catch { $why = $_.Exception.Message }
} finally {
    $lock.Close()
}
if (-not $why) { throw "the install did not fail with its config held" }
if ($why -notmatch "rolled back") { throw "the failed install does not say it rolled back: $why" }
if ((Get-Service -Name $service).Status -ne "Running") { throw "$service is $((Get-Service -Name $service).Status) after a failed install" }
if ((Get-CimInstance Win32_Service -Filter "Name='$service'").PathName -ne $cmdBefore) { throw "$service's command changed in a failed install" }
if ((Get-FileHash $ownExe).Hash -ne $exeBefore) { throw "the instance's binary is not the one it ran before the failed install" }
if ((Get-FileHash $cfgInstalled).Hash -ne $cfgBefore) { throw "the instance's config changed in a failed install" }
Assert-ProgramRule $ownExe 1 "after a failed install"
Assert-ProgramRule $otherExe 0 "after a failed install"
if (Test-Path $otherExe) { throw "a failed install left the new name's binary" }
Write-Output "a failed install: the instance runs again as it was ($why)"

& (Join-Path $newer "uninstall.ps1") -Instance $second -Ip $ip -Name "ci-asio-dante-2"
Wait-Until { -not (Get-Service -Name "dasio-$second" -ErrorAction SilentlyContinue) } 15 "the second service's removal"
if (Test-Path $own2) { throw "uninstall left the second instance's binary" }
Assert-ProgramRule $own2 0 "after the uninstall"
Assert-ProgramRule $ownExe 1 "after the other instance's uninstall"
Assert-ProgramRule $hubExe 1 "after an uninstall, which leaves the name service"
# Another instance is left: the process keeper stays (dasio#185).
if (-not (Get-Process -Name "dasio-keep" -ErrorAction SilentlyContinue)) { throw "the process keeper stopped with an instance still installed" }

# It hears of every start of a process as the SYSTEM task it is (dasio#24).
$keepLog = Join-Path $env:ProgramData "dasio\pc-keep.log"
$watched = @(Select-String -Path $keepLog -Pattern "starts of processes are" | ForEach-Object { $_.Line })
if (-not $watched.Count -or $watched[-1] -notlike "*starts of processes are watched") { throw "the keeper does not watch the starts of processes: $($watched -join '; ')" }

# The running keeper holds the power plan the site profile pins (dasio#348):
# it takes the pin from the profile it finds, and puts the plan back when
# another program switches it.
$plans = "HKLM:\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes"
$site = Join-Path $env:ProgramData "dasio\pc-profile.toml"
if (Test-Path $site) { throw "a site profile is there already: this step would overwrite it" }
$planBefore = (Get-ItemProperty $plans).ActivePowerScheme
$pinned = "da510348-0000-4000-8000-000000000349"
powercfg /duplicatescheme $planBefore $pinned | Out-Null
if ($LASTEXITCODE -ne 0) { throw "powercfg /duplicatescheme: $LASTEXITCODE" }
Set-Content -Path $site -Value @(
    'name = "ci"',
    '[[registry]]',
    "key = 'HKLM\SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes'",
    'name = "ActivePowerScheme"',
    "string = ""$pinned"""
)
Wait-Until { (Get-ItemProperty $plans).ActivePowerScheme -eq $pinned } 20 "the keeper to activate the pinned power plan"
powercfg /setactive $planBefore
if ($LASTEXITCODE -ne 0) { throw "powercfg /setactive: $LASTEXITCODE" }
Wait-Until { (Get-ItemProperty $plans).ActivePowerScheme -eq $pinned } 20 "the keeper to put the pinned power plan back"
# A program the profile gives CPUs to gets them at its start, not at the
# keeper's next pass: its line in the log says how young it was (dasio#24).
Add-Content -Path $site -Value @('[[process]]', 'exe = "ping.exe"', 'affinity = "0x1"')
Wait-Until { Select-String -Path $keepLog -Pattern "process entries:.*ping\.exe" -Quiet } 20 "the keeper to take the ping entry"
# The timed pass can meet one first, in the 0.1 s before Windows tells of its
# start, and says nothing of the start then: up to three.
$told = $false
for ($n = 0; $n -lt 3 -and -not $told; $n++) {
    $pinged = Start-Process ping.exe -ArgumentList "-n 30 127.0.0.1" -PassThru -WindowStyle Hidden
    Wait-Until { (Get-Process -Id $pinged.Id).ProcessorAffinity -eq 1 } 20 "ping's CPUs"
    Start-Sleep -Seconds 1
    $told = [bool](Select-String -Path $keepLog -Pattern "ping\.exe \(pid $($pinged.Id)\) started \d+ ms ago" -Quiet)
    Write-Output (Select-String -Path $keepLog -Pattern "\(pid $($pinged.Id)\)" | ForEach-Object { $_.Line })
    Stop-Process -Id $pinged.Id
}
if (-not $told) { throw "the keeper heard of none of three starts of ping" }
Remove-Item $site
Start-Sleep -Seconds 5
powercfg /setactive $planBefore
powercfg /delete $pinned
Write-Output "the keeper holds the pinned power plan"

# The instance keeps the PC only (`pc_only`, dasio#24): its service runs and
# checks the profile, with no Dante device, no driver entry and nothing for
# dtray to expect.
$cfgPc = Join-Path (Split-Path -Parent $cfg) "pc-only.toml"
Set-Content -Path $cfgPc -Value (@("pc_only = true") + (Get-Content $cfg))
$pcLog = Join-Path $env:ProgramData "dasio\instance-$instance\dasio.log"
& (Join-Path $Bundle "install.ps1") -Instance $instance -Ip $ip -Config $cfgPc -Name "ci-asio-dante" -TestClock
Wait-Until { (Get-Content $pcLog -Tail 40) -match "this instance keeps the PC only" } 15 "the instance that keeps the PC only"
if (Test-Path "HKLM:\SOFTWARE\ASIO\ci-asio-dante") { throw "an instance without a device has a driver entry" }
if (Test-Path $expected) { throw "dtray expects the device of an instance without one" }
if (Test-Path -LiteralPath $record) { throw "an instance without a device left its shape record" }
Wait-Until { ((Get-Content $pcLog -Raw) -split "this instance keeps the PC only")[-1] -match "PC profile" } 90 "its check of the PC profile"
$pcPid = Get-ServicePid
$open = @(Get-NetUDPEndpoint -OwningProcess $pcPid -ErrorAction SilentlyContinue)
if ($open.Count -ne 0) { throw "an instance without a device has $($open.Count) UDP ports open" }
if ((Get-ServicePid) -ne $pcPid) { throw "the instance without a device restarted" }
Write-Output "an instance that keeps the PC only: runs, checks, no device"

cmd /c exit 7
# Per-user values an earlier install left, in the uninstaller's own hive
# and in SYSTEM's: the last uninstall removes both (dasio#211).
Set-ItemProperty -Path $runKey -Name "dtray" -Value $wantRun
Set-ItemProperty -Path $runSystem -Name "dtray" -Value $wantRun
& (Join-Path $Bundle "uninstall.ps1") -Instance $instance -Ip $ip -Name "ci-asio-dante"
if (Get-ItemProperty $runSystem -Name "dtray" -ErrorAction SilentlyContinue) { throw "the last uninstall left SYSTEM's per-user dtray Run value (dasio#211)" }
Wait-Until { -not (Get-Service -Name $service -ErrorAction SilentlyContinue) } 15 "the service's removal"
if (-not (Get-NetIPAddress -IPAddress $ip -ErrorAction SilentlyContinue)) { throw "uninstall removed the runner's own address" }
if (Test-Path "HKLM:\SOFTWARE\ASIO\ci-asio-dante") { throw "the driver's ASIO entry is still there" }
if (Get-ItemProperty "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" -Name "dasio-tray" -ErrorAction SilentlyContinue) { throw "the tray still starts at logon with no instance left" }
if (Test-Path $expected) { throw "uninstall left the expected-device file" }
if (Test-Path -LiteralPath $record) { throw "uninstall left the shape record: a reused instance number would show a DAW this device's shape (dasio#269)" }
if (Get-ItemProperty $runKey -Name "dtray" -ErrorAction SilentlyContinue) { throw "dtray still starts at logon with no instance left" }
if (Get-ItemProperty $runAll -Name "dtray" -ErrorAction SilentlyContinue) { throw "dtray still starts at every logon with no instance left (dasio#211)" }
# The last instance gone: no process keeper (dasio#185).
if (Get-ScheduledTask -TaskName "dasio-pc-keep" -ErrorAction SilentlyContinue) { throw "the process keeper's task is still there with no instance left" }
if (Get-Process -Name "dasio-keep" -ErrorAction SilentlyContinue) { throw "the process keeper still runs with no instance left" }
if (Test-Path (Join-Path $env:ProgramFiles "dasio\dasio-keep.exe")) { throw "uninstall left dasio-keep.exe" }
# The shared name service stays: other dstack apps of the PC use it.
if ((Get-Service dmdns).Status -ne "Running") { throw "the last uninstall took the shared name service away (dasio#361)" }
& $hubExe service uninstall
if ($LASTEXITCODE -ne 0) { throw "dmdns service uninstall: $LASTEXITCODE" }
Get-Content (Join-Path $env:ProgramData "dasio\instance-$instance\dasio.log") | Select-Object -Last 15
Write-Output "service test passed"
