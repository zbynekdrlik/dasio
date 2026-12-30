"""Text guards on install.ps1 (dasio#28): an exe copy into Program Files survives a short hold, and a stopped service's process is waited for."""
import re
import unittest
from pathlib import Path

CI_TEST = (Path(__file__).parent / "ci-service-test.ps1").read_text(encoding="utf-8")

INSTALL = (Path(__file__).parent / "install.ps1").read_text(encoding="utf-8")
LINES = [l for l in INSTALL.replace("\r\n", "\n").replace("`\n", " ").splitlines() if not l.lstrip().startswith("#")]
CODE = "\n".join(LINES)

# Copies that stay bare: the rollback copies read the old binary and config into the rollback folder
# (nothing is held there), and the config copy reads the caller's own file.
BARE_COPY_TARGETS = (r'\(Join-Path \$rollback "instance\.exe"\)', r'\(Join-Path \$rollback "device\.toml"\)', r"\$cfg -Force")


def body(name):
    m = re.search(rf"function {name}\b.*?\n}}\n", CODE, re.S)
    assert m, f"{name} is missing"
    return m.group(0)


class InstallCopies(unittest.TestCase):
    def test_retry_is_bounded_logged_fails_loudly_and_retries_only_io(self):
        b = body("Invoke-FileRetry")
        self.assertRegex(b, r"-ge \d+")
        self.assertIn("Write-Warning", b)
        self.assertIn("IOException", b)
        self.assertIn("UnauthorizedAccessException", b)
        self.assertRegex(b, r"if \(-not \$held\) \{ throw \}")  # anything else fails at once
        # Only a sharing or lock violation is a held file: 32 and 33 of the low HResult word.
        self.assertRegex(b, r"HResult -band 0xFFFF")
        self.assertRegex(b, r"-in 32, ?33|-eq 32 -or .* -eq 33")
        self.assertRegex(b, r'throw "\$What failed 10 times')

    def test_every_other_copy_item_is_a_listed_bare_one(self):
        inside = body("Copy-FileRetry")
        for line in LINES:
            if "Copy-Item" in line and line.strip() not in inside:
                self.assertTrue(
                    any(re.search(t, line) for t in BARE_COPY_TARGETS),
                    f"a copy outside Copy-FileRetry: {line.strip()}",
                )

    def test_the_known_targets_go_through_the_retry(self):
        for needle in (r"Copy-FileRetry .*\$bin\b", r"Copy-FileRetry .*\$instExe", r"Copy-FileRetry \$Saved \$Path", r"Copy-FileRetry .*\$keepExe", r"Copy-FileRetry \$From \$To"):
            self.assertRegex(CODE, needle)


class InstallHub(unittest.TestCase):
    """dstack's shared name service (dasio#361)."""

    def test_it_comes_after_the_baseline_and_before_the_instance_s_stop(self):
        step = CODE.index("\nInstall-Hub\n")
        self.assertGreater(step, CODE.index("the baseline step: dasio pc-profile apply left must-have items"))
        self.assertLess(step, CODE.index("Stop-Service -Name $service"))

    def test_a_newer_one_is_never_replaced_and_a_failure_ends_the_install(self):
        b = body("Install-Hub")
        self.assertRegex(b, r"\$have -ge \$ours")
        self.assertRegex(b, r'"--machine"')
        self.assertIn("the instance was not touched", b)

    def test_one_that_stands_still_is_installed_again_never_only_started(self):
        # A disabled service cannot be started, and a half-made one has no
        # restart actions: dmdns's own install repairs both.
        self.assertNotIn("Start-Service", body("Install-Hub"))

    def test_its_words_on_stderr_and_a_damaged_exe_do_not_end_the_install(self):
        b = body("Install-Hub")
        self.assertLess(b.index('$ErrorActionPreference = "Continue"'), b.index("2>&1"))
        self.assertIn("catch", body("Get-HubVersion"))

    def test_a_bundle_without_it_is_refused_before_anything_changes(self):
        i = CODE.index('$summed -notcontains "dmdns.exe"')
        self.assertLess(i, CODE.index('. (Join-Path $here "nic-driver-guard.ps1")'))


class InstallStops(unittest.TestCase):
    def stops(self):
        return [i for i, l in enumerate(LINES) if "Stop-Service" in l]

    def test_each_stop_is_preceded_by_a_process_read_and_followed_by_its_wait(self):
        stops = self.stops()
        self.assertGreaterEqual(len(stops), 2)
        for i in stops:
            self.assertTrue(any("Get-ServiceProcessInfo" in l for l in LINES[max(0, i - 4) : i]), f"no process read before: {LINES[i].strip()}")
            self.assertTrue(any("Wait-ServiceProcessExit" in l for l in LINES[i + 1 : i + 4]), f"no process wait after: {LINES[i].strip()}")

    def test_each_stop_is_inside_a_try_that_brings_the_service_back(self):
        # The instance's stop: a catch that starts it again. The paused ones: the `finally` over `$stopped`.
        first = self.stops()[0]
        self.assertTrue(any(l.strip() == "try {" for l in LINES[first - 4 : first]), "the instance's stop is outside a try")
        after = "\n".join(LINES[first : first + 14])
        catch = re.search(r"\} catch \{(.*?)\n    \}\n", after, re.S)
        self.assertIsNotNone(catch, "the instance's stop has no catch")
        self.assertIn("Start-Service -Name $service", catch.group(1))
        second = self.stops()[1]
        self.assertTrue(any(l.strip() == "try {" for l in LINES[:second][-8:]), "the paused instances' stop is outside a try")
        self.assertRegex(CODE, r"\$stopped \+= \$s\s*\n\s*Stop-Service -Name \$s\.Name")
        fin = re.search(r"\} finally \{\s*\n\s*\$restartFailures = @\(\)\s*\n\s*foreach \(\$s in \$stopped\) \{(.*?)\n    \}\n(.*?)\n\}\n", CODE, re.S)
        self.assertIsNotNone(fin, "no finally over $stopped")
        loop, tail = fin.groups()
        # Each restart has its own try/catch; failures are collected and ONE message is thrown, original error kept.
        self.assertIn("try {", loop)
        self.assertIn("catch {", loop)
        self.assertIn("throw", tail)
        self.assertRegex(CODE, r"catch \{\s*\n\s*\$copyFailure = \$_\.Exception\.Message\s*\n\s*throw")
        self.assertIn("$copyFailure", tail)

    def test_process_wait_is_bounded_names_the_pid_and_checks_the_start_time(self):
        b = body("Wait-ServiceProcessExit")
        self.assertIn("AddSeconds(15)", b)
        self.assertIn("StartTime", b)
        self.assertIn("throw", b)
        info = body("Get-ServiceProcessInfo")
        self.assertIn("StartTime", info)
        self.assertIn("Write-Warning", info)  # an unreadable start time is logged: the wait is by id only


