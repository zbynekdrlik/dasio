---
paths:
  - "crates/dasio/src/pc_profile*"
  - "crates/dasio/src/pc_profile/**"
  - "drivers/ndis-pacer/**"
  - "scripts/install.ps1"
---

# The PC profile (dasio#5)

The full text of this rule is in `.claude/rules-reference/pc-profile.md`, which is not loaded automatically: before you change this area, grep that file for the topic, or take the line number from the index, and read that section there.

## Index of the full text (line number: section)

- 5: The baseline first (dasio#128, owner 15.11.2026).
- 44: The Dante NIC's values come from dstack's NIC standard
- 64: Power-plan values go through powercfg
- 71: The CPU layout is computed (the Dante NIC's own core on 17+ CPUs)
- 99: An instance's CPUs are its own
- 125: **A second instance on FOH** (the Yamaha AIC128-D replaced by dasio, for master Live): FOH runs `instances` 1 while `dasio-2`…
- 133: The Dante NIC's RSS CPU is computed too
- 166: A DWORD on the NIC's class key holds a wanted decimal string
- 173: **The USB card RTL8156B has two Realtek drivers, and Windows takes the wrong one by itself**
- 181: The Dante NIC's driver is a `[[nic_driver]]` entry
- 353: `apply` never writes a driver's own values
- 361: A value in SYSTEM's own hive
- 369: A device the PC does not need is a `[[device]]` entry
  - 377: A firmware TPM can stop every CPU at once (mbc's hourly loss, dasio#24): test a PC, then a `[[device]]` entry
- 433: Never reserve the DAW's CPUs on a PC with 2 system CPUs
- 440: **Reserved CPUs** (dasio#120): the baseline's `ReservedCpuSets` (`Session Manager\kernel`, `computed = "reserved_cpus"`, read at boot) keeps…
- 454: **Must-have items** (`must = true`, dasio#128): the Dante NIC's timing settings (Realtek PCIe), LSO and EEE off on every Dante NIC that has…
- 468: At rollout, a site entry for the NIC's interrupt affinity must use the `{nic_device}` key (or go): a literal `Enum\PCI\...` path (dsg's) is…
- 473: Other devices' interrupts: `{device:service=X}` / `{device:class=X}`
- 495: A one-leg PC: `single_nic = true`
- 513: The oldest graphics driver: `[[gpu_driver]]`
- 519: **The PC's networks** (dasio#298, 0.1.211+, `pc_profile::networks`): every check reads the Dante adapter of each enabled `dasio-N` service…
- 563: `computed`, `must`, `instances` and placeholder affinities need dasio 0.1.107+ on the PC: an older one refuses the whole profile.
- 565: Tests: a site profile (`parse`/`load`) with a `{nic_class}`/`{nic_device}` key needs `nic_guid`, the baseline (`parse_with(.., false)`)…
- 577: Every Windows, NIC, driver-parameter or Process Lasso change on a dasio PC goes into that PC's profile in the same step.
- 580: The profile is site data: it lives at `C:\ProgramData\dasio\pc-profile.toml` on the PC, never in the repo.
- 585: A NIC advanced-property change restarts the adapter. - Set it from a detached script at a fixed UTC time.
- 593: Check it: `dasio pc-profile check`. Preview and set what differs: `dasio pc-profile apply --plan`, then `dasio pc-profile apply`.
- 603: `[[process]]` entries (affinity, priority class) are HELD by dasio's process keeper since 0.1.135 (dasio#185, owner 18.11.2026: what…
- 623: The keeper also holds Lasso's other per-process settings (dasio#185, 0.1.138+; an older dasio refuses the whole profile): `io_priority`…
- 633: An app that plays through an instance goes on the DAW's CPUs by itself
  - 648: Resolume is back on every CPU at each new NDI receiver (dasio#356): the keeper rests, it never gives up
- 654: An app on an instance never stays in the realtime class (dasio#351): `dasio-keep` puts it back to high, the check names an elevated one; start apps through `explorer.exe`
- 670: The sound thread of an app on an instance goes before the app's other threads
- 694: **The keeper's catch-all** (dasio#185, Lasso's `*,0,0-1` on mbc; needs dasio 0.1.141+, an older dasio refuses the whole profile): the site…
- 745: Removing Lasso (dsg 18.11, FOH 19.11.2026): its uninstaller DELETES its Bitsum Highest Performance plan and makes another plan active (dsg…
- 759: A player's own PC (alex-nb, dasio#234, 25.11.2026) comes with its own Lasso rules: `AutomaticGamingModeProcessPaths=ableton live 12…
- 770: A new PC's other two pieces (alex-nb, 25.11.2026): `install.ps1` sets dtray's autostart (HKLM Run) but does not start it, so start it once…
- 779: A Realtek USB Dante NIC (dasio#237, alex-nb 25.11.2026): the baseline holds `*FlowControl` 0 on every Dante NIC (must-have: a PAUSE stops…
- 790: A written `ReservedCpuSets` is not a reserved CPU until Windows boots: the check names it (dasio#237, `pc_profile/reserved.rs`): `dasio's…
  - 796: Its clock: an RTL8153 (alex-nb) holds sparse inbound frames ~1 ms at the driver's default; `EnableRxAggregation` 0 ends it (baseline since 1.0.1). A driver install removes it.
- 806: Before a PC's Lasso goes: Lasso's `DefaultPriorities` for exes without a `[[process]]` entry (FOH: dsend, dlisten above normal, cg below…
- 818: `[[process]]` also takes `integrity = "low"|"medium"|"high"|"system"` (dasio#128, 0.1.126+): the token's level (`OpenProcessToken` +…
- 827: `[[disk]]` entries (`drive = "C:"`, `min_free_gb = N`) are a floor of free space: below it, the check reports a problem.
- 832: A `[[registry]]` entry with `absent_ok = true` accepts an absent value: use it for the `Start` of a service that may be uninstalled.
- 838: `[[bcd]]` entries (`name = "disabledynamictick"`, `value = "Yes"`) check one setting of the running boot entry (`bcdedit /enum {current}`…
- 843: `[[task]]` entries (`name = '\fleetbackup-main'`, `enabled = true`, `triggers = ["daily 04:00"]`) check one Task Scheduler task.
- 852: After a reboot
  - 854: The service's first check runs about a minute before Process Lasso starts.
  - 858: A board's firmware can re-install a vendor service at every boot through WPBT: the exe in `System32` is rewritten at boot and its `Start`…
  - 865: Windows (WaaSMedic) sets UsoSvc, the Update Orchestrator, back to automatic at boot (FOH 8.11 + 15.11.2026, SCM 7040; not seen yet on the…
  - 902: Process Lasso can migrate its ini at start: the `Version` key changes and new default keys appear.
  - 909: The two Abletons on FOH (band and master) never start on their own after a reboot.
- 919: CPU sets on a PC with a timer-waiting device (mbc)
- 932: The full fold and what must not exist (dasio#128, owner 16.11.2026)
  - 934: The baseline holds EVERY non-site key of FOH's and mbc's profiles, not a hand-picked subset (it had 72 entries while FOH's file had 235…
  - 948: Defender: Windows will not uninstall it, so the baseline holds FOH's whole policy set off (`Policies\Microsoft\Windows Defender`); its…
  - 953: An unreadable ini file (no Process Lasso) is ONE problem naming how many keys it holds, not one per key; `apply` plans one write for it.
  - 955: `[[absent]]` entries name something that must not exist: exactly one of `exe = '<full path>'` (with `uninstall = ['<uninstaller>'…
  - 972: The baseline removes Edge (`setup.exe --uninstall --msedge --system-level --verbose-logging --log-file=... --force-uninstall`), EdgeUpdate…
  - 989: Edge's setup refuses `--uninstall --force-uninstall` on Windows 10 LTSC (FOH 17.11.2026, EdgeUpdate's log: "Edge not uninstallable per…

<!-- rules-split bd6ae667 5a5b0c71 47a2afb1 b46d4ab2 b6f225a5 ae53ab91 d4f80f4f 678139d7 f973ef5f 9b0e2c74 0bdb04b6 58ab9a86 cc0bdbf9 f04dd970 9fc087a7 604e748c 78c6d16a 01a15ca6 1369fe39 61de2828 1d32ac3c c4c78dfe -->

## Newest sections, in full

- `[[disk]]` entries (`drive = "C:"`, `min_free_gb = N`) are a floor of
  free space: below it, the check reports a problem. Checked only, never
  applied. Add one to a PC's profile only after that PC runs a dasio that
  knows `[[disk]]` (0.1.15+): an older one refuses the whole profile and
  its checks go off.
- A `[[registry]]` entry with `absent_ok = true` accepts an absent value:
  use it for the `Start` of a service that may be uninstalled. Any other
  value is still a problem, and `apply` creates nothing for an absent one.
  Add it to a PC's profile only after that PC runs a dasio that knows it
  (0.1.46+): an older one refuses the whole profile. FOH's
  `GigabyteUpdateService` has been gone since the 10.11.2026 reboot.
- `[[bcd]]` entries (`name = "disabledynamictick"`, `value = "Yes"`) check
  one setting of the running boot entry (`bcdedit /enum {current}`, name
  and value without case). Checked only, never applied: a BCD change takes
  a reboot. Add one to a PC's profile only after that PC runs a dasio that
  knows `[[bcd]]` (0.1.54+): an older one refuses the whole profile.
- `[[task]]` entries (`name = '\fleetbackup-main'`, `enabled = true`,
  `triggers = ["daily 04:00"]`) check one Task Scheduler task. A task's
  triggers read as short lines: `daily HH:MM`, `every Nd HH:MM`,
  `weekly HH:MM`, `time HH:MM`, `boot`, `logon`, with ` every PT2H` for a
  repeat and ` (off)` for a disabled trigger. `absent_ok = true` accepts an
  uninstalled task. Checked only, never applied: the task belongs to its
  tool. Add one to a PC's profile only after that PC runs a dasio that
  knows `[[task]]` (0.1.61+): an older one refuses the whole profile.

## After a reboot

- The service's first check runs about a minute before Process Lasso
  starts. Its power plan and process affinity findings at boot are Lasso's
  pending work, not drift. Judge the second check, 10 min later: it logs
  "fixed" for them.
- A board's firmware can re-install a vendor service at every boot through
  WPBT: the exe in `System32` is rewritten at boot and its `Start` goes back
  to 2, with no SCM 7040 event. Disabling the service does not hold.
  `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager`
  `DisableWpbtExecution` = 1 (DWORD) stops it from the next boot on. The
  profile holds it next to the service's `Start`. Seen on FOH, 9.11.2026
  (dasio#1).
- Windows (WaaSMedic) sets UsoSvc, the Update Orchestrator, back to
  automatic at boot (FOH 8.11 + 15.11.2026, SCM 7040; not seen yet on the
  LTSC 24H2 boxes). The service holds it itself (dasio#158,
  `pc_profile::hold`, 0.1.119+): right before each profile check (the
  first after start, then every 10 min, on the helper CPUs at the thread's
  lowest priority) it sets the start type back to disabled through the SCM
  and stops it (waiting out a start in progress), in process, with a WARN
  `UsoSvc held off (dasio#158): ...`; a reset after a check waits for the
  next one (up to 10 min). No task is installed for it. FOH's hand-made
  `\dasio-usosvc-off` goes only after the dsg reboot proof on #158.
  Another service Windows resets by itself goes on `hold::HELD` (only
  through a reviewed code change, never from a profile) with the same
  `Start` in the baseline (a test keeps them equal). Held since 0.1.130:
  DoSvc (Delivery Optimization) at 4 too: on FOH 18.11.2026 05:03 CET an
  SPP start was followed by UsoSvc set to automatic and DoSvc's `Start`
  4 -> 3 by a direct registry write (no SCM 7040, so look at the profile
  check's drift line, not only 7040) (dasio#26). DoSvc is a protected
  service (`sc qprotection DoSvc`: WINDOWS LIGHT): the SCM refuses its
  start type even to SYSTEM ("Access is denied. (os error 5)", dsg 0.1.130),
  so the hold writes a refused start type to the service's registry
  `Start` (0.1.131, `hold::registry_fallback`); a protected service may
  also refuse the stop. Prove a held service on dsg first: set its `Start`
  by hand, wait for the next check (10 min) and read the "held off" line
  before deploying to FOH or mbc. install.ps1's `gpupdate /force` (for
  the QoS policies) removes Defender's `DisableAntiSpyware` policy value on
  mbc (24H2, a Local GPO Registry.pol with QoS entries): the install applies
  the profile again after it (0.1.132, dasio#24) and refuses on exit 2;
  a drift seen only in the service's first check after an install points
  at that refresh. Since 0.1.152 the baseline's `DisableAntiSpyware`
  accepts an absent value (`absent_ok`): a Group Policy refresh at boot
  removes it too, and current Defender ignores it (real-time protection
  stays off through `Real-Time Protection\DisableRealtimeMonitoring`; dsg
  19.11, no Defender state event while it was absent, dasio#120). Windows Update still
  works: dasio's update runs (`wu.ps1`, dasio#109) use the Windows Update
  Agent API through `wuauserv` (manual start), not UsoSvc (mbc 13.11: 5
  updates installed with UsoSvc disabled and stopped). Never hold
  `wuauserv`.
- Process Lasso can migrate its ini at start: the `Version` key changes and
  new default keys appear. Diff the ini against the newest backup dasio
  made before a Lasso change (`prolasso.ini.bak-*` / `prolasso.ini.before-*`
  next to the ini). Every rule line unchanged: move the profile's expected
  `Version`. A rule line changed: restore it first (or, when the change is
  wanted, update the profile's entry for it in the same step), then move
  `Version`.
- The two Abletons on FOH (band and master) never start on their own after
  a reboot. The dasio session starts both itself; the launch commands are in
  its local memory (`foh-reboot-ableton-start`), not in the repo. It starts them
  NOT elevated (through explorer.exe, never a direct start from the elevated
  remote shell): an elevated Live blocks fohmixer's hub from its windows
  (17.11.2026; the profile reports it as `process ... integrity: high`).
  Then it
  checks that the band Ableton is attached to its dasio instance
  (`attached=1` in the instance log) and that Lasso's affinities hold.
- **A mixer on the Yamaha card that is no Live** (`mm-mixer.exe`, master-mixer, on FOH's CPUs 8-15 since 1.1.2027, dasio#410):
  `reboot-daw-pc.ps1` ends it by its own order (`quit-mixer.ps1`), its task starts it again within a minute. An entry goes by the
  name alone: every process of that name gets its CPUs and class about 0.1 s after its start, a helper run at low priority too.
- **dsend's class is not the same on every PC**, and dstack decides it: normal on FOH (never before the Live sets, dstack issue 675), high on
  songs-snv since 2.1.2027 (dstack issue 750). MMCSS is off, so its sound threads stand at 10 in the class normal; Arena (high, 93 threads
  at 13) took CPUs 4-11 from them for 0.04 to 0.2 s each time it read in a composition.
- **Windows 10 swaps out a DAW's idle memory** (FOH 23.12.2026, 19044, dasio#22). Every page a program has not touched for about
  100 s goes to the swap file, however much RAM is free: 20.3 GB of band Live became 7.7 GB in 5 minutes with 46 GB free, and
  after hours of file reads a song's start waited for the disk (21.4 ms, 7 blocks). A working-set minimum, even a hard one, does
  not stop it. What does: a swap file with no room, `PagingFiles` = `c:\pagefile.sys 16 32768` (it may grow when RAM really runs
  out; no swap file at all would crash a Live that has grown to 65 GB). Crash dumps then need their own file, `DedicatedDumpFile` and
  `DumpFileSize`. It holds from the next boot; `Win32_PageFileUsage` must then show 16 MB. The three entries are in FOH's site
  profile, not in the baseline: FOH is the only Windows 10 PC, and Windows 11 (mbc) keeps the memory.
- **More commit memory without a restart** (songs-snv, 31.12.2026, dcontroller issue 464: 1.8 GB of 23 free beside Resolume Arena):
  `NtCreatePagingFile('\??\E:\pagefile.sys', min, max, 0)` after `RtlAdjustPrivilege(15, …)`, the call of Windows' own dialog, adds
  a page file on another drive at once (0.4 s, no packet late); WMI and `PagingFiles` alone hold only from the next boot, so write
  both (`C:\pagefile.sys 0 0` = sized by Windows). A page file in use cannot be taken away before the next boot.
- **Every PC's site profile pins its power plan** (dasio#348): a `[[registry]]` entry for `…\Power\User\PowerSchemes`,
  `ActivePowerScheme`, with the plan's GUID (`powercfg /list`). `apply` activates it, `dasio-pc-keep` puts it back within 2 s
  (`pc-keep.log`: `kept the power plan`; after five times in 10 min it rests until those are over), and a profile without it, or with
  `check_only` on it, is a problem of the check. Without it the plan is whatever the last
  program chose: Process Lasso's gaming mode (`AutomaticGamingModeProcessPaths`) put songs-snv on Balanced when Resolume closed, and
  the card's audio came 6 ms after sending instead of 0.6. To try another plan, change the pin and run `dasio pc-profile apply`:
  the keeper only activates the plan, `apply` also writes the baseline's values into it.
- **"Display off" is standby on a PC with Modern Standby** (`powercfg /a` lists "S0 Low Power Idle" as available): the plan's display
  timeout starts it and the lock screen (System log: Kernel-Power 506 "Idle Timeout"). While a PC is locked Windows uses a second,
  hidden timeout of 30 to 60 s (`8ec4b3a5-…`, visible with `powercfg /qh`). The baseline holds both at 0, on mains and on battery.
  In that standby songs-snv's network receive also stood still for 5.4 ms every 5 s, 5-6 late packets each time (23. and
  24.12.2026, dasio#351; started and ended to the second with the display; what runs then is not traced yet).
  **Never switch a display off by command there**: on 25.12.2026 that put songs-snv to sleep with its network link down, so no wake
  packet reached it and somebody had to press its button. Since 1.0.6 the baseline takes Modern Standby away
  (`PlatformAoAcOverride` = 0, read at boot; until that boot the check says a reboot is pending, `pc_profile/standby.rs`). After it
  "display off" is only that: alex-nb stayed on the network through 90 s of it, and songs-snv through 22 min without a late packet,
  longest arrival 1.09 ms (25.12.2026). So the ban ends with a PC's first such boot; read `powercfg /a` before relying on it: S3 may appear there.
  A private notebook with its own lock (alex-nb) still locks with the display, and only a restart brings its desktop back.
- **Our PCs never stand at the password screen** (owner, 24.12.2026, dasio#352): the baseline holds the console user's
  `DelayLockInterval` at 0xFFFFFFFF (Windows 11 sets 900 s where there is Modern Standby) and `DisableLockWorkstation` at 1, and
  checks `AutoAdminLogon`. A key under `{user}\` (from 1.0.2 on; older versions report it as unreadable) is the hive of the user at
  the console: `apply` sets it and the check reads it only while somebody is logged on there. Both commands say so when nobody is;
  the service's own 10-minute check does not. Windows answers who that is with `TermService` stopped too, as on all our PCs.
  Somebody's private notebook (alex-nb) keeps its lock only if its site profile has its own entries for these two keys **before**
  1.0.2 is installed there: `apply` keeps no old values. Without a login by itself it also needs its own `AutoAdminLogon` entry,
  with `check_only = true` (a site entry does not take that over from the baseline).
  Not held, since none of our five PCs has them (read 24.12.2026): a screen saver with a password, `InactivityTimeoutSecs`.
- **Windows 11's Explorer waits up to 30 s for an idle PC before EACH program of the user's start list**: on a busy songs-snv a
  program came 4 min 50 s after the logon. `{user}\Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize`, dwords
  `WaitForIdleState` 0 and `StartupDelayInMSec` 0 (site profile there since 1.1.2027): all there 17 s after the boot.
- **A program that shows the mask "all CPUs" still runs only on the CPUs that are not reserved** (`ReservedCpuSets` holds 2-31 on
  FOH, so 0-1 are left), unless it has its own mask or asks for CPU sets. dstack's
  trial of dsend on CPUs 0-1 (24.12.2026) therefore changed nothing: it had been there before. Late wakes of such a program come from
  the crowd on those two CPUs, not from a DAW's threads. The cure on FOH was the class: `dsend.exe` and `dlisten.exe` above normal =
  their media threads at base 12, a few engine restarts an hour; at base 10 about 10 a minute (dasio#401, 1.1.2027). `/api/losses` does not
  count dlisten's `output_gaps` (only its own log does): its output thread `cpal_wasapi_out` has no raise (dstack issue 737). The normal class of #345 and
  #350 was to keep them behind master Live's workers (base 11); held on 0-1 they cannot reach those.
- **Level 15 does not protect a sound thread on processors 0-1** (mbc, 26.12.2026, dasio#24, dstack issue 696): Windows lends level 15 to any
  program that got no processor for about 5 s, for a time slice, and equal levels do not interrupt each other. In a trace a PowerShell of base
  level 6 had processor 0 for 21.7 of 28 ms (`newPri` 15, `newWaitTime` 315 ticks) and a sound program slept 9.4 ms.
  Several level-15 sound threads on 0-1 also queue behind each other while a level-6 program runs on the other CPU: Windows does not move a
  thread it has queued (21.6 ms, second trace). So a sound program that is
  not in the realtime class gets processors with room (0xFF0 beside Live), never 0-1; dasio and dsync run above 15 and are not hit.
- **A USB Dante card shares its interrupts between all CPUs of its set** (mbc, 26.12.2026, dasio#24): Windows moves them to the
  other CPU whenever the first is busy, and a stop of either one stops the card. At once, with no restart: `powercfg
  /setacvalueindex SCHEME_CURRENT SUB_INTSTEER MODE 5` (all on CPU 0; 6 = CPU 1; 0 = default), the same with `/setdcvalueindex`,
  then `/setactive`. Only with the other programs off that CPU does it help: large files stopped the card in 14 of 19 fetches by
  default, in 2 of 5 with mode 5 alone, in 1 of 9 with mode 5 and `others_affinity` on CPU 1. It does not end the stops:
  20 minutes of transfer with the card alone on 0 still had ten of 0.8-1.8 ms (28.12.2026). Those come from the filter's own DPCs
  (`ndis-pacer.md`, "The card's own threads").
  mbc since 28.12.2026, 08:11 CET (Live closed, zbynekdrlik/smixer#9): the card alone on 0 (both `SettingIndex` 5 in the site
  profile), `others_affinity = "0xC02"` (1, 10, 11), dasio 2-3, smixer's mixer 4-9; what has no sound starts with `/affinity C02`.
  The keeper moves only programs that still run on every CPU: after a change move those on the old mask by hand (or restart).
- **A click on Windows' quick settings (network, sound, at the clock) stopped a Dante card** (songs-snv, 1.1.2027, dasio#396): it
  starts the VPN service `RasMan`, and each start costs packets 50-170 ms later (0.2-8 ms). Off in the baseline since 1.0.41. The
  same click opens the camera and the device panel, so Windows' camera log names the moment but not the cause: start a suspect on
  purpose, alone, before it is switched off (`Get-Process` with its `StartTime` shows which service began in that second).
- **A CPU at 100 % in the power plan still drops its clock** (FOH's 7950X, 23.12.2026, dasio#22). Beside a song it took band Live's
  chip (CPUs 16-31) from 5.0 down to 3.2-4 GHz for 50-140 ms, 33 to 48 times in five minutes, deepest in the first 45 minutes after a
  boot. No event log line, no temperature limit (77 °C), no other program: every thread there just needs 1.6 times its CPU time.
  See it with `dasio cpu-clock --cpus <the DAW's CPUs> --seconds 300` beside a playing set. The cure is a highest clock a little under
  the usual one: `powercfg /setacvalueindex SCHEME_CURRENT SUB_PROCESSOR PROCFREQMAX 4850`, then `/setactive SCHEME_CURRENT`, held in
  FOH's site profile as the plan's `ACSettingIndex` (subgroup `54533251-…`, setting `75b0ae3f-…`). A lower cap (4700) made the longest
  block at a song's end worse (6.3 instead of 5.6 ms on average), so measure both ends before choosing.

## CPU sets on a PC with a timer-waiting device (mbc)

- mbc's dasio runs `timing = "normal"`: no spin, timers for the whole wait.
  On 14.11.2026, `pump_cpu = 2` and `rx_cpu = 3` inside a Lasso set of
  CPUs 2-3 made its pump wake ~31 ms late about 300 times an hour. Each
  late wake re-bootstrapped the engine and dropped ~12 blocks
  (`cause=late`, `missed=12`). Removing the two keys, so the threads float
  on the process's CPUs, brought it to 0 in 30 min (dasio#24).
- So on such a PC, give the process its CPUs with Lasso and pin no thread.
  FOH's thread pins (pump/rx/io) belong to its spinning real-time profile.
- After any CPU change, count `engine pump lost` lines per hour by
  `cause=` before and after, not only network loss.

## The full fold and what must not exist (dasio#128, owner 16.11.2026)

- The baseline holds EVERY non-site key of FOH's and mbc's profiles, not
  a hand-picked subset (it had 72 entries while FOH's file had 235; dsg,
  set up from it, still ran Defender, Edge's updater and 216 tasks).
  `pc_profile/tests/fold-keys.txt` lists those keys with generic names; a
  test fails when the baseline misses one. A new proven key on any PC: the
  baseline AND the fixture, in the same step. Site only (stays in a PC's
  file): the active plan's GUID, `dasio-N` ImagePath/Start, the adapter's
  subnet, a literal `Enum\PCI` path, CPU masks the layout gives, Lasso
  rules naming site exes (DefaultPriorities, DefaultAffinitiesEx, ...),
  Lasso's `Version`/`DefaultsLevel`, other tools' tasks, the disk floor.
  The classification table is on dasio#128 (16.11.2026).
  Committing baseline `[[ini]]` lines trips the secret-staging hook
  (`key = '...'` reads as a credential): it is a Lasso key name, commit
  with `# airuleset:secret-ok Process Lasso ini key names`.
- Defender: Windows will not uninstall it, so the baseline holds FOH's
  whole policy set off (`Policies\Microsoft\Windows Defender`); its
  `WinDefend` Start 4 is `check_only` (Windows 11's self-protection
  refuses the write, mbc 10.11), so it stays a WARN there until set by
  hand with Tamper Protection off.
- An unreadable ini file (no Process Lasso) is ONE problem naming how many
  keys it holds, not one per key; `apply` plans one write for it.
- `[[absent]]` entries name something that must not exist: exactly one of
  `exe = '<full path>'` (with `uninstall = ['<uninstaller>', args...]`,
  one `\*\` folder allowed: the newest version folder is run),
  `service = '<name>'` (only `pc_profile::absent::DELETABLE_SERVICES`:
  `sc stop` + `sc delete`; widen the list in code, under review, never in
  a profile), `task = '\<path>'` (a trailing `*` matches the rest of a
  name in that folder: Edge's task names end in a GUID). The check reports
  each one found (WARN + tray count, every 10 min); `apply` removes exactly
  what was found and prints each removal; what an earlier removal already took with it
  (EdgeUpdate's uninstaller removes its services and tasks) is fine; an
  exe still there after its uninstaller, or an uninstaller still running
  after 10 min (killed), is a FAILED line. Tasks are read from
  `System32\Tasks` (no process), so the bridge's in-process check covers
  absences too. A site profile with `[[absent]]` needs the first dasio
  after 0.1.113 (the one shipping it): an older one refuses the whole
  profile.
- Between two installs the keeper removes it (1.0.29+, dasio#389, `pc_profile::absent_hold`): a minute after its start and then every 5 min
  it looks for the entries' services and tasks, and for the exe of an entry with a `remove_dir`; `pc-keep.log` says `it came back and is
  removed: ...`; at most 3 looks an hour remove something, a removal that failed waits an hour. An exe without `remove_dir` (the browser) is left to `apply`: its
  setup must not start beside a show. Why it is needed: Windows' repair service (`WaaSMedicSvc`, `C:\Windows\Logs\waasmedic`) puts Edge's
  updater back every week or two at no fixed time (`brand=WAAS`; dsg 29.12.2026, mbc four times in five weeks), and sets its own Start
  back from 4 whenever it works: turning it off does not help.
- The baseline removes Edge (`setup.exe --uninstall --msedge
  --system-level --verbose-logging --log-file=... --force-uninstall`),
  EdgeUpdate (`/uninstall`), its services edgeupdate / edgeupdatem / MicrosoftEdgeElevationService and
  its two task families and `\MicrosoftEdgeUpdateBrowserReplacementTask`
  (Edge's MSI install adds it, dsg 17.11.2026). EdgeUpdate's `/uninstall`
  exits 0 but keeps
  itself while WebView2 (`EdgeWebView`, which stays, owner 16.11) is
  installed (dsg + mbc 16.11), so its entry names a fallback (0.1.117+):
  `remove_dir` (the exe's own folder, only one on
  `pc_profile::absent::REMOVABLE_DIRS`, a parse error otherwise; widen it
  in code, under review) and `stop_processes` (exe file names, stopped
  only while their image is inside that folder). When the exe stays after
  the uninstaller, `apply` prints a `fallback for ...` line, stops each
  named process (`fallback: stopped|left ...`), deletes the folder
  (`fallback: deleted ...`) and looks again; the exe still there is a
  FAILED line. Its tasks and services go by their own entries, which run
  after it.
- Edge's setup refuses `--uninstall --force-uninstall` on Windows 10 LTSC
  (FOH 17.11.2026, EdgeUpdate's log: "Edge not uninstallable per regional
  policy", though FOH's device region is SK and
  `IntegratedServicesRegionPolicySet.json` lists SK: the EEA uninstall is
  Windows 11's). So Edge's entry names `before_uninstall =
  ['HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdateDev\AllowUninstall']`
  (0.1.124+): `apply` writes it (REG_SZ "", the value the known removers
  write) right before the uninstaller, only while the exe is there,
  printing `before the uninstaller of ...: set ...`. Only a value on
  `pc_profile::absent::PRE_UNINSTALL_WRITES` (key, name and data in code;
  widen it under review, a parse error otherwise). The value stays after.
  Even so setup refused on FOH ("Not a Windows caller", `Uninstall was
  blocked for this product: 532`): its `edge_install_util` allows the
  uninstall only when setup's PARENT process is `dllhost.exe` in Windows'
  own folder (log: `Parent process: ...`, `Uninstall allowed: Windows
  caller`). So the entry names `windows_caller = true` (0.1.125+, exe
  only): `apply` copies `%SystemRoot%\System32\cmd.exe` to
  `%SystemRoot%\SystemTemp\dllhost.exe` (another file there is refused,
  never overwritten; a byte-equal copy a killed apply left is replaced),
  runs `dllhost.exe /d /v:off /c ""<setup>" <args>"`
  (`pc_profile::absent::caller_command`; an uninstaller or argument holding
  `" & | < > ^ % !`, a newline, or an empty or spaced argument is a parse
  error), deletes the copy (also after a failed run; past 10 min the
  caller's tree is ended with `taskkill /T /F`) and looks again. The glue is
  `pc_profile/windows/exe.rs`
  (FOH 17.11.2026: Edge 156 removed, exit 20, a few in-use files left in
  the version folder). Refused on FOH 17.11 and not worth retrying: an
  empty `windir` ("No windir environment variable found", he3als's method
  2), a setup.exe copy under `C:\Windows\Temp`, a SYSTEM cmd.exe from
  System32. Not needed: the placeholder `SystemApps\...\MicrosoftEdge.exe`,
  a region change. Setup's reason is in
  `C:\ProgramData\dasio\msedge_installer.log` (`--verbose-logging
  --log-file`; without `--verbose-logging` setup logs nothing).
