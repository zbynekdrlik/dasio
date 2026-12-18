# The guard of install.ps1's NIC driver step (dasio#298, PR #314 review):
# what the step must leave as it found it, read before pnputil and after it,
# and the step's own rollback. install.ps1 dot-sources it from the bundle
# (under its $ErrorActionPreference = "Stop"); ci-service-test.ps1 runs the
# same functions on the runner, since install.ps1's real-PC steps never run
# on CI. Functions only: dot-sourcing it changes nothing.

# Every physical NIC (pnputil gives the driver to every device its INF
# matches, so a second Realtek NIC is read too), by its InterfaceGuid: its
# name, its link, its PnP device, its first hardware ID, the INF its driver
# came from and the ComponentIDs of its enabled bindings (ms_tcpip,
# rtk_vlanpt, dasio_pacer).
function Get-NicState {
    $enabled = @(Get-NetAdapterBinding | Where-Object { $_.Enabled })
    $state = @{}
    foreach ($nic in @(Get-NetAdapter -Physical)) {
        $ids = @((Get-PnpDeviceProperty -InstanceId $nic.PnPDeviceID -KeyName DEVPKEY_Device_HardwareIds).Data)
        $state[$nic.InterfaceGuid] = [pscustomobject]@{
            Name       = $nic.Name
            Up         = "$($nic.Status)" -eq "Up"
            PnpId      = $nic.PnPDeviceID
            HardwareId = $ids[0]
            Inf        = (Get-PnpDeviceProperty -InstanceId $nic.PnPDeviceID -KeyName DEVPKEY_Device_DriverInfPath).Data
            Bindings   = @($enabled | Where-Object { $_.Name -ceq $nic.Name } | ForEach-Object { $_.ComponentID } | Sort-Object -Unique)
        }
    }
    $state
}

# What the PC lost against $Before (a Get-NicState), one line each: a NIC
# gone, a NIC that was up and is not, a binding that was enabled and is not,
# and the Dante interface ($Alias, its exact name) without its IPv4 address
# $Address in state Preferred.
function Get-NicMiss($Before, $After, [string]$Alias, [string]$Address) {
    foreach ($guid in @($Before.Keys | Sort-Object)) {
        $was = $Before[$guid]
        $now = $After[$guid]
        if (-not $now) {
            "'$($was.Name)' ($guid) is gone"
            continue
        }
        if ($was.Up -and -not $now.Up) { "'$($now.Name)' is not up" }
        $lost = @($was.Bindings | Where-Object { $now.Bindings -notcontains $_ })
        if ($lost.Count) { "'$($now.Name)' no longer has $($lost -join ', ') bound" }
    }
    $held = @(Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object {
            $_.InterfaceAlias -ceq $Alias -and $_.IPAddress -eq $Address -and "$($_.AddressState)" -eq "Preferred"
        })
    if (-not $held.Count) { "'$Alias' does not hold $Address" }
}

# How the Dante interface ($Alias, its exact name) got its IPv4 address
# $Address (PrefixOrigin: Dhcp, Manual, ...), "" when it does not hold it. A
# Realtek VLAN adapter takes a new MAC at each restart of its NIC
# (pc-operations.md), so a lease there would not come back.
function Get-NicOrigin([string]$Alias, [string]$Address) {
    $held = @(Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object {
            $_.InterfaceAlias -ceq $Alias -and $_.IPAddress -eq $Address
        })
    if ($held.Count) { "$($held[0].PrefixOrigin)" } else { "" }
}

# One line per NIC of a Get-NicState, for the install's log: what the
# rollback would put back, readable even when install.ps1 dies midway.
function Format-NicState($State) {
    foreach ($guid in @($State.Keys | Sort-Object)) {
        $nic = $State[$guid]
        "'$($nic.Name)' ($guid): up $($nic.Up), INF $($nic.Inf), hardware ID $($nic.HardwareId), bindings $($nic.Bindings -join ', ')"
    }
}

# The NICs of $Before that run another driver INF now, read through PnP (so
# a NIC whose adapter is gone counts too): each as its record and its INF now.
function Get-NicMoved($Before) {
    foreach ($guid in @($Before.Keys | Sort-Object)) {
        $was = $Before[$guid]
        $inf = (Get-PnpDeviceProperty -InstanceId $was.PnpId -KeyName DEVPKEY_Device_DriverInfPath).Data
        if ($inf -ne $was.Inf) { [pscustomobject]@{ Was = $was; Inf = $inf } }
    }
}

# Polls every 2 s, up to $Seconds, until nothing of $Before is missing and
# $Ready, when given, holds: a restarted adapter's bindings come back a
# moment after its driver. A read that fails while an adapter restarts is
# that poll's miss, and the wait goes on. Returns what is still missing.
function Wait-NicKept($Before, [string]$Alias, [string]$Address, [scriptblock]$Ready, [int]$Seconds = 60) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    do {
        Start-Sleep -Seconds 2
        try {
            $miss = @(Get-NicMiss $Before (Get-NicState) $Alias $Address)
            $kept = $miss.Count -eq 0 -and (-not $Ready -or (& $Ready))
        } catch {
            $miss = @("reading the NICs failed: $($_.Exception.Message)")
            $kept = $false
        }
    } while (-not $kept -and (Get-Date) -lt $deadline)
    $miss
}

