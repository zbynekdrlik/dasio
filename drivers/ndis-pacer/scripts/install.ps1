# dasio NDIS send pacer: install the filter and bind it to the Dante NIC only.
# Run as administrator from the unpacked package (dasiopacer.sys/.inf/.cat
# and the WDK test certificate .cer):
#   .\install.ps1 -Adapter <the Dante NIC's name, e.g. Ethernet>
# Needs test signing on (bcdedit /set testsigning on, then a reboot); the
# script checks it and changes nothing when it is off.
#   -RxdCpu <n>: deferred receive on, its DPC on CPU n, kept across reboots
#   (the service's Parameters: RxdEnable, RxdCpu); -RxdCpu -1 turns it off.
#   The DPC that sends other traffic runs on CPU n too (on 0 without one).
#   -TxMaxOut <n>: media TX's bound on frames out at the miniport, 1..4095,
#   kept across reboots (Parameters TxMaxOut; never every slot: the filter
#   reads a missing, 0, 4096 or larger value as 200). The default 200 is the FOH
#   PC's measured value (dasio#1): with every slot (4096) out, Realtek
#   10.79 failed frames with NDIS_STATUS_RESOURCES once ~448 were out; at
#   200 it failed none.
#   -NicThreadPriority <n>: the card's own threads run at priority n, 16..23
#   (Parameters NicThreadPriority, kept across reboots); 0 leaves them alone.
#   Only for a NetAdapterCx card, any other is refused. The filter reads it
#   at its load, so it is stopped and started here: end dasio and every
#   Dante app on this PC first.
param(
    [Parameter(Mandatory)][string]$Adapter,
    [ValidateRange(-2, 1023)][int]$RxdCpu = -2,
    [ValidateRange(1, 4095)][int]$TxMaxOut = 200,
    [ValidateSet(-1, 0, 16, 17, 18, 19, 20, 21, 22, 23)][int]$NicThreadPriority = -1
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$component = "dasio_pacer"

if (-not ((bcdedit /enum "{current}") -match "testsigning\s+Yes")) {
    throw "test signing is off on this PC (bcdedit /set testsigning on, then reboot); nothing changed"
}
$nic = Get-NetAdapter -Name $Adapter
foreach ($f in "dasiopacer.sys", "dasiopacer.inf", "dasiopacer.cat") {
    if (-not (Test-Path (Join-Path $here $f))) { throw "the package lacks $f; nothing changed" }
}

$params = "HKLM:\SYSTEM\CurrentControlSet\Services\dasiopacer\Parameters"
# A value from an earlier install stays in force when none is given now.
$nicThreads = $NicThreadPriority
if ($nicThreads -lt 0 -and (Test-Path $params)) { $nicThreads = [int](Get-ItemProperty $params).NicThreadPriority }
if ($nicThreads -gt 0) {
    # A NetAdapterCx driver names that library in its file (UTF-16).
    $nicSvc = (Get-PnpDeviceProperty -InstanceId $nic.PnPDeviceID -KeyName DEVPKEY_Device_Service).Data
    $image = (Get-ItemProperty "HKLM:\SYSTEM\CurrentControlSet\Services\$nicSvc").ImagePath -replace "^\\\?\?\\", "" -replace "^\\SystemRoot\\", "" -replace "^%SystemRoot%\\", ""
    if (-not [IO.Path]::IsPathRooted($image)) { $image = Join-Path $env:SystemRoot $image }
    if (-not [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes($image)).Contains("NetAdapterCx")) {
        throw "$Adapter's driver $nicSvc is no NetAdapterCx driver: NicThreadPriority $nicThreads is not for it (-NicThreadPriority 0 turns it off); nothing changed"
    }
}
if ($NicThreadPriority -ge 0) {
    # The driver is stopped and started below, which waits for whoever has
    # it open: a stop that hangs keeps dasio from starting.
    $open = @(Get-Service dasio-* | Where-Object { $_.Status -ne "Stopped" })
    if ($open.Count) { throw "stop $($open.Name -join ', ') first (-NicThreadPriority restarts the filter's driver); nothing changed" }
}

# The WDK's test certificate signs the package: trust it on this PC.
Get-ChildItem $here -Filter *.cer | ForEach-Object {
    Import-Certificate -FilePath $_.FullName -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
    Import-Certificate -FilePath $_.FullName -CertStoreLocation Cert:\LocalMachine\TrustedPublisher | Out-Null
    Write-Output "trusted test certificate $($_.Name)"
}

& netcfg.exe -v -l (Join-Path $here "dasiopacer.inf") -c s -i $component
if ($LASTEXITCODE -ne 0) { throw "netcfg install failed ($LASTEXITCODE)" }

# Bound to the Dante NIC only.
Get-NetAdapterBinding -ComponentID $component -AllBindings | ForEach-Object {
    if ($_.Name -eq $nic.Name) {
        Enable-NetAdapterBinding -Name $_.Name -ComponentID $component
    } else {
        Disable-NetAdapterBinding -Name $_.Name -ComponentID $component
    }
}
Get-NetAdapterBinding -ComponentID $component -AllBindings | Select-Object Name, Enabled | Format-Table -AutoSize | Out-String | Write-Output
$svc = Get-Service dasiopacer
Write-Output "dasiopacer service: $($svc.Status); bound to $($nic.Name)"

# The service's Parameters, read when the driver loads. New-Item -Force
# would replace an existing key and drop its values.
if (-not (Test-Path $params)) { New-Item -Path $params | Out-Null }

# Deferred receive: kept in the service's Parameters (read when the driver
# loads) and applied now.
if ($RxdCpu -ne -2) {
    $on = if ($RxdCpu -ge 0) { 1 } else { 0 }
    New-ItemProperty -Path $params -Name RxdEnable -Value $on -PropertyType DWord -Force | Out-Null
    New-ItemProperty -Path $params -Name RxdCpu -Value ([int32]$RxdCpu) -PropertyType DWord -Force | Out-Null
    & (Join-Path $here "rxd.ps1") $(if ($on) { "on" } else { "off" }) -Cpu $RxdCpu
}

# Media TX's bound: kept in the service's Parameters (read when the driver
# loads, which was before this write) and applied now.
New-ItemProperty -Path $params -Name TxMaxOut -Value ([int32]$TxMaxOut) -PropertyType DWord -Force | Out-Null
& (Join-Path $here "ktx.ps1") txset -MaxOut $TxMaxOut

# The card's own threads: read only when the driver loads.
if ($NicThreadPriority -ge 0) {
    New-ItemProperty -Path $params -Name NicThreadPriority -Value $NicThreadPriority -PropertyType DWord -Force | Out-Null
    & sc.exe stop dasiopacer | Out-Null
    $until = (Get-Date).AddSeconds(10)
    while ((Get-Service dasiopacer).Status -ne "Stopped") {
        if ((Get-Date) -gt $until) { throw "dasiopacer is stopping but some app still has it open, and dasio cannot start until it is back: end every Dante app (dlisten, dsend), wait until 'sc.exe query dasiopacer' says STOPPED, then 'sc.exe start dasiopacer'" }
        Start-Sleep -Milliseconds 100
    }
    & sc.exe start dasiopacer | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "sc.exe start dasiopacer failed ($LASTEXITCODE)" }
    # The filter attaches to the adapter a moment after its start.
    do {
        Start-Sleep -Milliseconds 100
        $read = @(& (Join-Path $here "rxd.ps1") status)
    } while (-not $read.Count -and (Get-Date) -lt $until.AddSeconds(10))
    if (-not $read.Count -or @($read | Where-Object { $_.NicThreadWanted -ne $NicThreadPriority }).Count) {
        throw "the filter does not report NicThreadPriority $NicThreadPriority after its start"
    }
    Write-Output "the card's own threads: priority $NicThreadPriority (0 = left alone)"
}