class CiHeldCase(unittest.TestCase):
    def test_the_install_job_wait_is_bounded_and_the_job_is_stopped(self):
        self.assertRegex(CI_TEST, r"Wait-Job \$installJob -Timeout \d+")
        self.assertIn("Stop-Job $installJob", CI_TEST)
        # stopped also when the early wait throws: the catch around it holds the stop
        early = CI_TEST[CI_TEST.index("$installJob = Start-Job") :]
        catch = re.search(r"\} catch \{(.*?)\} finally", early, re.S)
        self.assertIsNotNone(catch)
        self.assertIn("Stop-Job $installJob", catch.group(1))
        # and removed on every path, so no job is left behind on the runner
        self.assertIn("Remove-Job $installJob -Force", catch.group(1))
        self.assertEqual(CI_TEST.count("Remove-Job $installJob -Force"), 3)


class RollbackNamesMixedState(unittest.TestCase):
    def test_an_instance_for_the_pc_only_loses_its_driver_after_it_runs(self):
        """The rollback puts neither the driver's entry nor dtray's files back: they go once nothing can fail any more."""
        done = CODE.index("Remove-Item -Recurse -Force $rollback")
        self.assertGreater(CODE.index("unregister --instance $Instance --all"), done)
        self.assertEqual(CODE.count("unregister --instance"), 1)
        after = CODE[done:]
        gone = after[after.index("if ($pcOnly)") :]
        for needle in ("$deviceName.device", "dtray-device", "Write-Warning"):
            self.assertIn(needle, gone)
        self.assertRegex(CODE, r"\} elseif \(\$deviceName -and -not \$pcOnly\) \{|if \(\$deviceName -and -not \$pcOnly\) \{")

    def test_a_pc_only_the_service_would_refuse_is_refused_before_anything_changes(self):
        stop = CODE.index("Stop-Service")
        for needle in ("pc_only beside [bridge]", "pc_only under a table", "pc_only is neither true nor false"):
            self.assertLess(CODE.index(needle), stop)
        # TOML's true is lower case.
        self.assertIn(r"$pcOnly = $line -cmatch '^\s*pc_only\s*=\s*true\s*(#.*)?$'", CODE)

    def test_a_rollback_names_the_instances_left_on_the_new_shared_exe(self):
        # the shared dasio.exe is not rolled back: the paused instances it restarted run it
        # only after the shared copy finished; a failed copy left them on the old exe
        self.assertRegex(INSTALL, r"Copy-FileRetry \(Join-Path \$here \"dasio\.exe\"\) \$bin\s*\n\s*\$sharedCopied = \$true")
        self.assertIn("$sharedCopied = $false", INSTALL)
        # dasio.exe first: one that stays held must not leave a new driver beside the old service.
        self.assertLess(CODE.index("$sharedCopied = $true"), CODE.index('Install-OverLoaded (Join-Path $here "dasio_driver.dll")'))
        self.assertRegex(INSTALL, r"if \(\$sharedCopied\) \{ \$mixed = ")
        self.assertIn('"; on the new shared dasio.exe: $($onNew -join \', \')"', INSTALL)
        self.assertIn('"; restarted on the old shared dasio.exe: $($onNew -join \', \')"', INSTALL)
        self.assertRegex(INSTALL, r'throw "install failed: \$failure; instance \$Instance rolled back and running as before\$mixed"')


UNINSTALL = (Path(__file__).parent / "uninstall.ps1").read_text(encoding="utf-8")


class FilterUnderAVlanAdapter(unittest.TestCase):
    """dasio#151: Dante on a VLAN adapter, the filter on the NIC under it."""

    def test_the_nic_comes_from_dasio_s_own_rule_when_the_filter_is_not_on_the_dante_adapter(self):
        self.assertRegex(CODE, r'tx-nic --ip \$danteAddrs\[0\]\.IPAddress 2>&1')
        self.assertIn('if ($txNicExit -ne 0 -or -not $found) {', CODE)
        self.assertIn('$nicAlias = $alias', CODE)

    def test_the_baseline_checks_the_nic_with_the_filter_not_the_vlan_adapter(self):
        self.assertIn("$adapterGuid = (Get-NetAdapter | Where-Object { $_.Name -ceq $nicAlias }", CODE)
        after = CODE[CODE.index("$adapterGuid = (Get-NetAdapter") :]
        # The Dante interface is named after it only for its address, which the NIC driver step's guard holds
        # and refuses from DHCP on a VLAN adapter (dasio#298); every NIC check is on the NIC with the filter.
        dante = after.replace("$alias $danteIp", "").replace("'$alias' holds $danteIp", "").replace("$alias -cne $nicAlias", "")
        self.assertNotRegex(dante, r"\$alias\b")


