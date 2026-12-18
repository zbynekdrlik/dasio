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

# One NIC's driver INF, read up to 5 times 2 s apart: a read can fail, or
# come back empty, while the adapter restarts. Throws the last error.
function Read-NicInf([string]$PnpId) {
    for ($try = 1; ; $try++) {
        try {
            $inf = (Get-PnpDeviceProperty -InstanceId $PnpId -KeyName DEVPKEY_Device_DriverInfPath).Data
            if (-not $inf) { throw "no driver INF read for $PnpId" }
            return $inf
        } catch {
            if ($try -ge 5) { throw }
            Start-Sleep -Seconds 2
        }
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

# The third-party driver packages in the store now, by published name
# (oemNN.inf): read before the install, so the rollback deletes only a
# package the install staged.
function Get-NicStaged {
    @(Get-WindowsDriver -Online | ForEach-Object { "$($_.Driver)" })
}

# The published names (oemNN.inf) of the third-party packages whose INF
# has the file name $PackageInf and that are not among $Staged (the store
# read before the install): what the rollback deletes with no NIC moved.
function Get-NicStagedOf([string[]]$Staged, [string]$PackageInf) {
    @(Get-WindowsDriver -Online | Where-Object { "$($_.Driver)" -like "oem*.inf" -and $Staged -notcontains "$($_.Driver)" -and [IO.Path]::GetFileName("$($_.OriginalFileName)") -eq $PackageInf } | ForEach-Object { "$($_.Driver)" })
}

# The driver store's own copy of the package Windows published as $Inf
# (oemNN.inf, or an inbox INF's name): the INF folder holds only the
# published INF, without the package's files, so a forced install from
# there may fail. Of several copies (an inbox INF serviced twice) the one
# whose INF equals the published one (Windows publishes the active copy).
# Throws unless exactly one copy is found.
function Resolve-NicInf([string]$Inf) {
    $all = if ($Inf -like "oem*.inf") { @(Get-WindowsDriver -Online) } else { @(Get-WindowsDriver -Online -All) }
    $found = @($all | Where-Object { $_.Driver -eq $Inf -and $_.OriginalFileName -and (Test-Path -LiteralPath $_.OriginalFileName) } | ForEach-Object { "$($_.OriginalFileName)" } | Sort-Object -Unique)
    if ($found.Count -gt 1) {
        $published = (Get-FileHash -LiteralPath (Join-Path $env:windir "INF\$Inf")).Hash
        $found = @($found | Where-Object { (Get-FileHash -LiteralPath $_).Hash -eq $published })
    }
    if ($found.Count -ne 1) { throw "the driver store holds $($found.Count) packages published as $Inf ($($found -join ', '))" }
    $found[0]
}

# The forced install of the package published as $Inf on every present
# device with $HardwareId, from its driver store copy (Initialize-NicRollback
# first). Also for a forced swap by hand: dot-source this file, then
# Initialize-NicRollback <an admin-only folder>, then Invoke-NicForce.
# Returns the Win32 error (0 = done), the INF used and whether Windows
# wants a reboot to finish it.
function Invoke-NicForce([string]$HardwareId, [string]$Inf) {
    $storeInf = Resolve-NicInf $Inf
    $err = [DasioNewDev]::Force($HardwareId, $storeInf)
    [pscustomobject]@{ Error = $err; Inf = $storeInf; Reboot = ($err -eq 0 -and [DasioNewDev]::RebootRequired) }
}

# Why forcing $Was's recorded INF by its hardware ID would move a device
# the snapshot $Before did not record on that INF (the forced install takes
# every present device with the ID; compatible IDs are counted too, to be
# safe), or "" when it would not. The NIC itself not among those devices
# (gone, or their IDs not read) blocks it too.
function Get-NicForceBlock($Before, $Was) {
    $recorded = @{}
    foreach ($nic in $Before.Values) { $recorded[$nic.PnpId] = $nic }
    $itself = $false
    foreach ($dev in @(Get-PnpDevice -PresentOnly | Where-Object { @($_.HardwareID) + @($_.CompatibleID) -contains $Was.HardwareId })) {
        if ($dev.InstanceId -eq $Was.PnpId) { $itself = $true }
        $nic = $recorded[$dev.InstanceId]
        if (-not $nic) { return "forcing $($Was.Inf) by $($Was.HardwareId) would also move $($dev.InstanceId), which was not recorded" }
        if ($nic.Inf -ne $Was.Inf) { return "forcing $($Was.Inf) by $($Was.HardwareId) would also move '$($nic.Name)', which ran $($nic.Inf)" }
    }
    if (-not $itself) { return "'$($Was.Name)' ($($Was.PnpId)) is not among the present devices with $($Was.HardwareId)" }
    ""
}

# The rollback, each NIC of $Before on its own (a read that keeps failing
# is named and the next NIC still rolled back). A NIC on another driver INF
# now is forced back onto its recorded one, only when every device the
# force moves was recorded on that INF. When it cannot be forced, the
# package it runs now leaves the store and its devices (pnputil
# /delete-driver <new oem> /uninstall /force, Windows then puts the next
# best driver back), only when no recorded NIC ran that package before the
# install and the install staged it (else a device that is no recorded NIC
# may have run it). Else no automatic step: the operator's dead-man rolls
# back. A package the install staged ($Staged: Get-NicStaged before it;
# not given = every package counts as staged before) leaves the store at
# the end (pnputil /delete-driver without /uninstall, which refuses while
# any device runs it), else Windows would rank it higher again: the one a
# force replaced, and, also with no NIC moved, every package of the
# install's INF ($PackageInf, its file name; not given = none) that was
# not in the store before. Then it waits up to 60 s for the PC as $Before found it. Returns one
# text: what it did and whether the PC is back as before. It never throws:
# a rollback error is part of that text.
function Undo-NicDriver($Before, [string]$Alias, [string]$Address, [string[]]$Staged, [string]$PackageInf) {
    $done = @()
    $notDone = @()
    $unstage = @()
    $deleted = @()
    $left = @()
    try {
        foreach ($guid in @($Before.Keys | Sort-Object)) {
            $was = $Before[$guid]
            try {
                $inf = Read-NicInf $was.PnpId
                # An earlier force or delete may have put this one back already.
                if ($inf -eq $was.Inf) { continue }
                $block = Get-NicForceBlock $Before $was
                if (-not $block) {
                    # A package not found in the store cannot be forced: the delete below may still run.
                    try {
                        $forced = Invoke-NicForce $was.HardwareId $was.Inf
                        if ($forced.Error -eq 0) {
                            $reboot = if ($forced.Reboot) { " (Windows wants a reboot to finish it)" } else { "" }
                            $done += "'$($was.Name)' forced from $inf back to $($was.Inf) ($($forced.Inf))$reboot"
                            if ($null -ne $Staged -and $Staged -notcontains $inf -and $inf -like "oem*.inf") { $unstage += $inf }
                            continue
                        }
                        $block = "forcing $($was.Inf) from $($forced.Inf) failed (0x$('{0:X8}' -f $forced.Error))"
                    } catch {
                        $block = "forcing $($was.Inf) failed: $($_.Exception.Message)"
                    }
                }
                $ranIt = @($Before.Values | Where-Object { $_.Inf -eq $inf } | ForEach-Object { "'$($_.Name)'" })
                if ($inf -notlike "oem*.inf") {
                    $notDone += "'$($was.Name)': $block; $inf is no driver store package to delete"
                } elseif ($ranIt.Count) {
                    $notDone += "'$($was.Name)': $block; $($ranIt -join ', ') ran $inf before the install, so deleting it would strip that NIC too"
                } elseif ($null -eq $Staged -or $Staged -contains $inf) {
                    $notDone += "'$($was.Name)': $block; $inf was in the driver store before the install, so deleting it could strip a device that ran it"
                } else {
                    & pnputil.exe /delete-driver $inf /uninstall /force | ForEach-Object { Write-Host $_ }
                    $exit = $LASTEXITCODE
                    # 3010: deleted, Windows wants a reboot to finish it.
                    if ($exit -eq 0 -or $exit -eq 3010) { $done += "'$($was.Name)': $block; pnputil /delete-driver $inf /uninstall /force exit $exit" } else { $notDone += "'$($was.Name)': $block; pnputil /delete-driver $inf /uninstall /force exit ${exit}: $inf is still in the driver store" }
                    # Tried once: a failure is named above, the sweep below does not try again.
                    $deleted += $inf
                }
            } catch {
                $notDone += "'$($was.Name)': $($_.Exception.Message)"
            }
        }
        # Every package of the install's own INF ($PackageInf, its file
        # name) that was not in the store before leaves it, also when no NIC
        # moved (pnputil 259 or a failure, a lost binding or address): a
        # rescan or reboot could pick it up later. A package of another INF
        # that Windows staged meanwhile stays. pnputil refuses while a
        # device still runs one, which is then named below.
        if ($null -ne $Staged -and $PackageInf) {
            try {
                $mine = @(Get-NicStagedOf $Staged $PackageInf)
                Write-Host "the rollback: packages of $PackageInf staged by this install: $(if ($mine.Count) { $mine -join ', ' } else { 'none' })"
                foreach ($oem in $mine) { $unstage += $oem }
            } catch {
                $notDone += "reading the driver store for packages this install staged failed: $($_.Exception.Message)"
            }
        }
        foreach ($oem in @($unstage | Sort-Object -Unique | Where-Object { $deleted -notcontains $_ })) {
            & pnputil.exe /delete-driver $oem | ForEach-Object { Write-Host $_ }
            $exit = $LASTEXITCODE
            if ($exit -eq 0 -or $exit -eq 3010) {
                $done += "pnputil /delete-driver $oem (staged by this install) exit $exit"
            } else {
                $notDone += "$oem (staged by this install) is still in the driver store: pnputil /delete-driver $oem exit $exit"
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
    $parts = @()
    if ($done.Count) { $parts += "rolled back by itself ($($done -join '; '))" }
    if ($notDone.Count) { $parts += "not rolled back automatically: $($notDone -join '; '); the dead-man rolls back" }
    if (-not $parts.Count) { $parts = @("nothing to roll back (no NIC's driver changed)") }
    $what = $parts -join "; "
    if ($left.Count) { return "$what, NOT back as before: $($left -join '; ')" }
    "$what, back as before"
}