# The rollback's forced install, compiled before anything changes: newdev.dll
# UpdateDriverForPlugAndPlayDevicesW with INSTALLFLAG_FORCE (the swap recipe,
# pc-profile.md) and INSTALLFLAG_NONINTERACTIVE: run as SYSTEM, a dialog
# nobody sees would hold the rollback, so it fails instead (and the package
# is deleted). Add-Type compiles into TEMP and loads the DLL from there,
# so TEMP and TMP point at $Temp meanwhile, a folder only administrators may
# change (pc-operations.md).
function Initialize-NicRollback([string]$Temp) {
    if ("DasioNewDev" -as [type]) { return }
    New-Item -ItemType Directory -Force $Temp | Out-Null
    $oldTemp = $env:TEMP
    $oldTmp = $env:TMP
    $env:TEMP = $Temp
    $env:TMP = $Temp
    try {
        Add-Type -TypeDefinition @'
    using System;
    using System.Runtime.InteropServices;
    public static class DasioNewDev {
        [DllImport("newdev.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        [return: MarshalAs(UnmanagedType.Bool)]
        static extern bool UpdateDriverForPlugAndPlayDevicesW(IntPtr hwndParent, string hardwareId, string fullInfPath, uint installFlags, [MarshalAs(UnmanagedType.Bool)] out bool rebootRequired);
        // Whether the last Force that worked needs a reboot to finish.
        public static bool RebootRequired;
        // The INF's driver on every present device with the hardware ID, also
        // one Windows ranks lower, with no dialog (INSTALLFLAG_FORCE 1 |
        // INSTALLFLAG_NONINTERACTIVE 4): 0, else the Win32 error
        // (ERROR_NO_SUCH_DEVINST 0xE000020B: no device has the ID).
        public static int Force(string hardwareId, string fullInfPath) {
            bool reboot;
            if (UpdateDriverForPlugAndPlayDevicesW(IntPtr.Zero, hardwareId, fullInfPath, 5, out reboot)) {
                RebootRequired = reboot;
                return 0;
            }
            return Marshal.GetLastWin32Error();
        }
    }
'@
    } finally {
        $env:TEMP = $oldTemp
        $env:TMP = $oldTmp
    }
}

# The rollback: each NIC of $Before that runs another driver INF now is
# forced back onto its recorded one; when that fails, the package it runs now
# leaves the driver store and its devices (pnputil /delete-driver <new oem>
# /uninstall /force), so Windows puts the next best driver, the old one,
# back. Then it waits up to 60 s for the PC as $Before found it. Returns one
# text: what it did and whether the PC is back as before. It never throws:
# a rollback error is part of that text.
function Undo-NicDriver($Before, [string]$Alias, [string]$Address) {
    $done = @()
    $left = @()
    try {
        foreach ($moved in @(Get-NicMoved $Before)) {
            $was = $moved.Was
            # An earlier force or delete may have put this one back already.
            $inf = (Get-PnpDeviceProperty -InstanceId $was.PnpId -KeyName DEVPKEY_Device_DriverInfPath).Data
            if ($inf -eq $was.Inf) { continue }
            $err = [DasioNewDev]::Force($was.HardwareId, (Join-Path $env:windir "INF\$($was.Inf)"))
            if ($err -eq 0) {
                $reboot = if ([DasioNewDev]::RebootRequired) { " (Windows wants a reboot to finish it)" } else { "" }
                $done += "'$($was.Name)' forced from $inf back to $($was.Inf)$reboot"
                continue
            }
            $failed = "forcing $($was.Inf) on '$($was.Name)' failed (0x$('{0:X8}' -f $err))"
            if ($inf -like "oem*.inf") {
                & pnputil.exe /delete-driver $inf /uninstall /force | ForEach-Object { Write-Host $_ }
                $done += "$failed; pnputil /delete-driver $inf /uninstall /force exit $LASTEXITCODE"
            } else {
                $done += "$failed; $inf is no driver store package to delete"
            }
        }
        $deadline = (Get-Date).AddSeconds(60)
        do {
            Start-Sleep -Seconds 2
            # A read that fails while an adapter restarts is that poll's
            # miss, and the wait goes on.
            try {
                $left = @(Get-NicMoved $Before | ForEach-Object { "'$($_.Was.Name)' runs $($_.Inf), not $($_.Was.Inf)" })
                $left += @(Get-NicMiss $Before (Get-NicState) $Alias $Address)
            } catch {
                $left = @("reading the NICs failed: $($_.Exception.Message)")
            }
        } while ($left.Count -and (Get-Date) -lt $deadline)
    } catch {
        return "the rollback failed: $($_.Exception.Message) (done before it: $($done -join '; '))"
    }
    $what = if ($done.Count) { "rolled back by itself ($($done -join '; '))" } else { "nothing to roll back (no NIC's driver changed)" }
    if ($left.Count) { return "$what, NOT back as before: $($left -join '; ')" }
    "$what, back as before"
}