class DanteOnANetworkOfItsOwn(unittest.TestCase):
    """dasio#298: no install on a two-network PC without dstack's firewall group."""

    def test_dasio_s_verdict_refuses_before_anything_changes(self):
        ask = CODE.index('pc-profile networks --ip $danteIp')
        refuse = CODE.index('if (@(0, 1) -notcontains $networksExit) {')
        self.assertLess(ask, refuse)
        self.assertIn("nothing changed", CODE[refuse : refuse + 200])
        self.assertIn("throw", CODE[refuse : refuse + 60])
        self.assertLess(CODE.index("if (-not $TestClock) {"), ask)
        for change in ("Protect-DataFolder $root\n", "pc-profile apply", "pnputil.exe", "Stop-Service"):
            self.assertLess(refuse, CODE.index(change), change)

    def test_the_script_comes_from_the_bundle_beside_dasio_exe(self):
        self.assertIn('Copy-FileRetry (Join-Path $here "dante-leg.ps1") $bin', CODE)


def guard():
    """nic-driver-guard.ps1 (dasio#298), read when a test needs it."""
    return (Path(__file__).parent / "nic-driver-guard.ps1").read_text(encoding="utf-8").replace("\r\n", "\n")


def guard_body(name):
    m = re.search(rf"function {name}\b.*?\n}}\n", guard(), re.S)
    assert m, f"{name} is missing from nic-driver-guard.ps1"
    return m.group(0)


CI_YML = (Path(__file__).parents[1] / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")


class NicDriverGuard(unittest.TestCase):
    """dasio#298, PR #314 review: the -NicDriver step reads what it must keep before pnputil, waits for it after,
    restarts the Dante NIC after the baseline step, and rolls the driver back by itself on any miss. The guard is
    one bundled file that install.ps1 dot-sources and ci-service-test.ps1 runs on the runner (install.ps1's real-PC
    steps never run on CI), so the runner checks the very reads the PCs run."""

    def test_install_runs_the_bundle_s_guard_only_after_its_hash_check(self):
        sums = CODE.index('if ($got -ne $hash) { throw "$file does not match SHA256SUMS" }')
        listed = CODE.index('if ($summed -notcontains "nic-driver-guard.ps1") { throw "SHA256SUMS does not list nic-driver-guard.ps1')
        source = CODE.index('. (Join-Path $here "nic-driver-guard.ps1")')
        self.assertLess(sums, listed)
        self.assertLess(listed, source)
        self.assertIn("    $summed += $file\n}", CODE)
        self.assertEqual(CODE.count('(Join-Path $here "nic-driver-guard.ps1")'), 1)
        # Before anything changes: the protected data folder and every refusal come later.
        self.assertLess(source, CODE.index("Protect-DataFolder $root\n"))

    def test_the_bundle_ships_the_guard(self):
        copy = re.search(r"Copy-Item target/release/dasio\.exe, [^\n]* bundle/", CI_YML)
        self.assertIsNotNone(copy)
        self.assertIn("scripts/nic-driver-guard.ps1", copy.group(0))

    def test_the_state_reads_every_physical_nic_its_inf_link_and_enabled_bindings(self):
        b = guard_body("Get-NicState")
        self.assertIn("Get-NetAdapter -Physical", b)
        self.assertIn("@(Get-NetAdapterBinding | Where-Object { $_.Enabled })", b)
        self.assertIn("-KeyName DEVPKEY_Device_DriverInfPath).Data", b)
        self.assertIn("-KeyName DEVPKEY_Device_HardwareIds).Data", b)
        self.assertIn("Where-Object { $_.Name -ceq $nic.Name }", b)
        self.assertIn('Up         = "$($nic.Status)" -eq "Up"', b)
        self.assertIn("$state[$nic.InterfaceGuid] =", b)

    def test_a_miss_is_a_nic_gone_down_a_lost_binding_or_the_dante_address(self):
        b = guard_body("Get-NicMiss")
        self.assertIn('"\'$($was.Name)\' ($guid) is gone"', b)
        self.assertIn('if ($was.Up -and -not $now.Up) { "\'$($now.Name)\' is not up" }', b)
        self.assertIn("$lost = @($was.Bindings | Where-Object { $now.Bindings -notcontains $_ })", b)
        self.assertIn('$_.InterfaceAlias -ceq $Alias -and $_.IPAddress -eq $Address -and "$($_.AddressState)" -eq "Preferred"', b)

    def test_a_dhcp_dante_leg_on_a_vlan_adapter_is_refused_before_the_install(self):
        origin = guard_body("Get-NicOrigin")
        self.assertIn("$_.InterfaceAlias -ceq $Alias -and $_.IPAddress -eq $Address", origin)
        self.assertIn('if ($held.Count) { "$($held[0].PrefixOrigin)" } else { "" }', origin)
        origin_read = CODE.index("$origin = Get-NicOrigin $alias $danteIp\n        Write-Output \"the NIC driver step: '$alias' holds $danteIp from $origin\"")
        refused = CODE.index('if ($alias -cne $nicAlias -and $origin -eq "Dhcp") {')
        self.assertLess(origin_read, refused)
        self.assertLess(CODE.index("$nicMiss = @(Get-NicMiss $nicBefore $nicBefore $alias $danteIp)"), refused)
        self.assertLess(refused, CODE.index('Initialize-NicRollback (Join-Path $root "tmp")'))
        self.assertIn("give it a static address first (pc-operations.md); nothing changed", CODE[refused : refused + 400])

    def test_the_install_logs_what_the_rollback_would_put_back_and_each_step(self):
        line = guard_body("Format-NicState")
        self.assertIn("INF $($nic.Inf), hardware ID $($nic.HardwareId), bindings $($nic.Bindings -join ', ')", line)
        logged = CODE.index("Format-NicState $nicBefore | ForEach-Object { Write-Output")
        self.assertLess(logged, CODE.index('Initialize-NicRollback (Join-Path $root "tmp")'))
        pnputil = CODE.index("$pnputil = $LASTEXITCODE\n            Write-Output \"pnputil /add-driver $inf /install: exit $pnputil\"")
        self.assertLess(CODE.index("& pnputil.exe /add-driver"), pnputil)
        restarting = CODE.index("Write-Output \"the NIC driver step: restarting '$nicAlias' for the baseline's settings\"")
        self.assertLess(restarting, CODE.index("| Restart-NetAdapter -Confirm:$false"))

    def test_the_wait_is_bounded_and_judges_after_the_last_read(self):
        b = guard_body("Wait-NicKept")
        self.assertIn("$deadline = (Get-Date).AddSeconds($Seconds)", b)
        self.assertIn("[int]$Seconds = 60", b)
        self.assertIn("} while (-not $kept -and (Get-Date) -lt $deadline)", b)
        self.assertRegex(b, r"\n    \$miss\n}\n$")
        # A read failing mid-restart is that poll's miss; the wait goes on to its deadline.
        self.assertIn('} catch {\n            $miss = @("reading the NICs failed: $($_.Exception.Message)")\n            $kept = $false', b)
        undo = guard_body("Undo-NicDriver")
        self.assertIn('} catch {\n                $left = @("reading the NICs failed: $($_.Exception.Message)")', undo)

    def test_the_forced_install_compiles_in_an_admin_only_temp(self):
        b = guard_body("Initialize-NicRollback")
        temp = b.index("$env:TEMP = $Temp")
        tmp = b.index("$env:TMP = $Temp")
        add = b.index("Add-Type -TypeDefinition")
        fin = b.index("} finally {")
        self.assertLess(max(temp, tmp), add)
        self.assertLess(add, fin)
        self.assertIn("$env:TEMP = $oldTemp", b[fin:])
        self.assertIn("$env:TMP = $oldTmp", b[fin:])
        self.assertIn('[DllImport("newdev.dll", CharSet = CharSet.Unicode, SetLastError = true)]', b)
        # INSTALLFLAG_FORCE | INSTALLFLAG_NONINTERACTIVE: no dialog nobody sees holds the rollback.
        self.assertIn("UpdateDriverForPlugAndPlayDevicesW(IntPtr.Zero, hardwareId, fullInfPath, 5, out reboot)", b)
        self.assertIn("RebootRequired = reboot;", b)
        self.assertIn("return Marshal.GetLastWin32Error();", b)
        # install.ps1 compiles it in its admin-only data folder, after that folder is protected and before pnputil.
        compiled = CODE.index('Initialize-NicRollback (Join-Path $root "tmp")')
        self.assertLess(CODE.index("Protect-DataFolder $root\n"), compiled)
        self.assertLess(compiled, CODE.index("& pnputil.exe /add-driver"))

    def test_the_rollback_takes_each_nic_on_its_own_and_never_throws(self):
        """PR #315 review: one failing read (an adapter mid-restart) no longer ends the whole rollback."""
        b = guard_body("Undo-NicDriver")
        loop = b.index("foreach ($guid in @($Before.Keys | Sort-Object)) {")
        self.assertNotIn("Get-NicMoved $Before)) {", b)
        per_nic = b.index("try {\n                $inf = Read-NicInf $was.PnpId", loop)
        self.assertIn('} catch {\n                $notDone += "\'$($was.Name)\': $($_.Exception.Message)"', b[per_nic:])
        self.assertIn("$deadline = (Get-Date).AddSeconds(60)", b)
        self.assertIn("$left += @(Get-NicMiss $Before (Get-NicState) $Alias $Address)", b)
        self.assertIn('return "the rollback failed: $($_.Exception.Message)', b)
        self.assertIn("NOT back as before: $($left -join '; ')", b)
        self.assertIn('if ($done.Count) { $parts += "rolled back by itself ($($done -join \'; \'))" }', b)
        self.assertIn('if ($notDone.Count) { $parts += "not rolled back automatically: $($notDone -join \'; \'); the dead-man rolls back" }', b)
        self.assertIn('if (-not $parts.Count) { $parts = @("nothing to roll back (no NIC\'s driver changed)") }', b)
        self.assertIn('"$what, back as before"', b)
        read = guard_body("Read-NicInf")
        self.assertIn("$inf = (Get-PnpDeviceProperty -InstanceId $PnpId -KeyName DEVPKEY_Device_DriverInfPath).Data", read)
        # An empty read is no INF to go back from (review of this fix): retried like an error, never "moved".
        self.assertIn('if (-not $inf) { throw "no driver INF read for $PnpId" }', read)
        self.assertLess(read.index("if (-not $inf) { throw"), read.index("} catch {"))
        self.assertIn("if ($try -ge 5) { throw }", read)
        moved = guard_body("Get-NicMoved")
        self.assertIn("Get-PnpDeviceProperty -InstanceId $was.PnpId -KeyName DEVPKEY_Device_DriverInfPath", moved)

    def test_the_force_moves_only_recorded_devices_and_the_delete_strips_no_recorded_nic(self):
        """PR #315 review: Force moves every present device with the hardware ID, the delete every device on the
        package; each runs only when that touches nothing the snapshot did not record on the old driver."""
        block = guard_body("Get-NicForceBlock")
        self.assertIn("Get-PnpDevice -PresentOnly | Where-Object { @($_.HardwareID) + @($_.CompatibleID) -contains $Was.HardwareId }", block)
        self.assertIn("would also move $($dev.InstanceId), which was not recorded", block)
        self.assertIn("would also move '$($nic.Name)', which ran $($nic.Inf)", block)
        # IDs not read, or the NIC gone, match nothing: that must not read as "moves nothing else".
        self.assertIn("if ($dev.InstanceId -eq $Was.PnpId) { $itself = $true }", block)
        self.assertIn("if (-not $itself) { return \"'$($Was.Name)' ($($Was.PnpId)) is not among the present devices with $($Was.HardwareId)\" }", block)
        b = guard_body("Undo-NicDriver")
        gate = b.index("$block = Get-NicForceBlock $Before $was")
        force = b.index("$forced = Invoke-NicForce $was.HardwareId $was.Inf")
        self.assertLess(gate, force)
        self.assertIn("if (-not $block) {", b[gate:force])
        ran = b.index("$ranIt = @($Before.Values | Where-Object { $_.Inf -eq $inf }")
        delete = b.index("& pnputil.exe /delete-driver $inf /uninstall /force")
        self.assertLess(force, ran)
        self.assertLess(ran, delete)
        self.assertIn("} elseif ($ranIt.Count) {", b[ran:delete])
        self.assertIn("ran $inf before the install, so deleting it would strip that NIC too", b[ran:delete])
        # A package already in the store may run on a device that is no recorded NIC (review of this fix).
        self.assertIn("} elseif ($null -eq $Staged -or $Staged -contains $inf) {", b[ran:delete])
        self.assertIn("$inf was in the driver store before the install, so deleting it could strip a device that ran it", b[ran:delete])
        self.assertIn('if ($inf -notlike "oem*.inf") {', b[ran:delete])
        self.assertEqual(b.count("& pnputil.exe /delete-driver $inf /uninstall /force"), 1)

    def test_a_package_this_install_staged_leaves_the_store_after_a_force(self):
        """PR #315 review: after a successful Force the new package stays staged and Windows ranks it higher, so a
        rescan or reboot could bring it back: it is deleted (no /uninstall: pnputil refuses while a device runs it)
        when it was not in the store before the install."""
        staged = guard_body("Get-NicStaged")
        self.assertIn('@(Get-WindowsDriver -Online | ForEach-Object { "$($_.Driver)" })', staged)
        b = guard_body("Undo-NicDriver")
        self.assertIn("function Undo-NicDriver($Before, [string]$Alias, [string]$Address, [string[]]$Staged, [string]$PackageInf) {", b)
        self.assertIn('if ($null -ne $Staged -and $Staged -notcontains $inf -and $inf -like "oem*.inf") { $unstage += $inf }', b)
        unstage = b.index("foreach ($oem in @($unstage | Sort-Object -Unique | Where-Object { $deleted -notcontains $_ })) {")
        self.assertLess(b.index("$forced = Invoke-NicForce"), unstage)
        self.assertLess(b.index("$deleted += $inf"), unstage)
        self.assertIn("& pnputil.exe /delete-driver $oem | ForEach-Object { Write-Host $_ }", b[unstage:])
        # 3010 (deleted, a reboot finishes it) counts as done here too (review of PR #317).
        self.assertIn("$exit = $LASTEXITCODE", b[unstage:])
        self.assertIn('if ($exit -eq 0 -or $exit -eq 3010) {', b[unstage:])
        self.assertIn('$done += "pnputil /delete-driver $oem (staged by this install) exit $exit"', b[unstage:])
        self.assertIn('$notDone += "$oem (staged by this install) is still in the driver store: pnputil /delete-driver $oem exit $exit"', b[unstage:])
        # PR #316 review: a package this install staged leaves the store also when no NIC moved (pnputil exit
        # 259 or a failure, a lost binding or address): the store is read again after the loop, every package
        # not in $Staged is queued, and that read failing is named, not the whole rollback.
        of = guard_body("Get-NicStagedOf")
        self.assertIn("function Get-NicStagedOf([string[]]$Staged, [string]$PackageInf) {", of)
        self.assertIn('@(Get-WindowsDriver -Online | Where-Object { "$($_.Driver)" -like "oem*.inf" -and $Staged -notcontains "$($_.Driver)" -and [IO.Path]::GetFileName("$($_.OriginalFileName)") -eq $PackageInf } | ForEach-Object { "$($_.Driver)" })', of)
        restage = b.index("$mine = @(Get-NicStagedOf $Staged $PackageInf)")
        # What the sweep matched goes to the log, so a silent zero shows (review of PR #317).
        self.assertIn('Write-Host "the rollback: packages of $PackageInf staged by this install: $(if ($mine.Count) { $mine -join \', \' } else { \'none\' })"', b[restage:unstage])
        self.assertIn("foreach ($oem in $mine) { $unstage += $oem }", b[restage:unstage])
        self.assertLess(b.index("$deleted += $inf"), restage)
        self.assertLess(restage, unstage)
        self.assertIn("if ($null -ne $Staged -and $PackageInf) {", b[b.index("$deleted += $inf"):restage])
        self.assertIn('$notDone += "reading the driver store for packages this install staged failed: $($_.Exception.Message)"', b[restage:unstage])
        # install.ps1 reads the store before pnputil and hands it to both rollbacks.
        read = CODE.index("$nicStaged = @(Get-NicStaged)")
        self.assertLess(read, CODE.index("& pnputil.exe /add-driver"))
        self.assertEqual(CODE.count("Undo-NicDriver $nicBefore $alias $danteIp $nicStaged $inf)"), 2)
        # A failed /uninstall delete is named as still in the store, never reported as done (review of PR #317).
        self.assertIn('if ($exit -eq 0 -or $exit -eq 3010) { $done += "\'$($was.Name)\': $block; pnputil /delete-driver $inf /uninstall /force exit $exit" } else { $notDone += "\'$($was.Name)\': $block; pnputil /delete-driver $inf /uninstall /force exit ${exit}: $inf is still in the driver store" }', b)
        # The runner's rollback names a package no store holds, so its sweep deletes nothing.
        self.assertIn('$undo = Undo-NicDriver $nicState $iface $ip $storeNames "dasio-no-package.inf"', CI_TEST)
        # The sweep's match runs on the runner's real third-party packages, read only (review of PR #317).
        self.assertIn('if (@(Get-NicStagedOf @() $name) -notcontains "$($pkg.Driver)") {', CI_TEST)
        self.assertIn("if (@(Get-NicStagedOf $storeNames $name).Count) {", CI_TEST)
        self.assertIn('if (-not $third.Count) { throw "the runner\'s driver store has no third-party package to check the rollback\'s sweep on" }', CI_TEST)

    def test_the_force_installs_from_the_driver_store_copy(self):
        """PR #315 review: the published INF in the Windows INF folder (oemNN.inf) has none of the package's files."""
        resolve = guard_body("Resolve-NicInf")
        # The published INF is read only to pick the active one of several store copies.
        self.assertEqual(guard().count('Join-Path $env:windir "INF\\'), 1)
        self.assertIn('$published = (Get-FileHash -LiteralPath (Join-Path $env:windir "INF\\$Inf")).Hash', resolve)
        self.assertIn("if ($found.Count -gt 1) {", resolve)
        self.assertIn('$all = if ($Inf -like "oem*.inf") { @(Get-WindowsDriver -Online) } else { @(Get-WindowsDriver -Online -All) }', resolve)
        self.assertIn("$_.Driver -eq $Inf -and $_.OriginalFileName -and (Test-Path -LiteralPath $_.OriginalFileName)", resolve)
        self.assertIn('if ($found.Count -ne 1) { throw "the driver store holds $($found.Count) packages published as $Inf', resolve)
        force = guard_body("Invoke-NicForce")
        self.assertIn("$storeInf = Resolve-NicInf $Inf", force)
        self.assertIn("$err = [DasioNewDev]::Force($HardwareId, $storeInf)", force)
        self.assertIn("[pscustomobject]@{ Error = $err; Inf = $storeInf; Reboot = ($err -eq 0 -and [DasioNewDev]::RebootRequired) }", force)
        b = guard_body("Undo-NicDriver")
        self.assertIn('$reboot = if ($forced.Reboot) { " (Windows wants a reboot to finish it)" } else { "" }', b)
        self.assertNotIn("[DasioNewDev]::Force", b)

    def test_every_function_the_install_runs_is_run_on_the_runner(self):
        defined = re.findall(r"^function ([\w-]+)", guard(), re.M)
        self.assertEqual(
            sorted(defined),
            [
                "Format-NicState",
                "Get-NicForceBlock",
                "Get-NicMiss",
                "Get-NicMoved",
                "Get-NicOrigin",
                "Get-NicStaged",
                "Get-NicStagedOf",
                "Get-NicState",
                "Initialize-NicRollback",
                "Invoke-NicForce",
                "Read-NicInf",
                "Resolve-NicInf",
                "Undo-NicDriver",
                "Wait-NicKept",
            ],
        )
        source = CI_TEST.index('. (Join-Path $Bundle "nic-driver-guard.ps1")')
        for name in defined:
            self.assertGreater(CI_TEST.find(name, source), source, f"ci-service-test.ps1 does not run {name}")
        # install.ps1 runs these itself; the rest only through the rollback.
        for name in ["Format-NicState", "Get-NicMiss", "Get-NicOrigin", "Get-NicStaged", "Get-NicState", "Initialize-NicRollback", "Undo-NicDriver", "Wait-NicKept"]:
            self.assertRegex(CODE, re.escape(name) + r"(?![\w-])", f"install.ps1 does not run {name}")
        # The forced install, from the runner NIC's own driver store copy, reaches newdev.dll and changes nothing.
        self.assertIn('$forced = Invoke-NicForce "PCI\\VEN_FFFF&DEV_FFFF&SUBSYS_FFFFFFFF&REV_FF" $mine.Inf', CI_TEST)
        self.assertIn("$forced.Error -ne -536870389", CI_TEST)
        self.assertIn('$storeInf = Resolve-NicInf $mine.Inf', CI_TEST)
        self.assertIn('"$env:windir\\System32\\DriverStore\\FileRepository\\*"', CI_TEST)
        # Each refusal of the Force is read on the runner's own NIC.
        self.assertIn("Get-NicForceBlock $unrecorded $mine", CI_TEST)
        self.assertIn("Get-NicForceBlock $otherInf $mine", CI_TEST)
        self.assertIn("$noSelf = Get-NicForceBlock $nicState $noDevice", CI_TEST)
        # The no-device force leaves the driver store's packages as they were.
        self.assertIn('if ((@(Get-NicStaged | Sort-Object) -join "|") -ne (@($storeNames | Sort-Object) -join "|"))', CI_TEST)
        # The wait goes on past a failing read on the runner, and the rollback finds nothing there.
        self.assertIn('Wait-NicKept $nicState $iface $ip { throw "a read failed" } 3', CI_TEST)
        self.assertIn('$script:polls -eq 1) { throw "a read failed" }; $true } 10', CI_TEST)
        self.assertIn('"nothing to roll back (no NIC\'s driver changed), back as before"', CI_TEST)
        # The runner reads the INF against its class key, and refuses a bundle whose SHA256SUMS does not list it.
        self.assertIn("-Name InfPath).InfPath", CI_TEST)
        self.assertIn('"SHA256SUMS does not list nic-driver-guard\\.ps1"', CI_TEST)
        # The one-binding read of PR #314 is gone from both.
        self.assertNotIn("-ComponentID ms_tcpip", CODE)
        self.assertNotIn("-ComponentID ms_tcpip", CI_TEST)


class DriverFixDelivery(unittest.TestCase):
    """A driver fix reaches a DAW at its next start, also from an install run with the DAW open (dasio#357)."""

    def test_a_loaded_file_is_moved_aside_and_put_back_when_the_copy_fails(self):
        b = body("Install-OverLoaded")
        self.assertLess(b.index("Move-Item -LiteralPath $To"), b.index("Copy-FileRetry $From $To"))
        # A failed copy never leaves the PC without the file, and the failure is still told.
        self.assertRegex(b, r"catch \{[^}]*Move-Item -LiteralPath \$aside[^}]*\}[^}]*throw")
        # A file held for a moment (a scanner, a hash) gets the same ten tries as a copy.
        self.assertRegex(b, r"Invoke-FileRetry \"[^\"]*\" \{ Move-Item -LiteralPath \$To \$aside -ErrorAction Stop \}")
        # Used for the driver and for dtray's two programs, and for nothing else.
        self.assertEqual(CODE.count("Install-OverLoaded "), 2)

    def test_a_driver_an_earlier_install_moved_aside_counts_as_loaded(self):
        # The installed file is free then; a new protocol would leave that DAW silent.
        b = body("Test-DriverLoaded")
        self.assertIn('"dasio_driver.dll*"', b)
        self.assertRegex(b, r"if \(\$loaded -and \$protocol -ne \$ShmProtocol\) \{\s*throw")
        # Before anything stops, and again before the swap: a DAW may have been opened in between.
        first, second = [m.start() for m in re.finditer(r"\$dllLoaded = Test-DriverLoaded ", CODE)]
        self.assertLess(first, CODE.index("Stop-Service"))
        self.assertLess(second, CODE.index('Install-OverLoaded (Join-Path $here "dasio_driver.dll")'))
        self.assertGreater(second, CODE.index("Stop-Service"))

    def test_a_failed_install_says_that_the_new_driver_stays(self):
        self.assertRegex(CODE, r"if \(\$driverNew\) \{ \$mixed \+= ")

    def test_no_install_leaves_the_old_driver_file(self):
        self.assertNotIn("KeepHeldDriver", INSTALL)
        self.assertNotIn("NOT updated", INSTALL)
        end = INSTALL[INSTALL.index('installed and started ($instExeName)"') :]
        self.assertRegex(end, r"if \(\$dllLoaded\) \{\s*\n\s*Write-Output \"[^\"]*its next start loads the installed one")

    def test_a_running_dtray_is_started_anew_from_its_new_file(self):
        b = body("Restart-Dtray")
        # In its own session with its own user's token: the install runs as SYSTEM.
        self.assertIn("-LogonType Interactive", b)
        self.assertIn("GetOwner", b)
        # A task left at its defaults ends the program on battery and after three days.
        for needle in ("-DontStopIfGoingOnBatteries", "-AllowStartIfOnBatteries", "-ExecutionTimeLimit ([TimeSpan]::Zero)"):
            self.assertIn(needle, b)
        self.assertRegex(b, r"finally \{[^}]*Unregister-ScheduledTask")
        # These are functions of a module, which do not see this script's "Stop": without it a failed
        # registration would end dtray and not bring it back.
        self.assertRegex(b, r"Register-ScheduledTask [^\n]*-ErrorAction Stop")
        self.assertRegex(b, r"Start-ScheduledTask [^\n]*-ErrorAction Stop")
        # The settings window a DAW opened is a dtray process too: it is not ours to end, and it must not
        # pass for the new tray in the wait either (one reader for both).
        self.assertIn("-notmatch '--settings'", body("Get-OurTray"))
        self.assertEqual(b.count("Get-OurTray"), 2)
        self.assertRegex(b, r"\$_\.SessionId -eq \$old\.SessionId -and \$_\.ProcessId -ne \$old\.ProcessId")
        self.assertNotIn("Get-Process", b)
        # After the new file is in place and the instance runs again (a stopped one would show as a fault); a failure only warns.
        self.assertGreater(CODE.index("\nRestart-Dtray"), CODE.index('installed and started ($instExeName)"'))
        self.assertGreater(CODE.index("\nRestart-Dtray"), CODE.index('"dtray.exe", "dtray-cli.exe"'))
        self.assertIn("Write-Warning", b)

    def test_a_dtray_that_does_not_come_is_asked_for_again_and_the_task_says_why(self):
        # songs-snv, 25.12.2026 (dasio#361): once in eleven tries no dtray came, and the log could not say why.
        b = body("Restart-Dtray")
        self.assertEqual(b.count("Start-ScheduledTask "), 2)
        self.assertIn("LastTaskResult", b)
        self.assertRegex(b, r'if \(\$again\) \{ throw "[^"]*\(\$said\)" \}')
        self.assertRegex(b, r'Write-Output "[^"]*\(\$said\)[^"]*asked again')

    def test_an_uninstall_removes_the_shape_record_of_the_instance_number(self):
        # A reused instance number must not show a DAW the last device's shape.
        self.assertIn('foreach ($recordFile in "shape.rec", "shape.rec.tmp")', UNINSTALL)
        self.assertIn('Join-Path $env:ProgramData "dasio\\instance-$Instance\\$recordFile"', UNINSTALL)
        self.assertIn("Remove-Item -LiteralPath $record -Force", UNINSTALL)

    def test_a_renamed_device_leaves_nothing_of_its_old_name(self):
        # dasio#271: the old name's dtray file and binary go only after the new service runs, never before (the
        # rollback needs them), and a binary another service still runs, or the shared dasio.exe, is never removed.
        self.assertIn('if ($namedText) { $beforeDevice = $namedText.Trim() }', CODE)
        start = CODE.index('installed and started ($instExeName)"')
        tail = CODE[CODE.index("Remove-Item -Recurse -Force $rollback") : start]
        self.assertIn('Remove-Item -LiteralPath $oldMarker -Force', tail)
        self.assertIn('Remove-Item -LiteralPath $beforeExe -Force', tail)
        self.assertIn("-match '^dasio-.+\\.exe$'", tail)
        self.assertIn("-ne 'dasio-keep.exe'", tail)
        self.assertIn('.PathName.StartsWith', tail)
        # The rollback puts the old name's dtray files back.
        catch = CODE[CODE.index("} catch {\n    $failure = $_.Exception.Message") : CODE.index("Remove-Item -Recurse -Force $rollback")]
        self.assertIn('Set-Content -LiteralPath $namedFile $beforeDevice', catch)
        # ... only after the service runs again, so a failure there never blocks the service's restore.
        self.assertGreater(catch.index('Set-Content -LiteralPath $namedFile $beforeDevice'), catch.index('Start-Service -Name $service'))
        # The CI test renames a running device.
        self.assertIn('name = "dasio-ci-2-snv"', CI_TEST)

    def test_the_instance_s_program_is_let_in_by_the_firewall(self):
        # dasio#290: on a one-network PC Windows drops what comes in for a program without a rule of its own, so a
        # renamed device was listed in Dante and gave no flow.
        add = CODE.index("Add-ProgramRule (Join-Path $bin $instExeName)")
        self.assertLess(add, CODE.index("Stop-Service -Name $service"), "before the stop: a failure changes nothing")
        rule = CODE[CODE.index("function Add-ProgramRule") : CODE.index("function Remove-ProgramRule")]
        for part in ("New-NetFirewallRule -ErrorAction Stop", "-Direction Inbound", "-Action Allow", "-Protocol UDP", "-Program $Exe", "-Profile Any"):
            self.assertIn(part, rule)
        # dasio#372: the shared name service makes its own rule (dstack 1.4.1); the one of an older install goes.
        hub = CODE.index('Remove-NetFirewallRule -Name "dasio-udp-in-dmdns.exe"')
        self.assertGreater(hub, CODE.index("\nInstall-Hub\n"))
        self.assertEqual(CODE.count("\nAdd-ProgramRule "), 1)
        # A program that went away takes every rule of its own along, a hand-made one too: after a rename, in the
        # rollback of one, and at an uninstall.
        tail = CODE[CODE.index("Remove-Item -Recurse -Force $rollback") :]
        self.assertIn("Remove-ProgramRule $beforeExe", tail)
        catch = CODE[CODE.index("} catch {\n    $failure = $_.Exception.Message") : CODE.index("Remove-Item -Recurse -Force $rollback")]
        self.assertIn("Remove-ProgramRule $instExe", catch)
        self.assertGreater(catch.index("Remove-ProgramRule $instExe"), catch.index("Start-Service -Name $service"))
        self.assertIn("Get-NetFirewallApplicationFilter -Program $spelled", UNINSTALL)
        # The runner reads it with Windows' own cmdlets.
        self.assertEqual(CI_TEST.count("Assert-ProgramRule "), 8)

    def test_the_rig_service_s_port_is_let_in_only_with_its_file(self):
        # dasio#392: one TCP port, this program's, and only while rig.toml names it.
        call = CODE.index('Set-RigRule (Join-Path $bin $instExeName) (Join-Path $data "rig.toml")')
        self.assertLess(call, CODE.index("Stop-Service -Name $service"), "before the stop: a failure changes nothing")
        rule = CODE[CODE.index("function Set-RigRule") : call]
        for part in ("-Direction Inbound", "-Action Allow", "-Protocol TCP", "-LocalPort $port", "-Program $Exe"):
            self.assertIn(part, rule)
        make = rule.index("New-NetFirewallRule -ErrorAction Stop")
        # A port that is none is refused while the rule of before is still there.
        self.assertLess(rule.index("$port -gt 65535"), rule.index("Remove-NetFirewallRule -Name $name"))
        # The runner makes the rule for real and sees it go with its program.
        self.assertIn('Assert-RigRule $own2 1 "after the update"', CI_TEST)
        self.assertIn('Assert-RigRule $renamedExe2 0 "after the rename"', CI_TEST)
        self.assertLess(rule.index("if ($port) {"), make)
        # The rule of before goes first, whatever the file says now.
        self.assertLess(rule.index("Remove-NetFirewallRule -Name $name"), make)
        # The port of an address as rig.toml writes it (the script's own pattern).
        pattern = re.search(r"-notmatch '([^']+)'", rule).group(1)
        for text, port in (('addr = "0.0.0.0:8795"\nmachine = "a"', "8795"), ('# x\n  addr="[::]:80"', "80"), ("addr = '10.0.0.1:8796'", "8796")):
            self.assertEqual(re.search(pattern, text).group(1), port)
        for text in ('addr = "0.0.0.0"', '# addr = "0.0.0.0:1"', 'machine = "a:1"'):
            self.assertIsNone(re.search(pattern, text), text)


if __name__ == "__main__":
    unittest.main()
