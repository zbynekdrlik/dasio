---
paths:
  - "scripts/**"
  - "crates/dasio/src/run.rs"
  - "crates/dasio/src/turnaround.rs"
  - "crates/dasio/src/bursts.rs"
---

# Working on the production PCs

Owner rules from dasio#1. They hold for every change on a PC running dasio.

- **Latency is per receiver.** Judge lateness against each receiver's own
  latency, never against one global value.
- **Read Dante state yourself.** Use netaudio or dcontroller before asking
  anyone.
- **One change per step, judged part by part.**
  - Read `health.ps1` (or the same counters) before and after each change.
  - Have the rollback ready before the change.
- **A "stable" report covers each PC's DAW too.** Report its process,
  `attached=1` and the DAW turnaround, not only the service.
- **Soaks follow a real service.**
  - A song plays out, the DAW stops, there is a calm pause, then the next
    song.
  - No jumping between songs while recording.
- **Jobs started through the remote MCP shell:**
  - start them detached, with no output redirects. A `Start-Process
    -RedirectStandardOutput` job on mbc (9.11.2026 23:21Z) left every
    later MCP call to that PC timing out for hours. Redirect inside the
    job's own script instead (`*> file`);
  - set their priority class yourself, because they start at BelowNormal;
  - write their result to a file.
- **A program with a window never starts from the MCP Shell.** Start it
  with the App tool, which runs it detached in the user's session, and
  expect an elevation prompt for a vendor tool. On iem-snv (10.11.2026)
  Realtek's 8169DiagV2.exe started from the Shell left remote control
  unreachable from 13:36 to 17:48Z, until someone logged in at the desktop
  (over RustDesk). The PC itself and its network stayed up.
- **A network change on a PC with one NIC** (VLAN, binding, IP) runs inside
  one detached dead-man script. The script makes the change, then undoes
  it unless a `keep` file appears within N seconds. Create `keep` only after
  an MCP read through the new path works. Never guess health from "the
  gateway answers": a router answers over any leg. Never create a VLAN in
  Realtek's GUI (8169DiagV2): on iem-snv (10.11.2026) a VLAN added there,
  with a gateway-ping watchdog, unbound TCP/IP from the base adapter and
  cut the PC off for the night. The Realtek NDIS driver itself under an
  EXISTING VLAN adapter keeps the base's bindings (songs-snv 18.12.2026,
  the driver swapped under a dead-man, `pc-profile.md`). `install.ps1
  -NicDriver` rolls back by itself on any miss it sees, where that moves
  only NICs it recorded (else it leaves the rollback to the dead-man), so
  it runs inside a dead-man too whenever the PC's remote path runs on a NIC
  the driver's INF matches (a second Realtek NIC takes the driver too).
- **Elevated work runs only what non-administrators cannot change**
  (dasio#28 E19).
  - A bundle goes to an admin-only folder before `install.ps1` runs. That
    script refuses any other place, because a folder made directly under
    `C:\` gives Authenticated Users Modify. Use this recipe:

    ```powershell
    $b = "C:\ProgramData\dasio\bundles\<name>"
    New-Item -ItemType Directory -Force $b | Out-Null
    icacls $b /inheritance:r /grant:r "*S-1-5-18:(OI)(CI)F" "*S-1-5-32-544:(OI)(CI)F" "*S-1-5-32-545:(OI)(CI)RX"
    ```

    Then put the bundle and the instance's config in `$b` (download, or
    copy from the user-side download), check `SHA256SUMS` there, and run
    `$b\install.ps1 -Config $b\device-<n>.toml ...`.
  - The bundle is the main run's `dasio-<sha>` artifact. Get its signed
    blob URL on dev1 with
    `curl -s -o /dev/null -w '%{redirect_url}' -H "Authorization: Bearer $(gh auth token)" https://api.github.com/repos/zbynekdrlik/dasio/actions/artifacts/<id>/zip`
    (`gh api -i` follows the redirect and shows none). On the PC, run
    `curl.exe -o $b\artifact.zip '<url>'` (FOH: `--limit-rate 1M`), then
    `Expand-Archive`. The URL expires about 10 minutes after it is made,
    so make a new one for each PC.
  - Fetch and check first, install at the announced time: after the
    download and the SHA256SUMS check, run the BUNDLE's `dasio.exe
    pc-profile check` (and `pc-profile instance-cpus --instance N --exe
    <exe>`) against the live profile: the new code's verdict with no
    restart (FOH 19.11.2026: 0.1.142's check and CPU step read before band
    restarted). The deploy.ps1 that installs later checks SHA256SUMS again
    and never downloads again: by then the URL has expired (a copy of an
    older deploy.ps1 that curls first fails there).
  - `install.ps1` keeps `C:\ProgramData\dasio` admin-only, with Users
    allowed to read. It refuses a link in that folder, or an item there
    that someone else owns or may change, and names it. Check it by hand
    and fix it there. Never do a recursive `takeown` or `icacls /T` there:
    it would follow a link someone planted.
  - Before `Add-Type`, an elevated ad-hoc script points `TEMP` and `TMP` at
    an admin-only folder, for example `C:\ProgramData\dasio\tmp` made like
    the bundle folder. `Add-Type` compiles into TEMP and loads the DLL
    from there.
- **Zero clicks is the requirement** (owner 9.11.2026).
  - Latency comes down only by removing the causes of the DAW's stalls.
  - Never trade reserve or buffer size for clicks.
  - `DAW turnaround` separates the two causes: `wake_*` is Windows waking
    the driver's thread late; `process_*` is the DAW's callback running
    long (dasio#22).
  - `max_us` well over both of them is a third case: several blocks in a
    row took longer than a period, and each waited for the one before. No
    single block is too long, yet together they use up the reserve
    (FOH, 23.12.2026: 7.7 ms with no block over 4.6 ms). There it was the
    CPU's clock: `pc-profile.md`, `dasio cpu-clock`.
- **One goal, one issue** (owner 9.11.2026). Nothing agreed lives only in a
  comment of another ticket.
- **A task that belongs to another project is handed over at once**, not
  filed here. That covers dstack, PCs dasio does not run, and the network.
- **Packet captures with pktmon:**
  - Start, restart and stop from one detached script, at fixed UTC times
    agreed with the peers that capture on the other end.
  - pktmon logs each packet at several stack components. Counts come out
    about 8 times too high; the times and ports are what matter.
  - `pktmon etl2txt` is huge (1.1 GB for 4 min of one audio flow). Use
    `pktmon etl2pcap`, pull the pcap at 1 MB/s with `curl.exe --limit-rate 1M -T`,
    and analyse it off the PC with tshark.
  - A remote-shell call ends after 30 s: run the conversion detached too.
- **Never run `install.ps1` straight from the remote shell.** The 30 s
  limit kills it midway. On dsg, 16.11, the old service was already removed
  when it died, and the bridge stayed down until a rerun. Write the bundle's
  `deploy.ps1` (install.ps1 with output into `install.log`, then
  `install.done`) and start it with a SYSTEM scheduled task whose trigger
  lies in the PAST: `Register-ScheduledTask -TaskName <task> -Action
  (New-ScheduledTaskAction ...) -Trigger (New-ScheduledTaskTrigger -Once
  -At (Get-Date).AddDays(-1)) -User SYSTEM -RunLevel Highest`, then
  `Start-ScheduledTask` (no locale date format). Poll for `install.done`,
  then `Unregister-ScheduledTask -TaskName <task> -Confirm:$false`. Never
  `schtasks /create /sc once /st 23:59` + `/run`: that task fires again
  that night. On dsg (17.11.2026 22:59Z) the b0127 and b0128 deploy tasks
  both re-ran, `install.ps1` ran twice in parallel, and b0128's bundle
  config replaced the live one (32 converter taps back to 48, dasio#120).
  A bundle folder can already exist from an earlier deploy with an old
  `install.done` (mbc bundles\b0182 had one from 13.11): delete
  `install.done` (or use a fresh folder) before starting the SYSTEM task,
  or the wait for it ends at once while install.ps1 still runs
  (28.11.2026).
- **Reboot or shut down a DAW PC only through `scripts/reboot-daw-pc.ps1 -Mode Restart|Shutdown`** (dasio#28,
  in every bundle). It runs `quit-live.ps1` first, which closes each Live window like the X button and never kills.
  Exit 2 = Live shows its save dialog: answer it by the save rule (Don't Save after tests), then run again.
  Then `quit-mixer.ps1` ends the hall's mixer (`mm-mixer.exe`, dasio#410); one that does not end stops the restart (1).
  Never a bare `Restart-Computer` / `shutdown` while a Live runs (owner 6.12.2026: a repeated fail).
- **Work in the band's or the master's Ableton only under dcontroller's lock for it** (owner 28.12.2026, dasio#382):
  close, start, drive, a load test with songs, and any install or restart of the PC they run on (that one takes both).
  `DCONTROLLER_URL=… scripts/work_lock.py --reason "…" --minutes N band-live master-live -- <command>` takes them, stops
  the command when a person or an event takes one, and gives them back; `--held band-live && <step>` for a step by hand,
  `--wait-free MINUTES band-live` to wait. The lock says who may work there, not that the set is saved: before a close
  without saving, a written word that nothing of the engineer's is lost by it.
- **Close Resolume Arena before a reboot** (the songs PC, 19.12.2026): with a composition running, `shutdown /r`
  waited 4 minutes on its "Do you really want to quit?" dialog, and the PC's remote agent was already gone. Arena
  starts again by itself after the logon with the same composition, but with nothing playing: trigger the column that
  ran before. Its process ends only about two minutes after Quit (songs-snv, 1.1.2027).
- **A PC where no program starts or ends any more** (the songs PC, 24., 25. and 28.12.2026, dasio#351): first look at
  dasio's counts line. `attached=1` with `ack` standing still and `late` rising by every block = an app that does not
  answer: it hangs, is being ended and cannot finish, or is gone without letting go (only the driver clears the flag, so
  a crash leaves the same line on a healthy PC; ListProcesses says which). Before 1.0.23 dasio then kept a processor for
  itself: the pump waited for each block without yielding, and a closing program with graphics contexts has to run on
  every processor (`KeFlushQueuedDpcs`) under a lock of the graphics kernel. Cure there: `KillProcess` on
  `dasio-<device>.exe`; on 28.12. all 86 waiting programs were gone within 2 s, dasio was back in 4 s, no reboot. From
  1.0.23 the wait yields once the app is behind (`bridge/patience.rs`, `wait_gives` in the counts line).
  - Read such a PC with the agent's calls that start no program: ListProcesses, NetConnections, FileRead, FileList,
    FileDownload, RegRead, GetSystemInfo, Snapshot. Shell, EventLog, ServiceList, TaskList and App each leave one more hung
    process. Windows' event logs are readable as files (`FileDownload` of `winevt\Logs\...evtx`, python-evtx).
  - After the agent's `SelfUpgrade` the old server goes on answering for about a minute (65 s on FOH, 29.12.2026): an
    answer proves nothing, only the new version in it does.
  - Kernel dumps are read on the PC itself (`cdb` with Microsoft's symbols, SYSTEM task, idle, on the DAW's last CPUs, never
    while it plays to people), never copied off it.
- **Band Live's long block at a jump (5.3 ms of 7.8) cannot be cleaned out of the set** (FOH, 24.12.2026, dasio#22, eight copies
  measured): not the 30,000 clips of other songs (22.12.), not the tracks' 38,033 automation points, not the time signatures, not three
  quarters of the tempo points. Only a set without any tempo change is about 1 ms faster, and the songs need theirs.
- **Quit Live before a reboot of a DAW PC** (save first only when the set must be kept, else Don't Save).
  `Restart-Computer -Force` kills a running Live, and at the next start Live asks "Live unexpectedly quit ...
  recover your work?" before it opens the device (mbc 6.12.2026: the set waited 5 min on that box). Decline
  it (owner 25.11: a set opens exactly as saved). Live ignores a UI Automation Invoke on that box's "No":
  click it with the mouse. Read Live's `Log.txt` (local time) for `GetAsioData: InChannels` afterwards.
- **After a band Live restart on FOH, check AbleSet** (dasio#22, 6.12.2026). AbleSet's handshake with a Live that
  is still loading can time out (`Command took longer than expected`, 42 s), and AbleSet then stays at
  `Waiting for project path to exist...` for good: no web API, no OSC, no setlist (FOH: 17:29Z-20:06Z). Read
  `http://127.0.0.1/api/setlist` on FOH once Live has loaded; if it refuses, stop AbleSet's main process and
  start `AbleSet.exe` again (App launch, the user's session). Never click in its window.
  FOH's `Start FOH.ahk` (Desktop, by App launch) asks first (10 s, then it goes on), opens the saved set and
  starts AbleSet 90 s after Live. Since 29.12.2026 it checks the setlist itself and starts AbleSet again when it
  has no songs, three starts at most (fohmixer's change, issue 355 there): judge AbleSet by the last line of
  `start-foh-ableset.log` in the user's temp folder, up to 5 min after the launch, and do not stop it before.
- **`ListProcesses` can name a program by a dead one's name** (29.12.2026, remoteos-mcp issue 222): band Live stood
  there as `dsend.exe`. Never kill by a PID from that list; `pc-keep.log` has Live's real PID (`started`, `kept`).
- **Move band Live from dev1, with nothing started on FOH** (dasio#22, 22.12.2026). AbleSet listens for OSC on
  UDP 39051 from the network: `/subscribe <my ip> <port>`, `/setlist/jumpToTime <beats as float>` (exact),
  `/global/isPlaying`, `/global/beatsPosition`. `/setlist/jumpToSong N` counts the ACTIVE setlist
  (`/setlist/songs`), while `/api/setlist` lists every song of the set, so their numbers differ.
  - Another set in the running Live: Ctrl+O, type the path, Open, "No" at the save question; about 1.5 min.
    AbleSet's window stays on top of Live's file dialog, so read the name field (`WM_GETTEXT`) before Open.
  - `remoteos-call get` takes text of 10 MB but binary files only up to about 6.5 MB: split a trace or a set.
  - alex-nb refuses `put` (31.12.2026), `get` works: `airuleset.py share --private <file>` here, `Invoke-WebRequest` of its LAN address there.
- **An uninstalled instance leaves the PC's profile first** (dasio#290, 22.12.2026). FOH's `pc-profile.toml` still
  held `Services\dasio-2` (`ImagePath`, `Start`), so the next profile check wrote the removed service's key back.
  Take its `[[registry]]` and `[[process]]` entries out, uninstall, then read `Test-Path` on the key.
- **Restart FOH as a shutdown plus Wake-on-LAN, never a warm restart** (dasio#26, 28.11.2026). At its RAM's
  EXPO speed (DDR5 6000, which the owner keeps: "neakceptovatelne zhorsit pukanie") a warm restart
  (`Restart-Computer`, `shutdown /r`) hangs in memory training (debug LEDs cycling, fans on) until someone
  powers it off; a cold boot works. So: quit both Lives, `shutdown /s`, wait until it is OFF (a ping that
  stops answers long before; ~2-3 min), then send `scripts/wol.ps1 -Mac <FOH's Dante NIC> -Broadcast
  <its subnet's broadcast>` from mbc (a copy lives in mbc's `C:\ProgramData\dasio\tools`). FOH was up 14 s
  after the packet. Needs the NIC's `*WakeOnMagicPacket` and `S5WakeOnLan` at 1 (baseline) and BIOS Wake on
  LAN on with ErP off (F42e defaults). `shutdown /r /fw` (into the BIOS) also fails with 203 now and then:
  run it again.
- **A BIOS update resets Secure Boot to on** (FOH F42e, 28.11.2026; songs-snv, 22.12.2026, by Lenovo Vantage on
  its own schedule, dasio#329: held off by dasio 0.1.237+; look for a maker's updater on every new PC): Windows then ignores `testsigning`,
  `bcdedit` shows it absent, and the device refuses to start (must-have). Disable Secure Boot in the BIOS,
  `bcdedit /set {current} testsigning on`, boot again. Q-Flash inside the BIOS menu froze on FOH; Q-Flash
  Plus (stick in the rear BIOS port, `GIGABYTE.bin`, the button with the PC off) flashed it.
- **Before any restart, close the open apps** (Resolume, Ableton: their own quit, saved), then restart, then compare
  `LastBootUpTime`. `shutdown /r /t 0` without `/f` waits for an app's save prompt and can be refused (System 1073):
  the PC still answers and looks "back" (songs-snv, 22.12.2026, dasio#329).
- **A stopped service is not an exited process** (dasio#28, PR #257): `Stop-Service` + `WaitForStatus('Stopped')`
  waits for the SCM state only; the exe can stay open a moment longer (CI 46089759633: `The process cannot access the
  file ... dasio.exe because it is being used by another process`). install.ps1 reads the service's PID and start time
  before the stop (`Get-ServiceProcessInfo`), waits for that process to end (`Wait-ServiceProcessExit`, bounded), and
  copies through `Copy-FileRetry` (sharing/lock violation and access denied only, 10 tries, logged). Any new copy of a
  file a service runs goes through them; `scripts/test_install_ps1.py` guards it.
- **An update of a PC is finished only after two checks there** (owner, 24.12.2026: "na co si to vsetko robil ked si to
  neotestoval?", dasio#357; a notebook ran a day on the old driver file behind a new service):
  1. The DAW has the new driver loaded: `Get-Process <DAW>` -> `Modules` -> the hash of the `dasio_driver.dll` it really
     holds against the bundle's. `install.ps1` moves a held file aside, so the DAW needs one restart after it.
  2. The load test: Live's own test tone at -70 dB and its CPU Usage Simulator at 80 % for four minutes, then every column
     of `counters-<date>.csv` but `waited` at 0 (about 225,000 blocks at 64 frames). Note Live's values before and put them back.
     The simulator does nothing while the tone is off (FOH 25.12.2026: block time 1.25 ms without the tone, 2.67 with it), and
     the tone goes to every output of the set: on the FOH PC and mbc only in a slot agreed with the rig, volume set before "On".
- **An advanced script's param() default never reads `$PSScriptRoot`** (FOH 28.11.2026, PR #258): with
  `[Parameter()]` or `[CmdletBinding()]` in its param block, Windows PowerShell 5.1 leaves `$PSScriptRoot`
  (and `$PSCommandPath`) empty there, so trace-run.ps1 under its SYSTEM task failed at `Join-Path` (`Cannot bind
  argument to parameter 'Path' because it is an empty string`), while a plain script's default works. Default to ''
  and set it in the body; `PowerShellHygiene` in scripts/trace/test_trace_tools.py guards every repo .ps1.
- **install.ps1's real-PC steps never run on CI** (dasio#298 review): CI installs with `-TestClock`, which skips the
  whole filter/network/baseline/NIC-driver block, so its Rust tests only match the script's text. A new Windows read
  there (a `Get-PnpDeviceProperty` key, a registry path) also gets a runtime check in `scripts/ci-service-test.ps1` on
  the runner's own adapter (the NIC driver step's two PnP reads are there), or it is first proven on a PC by running
  the bundle's lines in the "fetch and check first" step. Reads that are more than a line go into a bundled file
  install.ps1 dot-sources and the runner runs as shipped: the NIC driver step's guard, `scripts/nic-driver-guard.ps1`
  (`pc-profile.md`), whose every function `scripts/test_install_ps1.py` requires on the runner. Text tests: pick
  needles unique in the whole file (`if ($vlan -ne "0") {` also matches the filter step's `$tagged = ...`).
  The guard's decisions run on dev1 too, without Windows: a pwsh 7 tarball unpacked in the scratchpad, a script
  that defines the cmdlets it calls as functions (Get-NetAdapter, Get-PnpDevice, Get-WindowsDriver, `pnputil.exe`)
  and a PS class `DasioNewDev`, then dot-sources the guard. Stub `Get-Date` and `Start-Sleep` on one fake clock,
  else every case that ends `NOT back as before` spins its 60 s wait for real (PR 316: 18 cases in seconds).
- **A script that loops forever is never run in the MCP shell's foreground**: the call times out after its limit
  and leaves the script's side effects (trace-run's `wpr -cancel` cancelled the hand-run ring, 28.11.2026). Start it
  detached with output to a file, or through its task.
- **Remote-shell gotchas (dsg, 17.11.2026):** `& script.ps1` is refused
  (script execution disabled): run a helper with `powershell -NoProfile
  -ExecutionPolicy Bypass -File <ps1>`. A config written with PS 5.1's
  `Set-Content -Encoding utf8` gets a BOM: write TOML with
  `[IO.File]::WriteAllText(path, text, (New-Object Text.UTF8Encoding $false))`.
  For a soak, the MCP `Wait` tool caps at 300 s (use 240) and several
  `Wait` calls in one message run at the same time: send them one by one.
  A SYSTEM task whose script cannot parse ends with LastTaskResult 1 and
  writes nothing, not even its first log line (songs-snv 18.12.2026:
  `"not on $ndVer: forcing"` reads `$ndVer:` as a drive-qualified name,
  `InvalidVariableReferenceWithDrive`; write `${ndVer}:`). CI parses the
  repo's own scripts (`kernel-trace.md`, job `ps-parse`). Parse-check a
  script that is not in the repo on the PC before its task,
  in the engine the task runs (`powershell.exe`, 5.1: pwsh 7 accepts `??`,
  `?:` and `&&`, which 5.1 refuses), with the script's absolute path:
  `$e = $null; $null = [System.Management.Automation.Language.Parser]::ParseFile('C:\...\x.ps1', [ref]$null, [ref]$e); $e`
  (empty = it parses). Check `$PSVersionTable.PSVersion.Major` is 5
  first, or put the line in a `.ps1` and run it with `powershell.exe
  -NoProfile -ExecutionPolicy Bypass -File <ps1>`.
- **A dasio PC on two networks: layout A, everywhere** (owner 16.12.2026
  and 18.12.2026, dasio#296: "vsade kde ma byt dante vlan tak musi byt ako
  70 a obsluzna siet bez taggov"): the service LAN untagged on the physical
  NIC, Dante tagged on VLAN 70 on a VLAN adapter; dstack sets the VLAN and
  its rules up. Never propose another layout for a PC. dasio_pacer goes on
  the PHYSICAL NIC (it cannot bind to a Realtek Virtual Adapter, no
  binding row exists) and tags dasio's frames since 0.1.210 (dasio#151);
  `iface` is the VLAN adapter, the profile's `nic_guid` the physical NIC.
  `dasio tx-nic --ip <Dante address>` says which NIC and tag the start
  would use. The Realtek NDIS driver (rt640x64) runs under it
  (`pc-profile.md`, the `[[nic_driver]]` entry: songs-snv 18.12.2026).
  dsg (read 18.12.2026) has no LAN VLAN: its Dante NIC is a Dante-only
  port (static address, its own gateway) beside its SoundGrid port (no
  IP), both on rt640x64 10.79.50.1003.
  A Realtek VLAN adapter takes a new random MAC at every restart of the
  base NIC (dsg 18.11.2026, dasio#184), so a DHCP lease on it is not
  stable: give it a STATIC address outside the site's DHCP pool, switched
  with a dead-man, keep written through the new address. Opening
  Realtek's 8169DiagV2 window resets the base NIC twice (~5 s link drops
  each). Dante Virtual Soundcard cannot use a Realtek VLAN adapter at all
  (its interface list offers only the physical NIC), so DVS does not run
  on a layout-A PC (resolume-pp 18.11.2026: DVS stopped after a move to
  its Dante VLAN adapter; owner: no DVS at PP).
- **An install run as SYSTEM writes SYSTEM's own HKCU** (`HKU\S-1-5-18`,
  which no one logs on with). Anything per-user it sets (dtray's Run value)
  needs a machine-wide place instead: dtray's autostart is one HKLM Run
  value since 0.1.149 (dsg never started dtray at logon before, dasio#211;
  a second dtray in a session exits at once, dtray's mutex `Local\dtray`).
  Never `New-Item -Force` an existing registry key: it drops the key's other
  values.
- **A long remote job** (an installer, dante-leg.ps1, a network change)
  runs as a SYSTEM scheduled task, or with an MCP Shell `timeout` large
  enough (the fleet Shell takes any timeout; a 120 s value cut dsg's
  dante-leg.ps1 run midway, 18.11.2026).
- **A deploy script and its way back are tried first on the throwaway Windows** (`sudo -n /usr/local/sbin/dasio-winci
  start|status|stop`, 90 minutes; stand-ins for `dasio.exe` and `install.ps1`, its adapter renamed, one run told to fail).
  On 1.1.2027 that found two faults no reading had (dasio#408):
  - `2>&1` or `*>` on a child `powershell.exe` under `$ErrorActionPreference = 'Stop'` ends the script at the child's first
    line on stderr. Set `Continue` inside that function and judge by the exit code.
  - The dead-man and the script's own way back ran together: a second `netsh advfirewall import` fails with "file already
    exists", and while one runs the rules are gone. The way back takes a global mutex.
- **A GitHub artifact reaches a PC through its signed blob URL.** Get the
  302 `Location` of `/actions/artifacts/<id>/zip` with the gh token. It lives
  about 10 min. Download it on the PC and check every SHA256SUMS line. The
  file-drop share is behind Cloudflare Access, so a PC gets its login page.
- **A device's service restart re-makes every receiver's flows from it.**
  On band that is iem-mixer's return channels and more; on mbc it is
  stream-obs. Before a band restart, tell camera-box and fohmixer; before
  an mbc restart, tell camera-box and fohmixer. Give a UTC time and keep to it.
  songs-snv is shared with wall-songs, which builds the Resolume replacement there: no install, restart or
  measurement on it without telling wall-songs first (owner, 22.12.2026).
  fohmixer works on mbc too (Live installs and updates, sets): announce every
  mbc change to it first (reboot, service restart, Live start or stop, CPU
  affinity, NIC) and ask what it is doing there. On 14.11.2026 mbc Live was
  closed for a Live setup while dasio worked on the PC, and the stream went
  silent with neither side knowing why.
  iemmixer wants no notice of a routine band service restart (~5 s gap,
  11.11.2026): it asks for the times when its gate sees a gap. Tell it
  about a FOH PC restart and about any change on dasio's Dante side
  (channels, latency, device name).
- **After a restart, check that the flows came back in the device's own
  log.** dcontroller can be down: on 10.11 its host lost its Dante address
  in a NIC cutover. Count the `TX flow started` lines since the restart and
  compare them with the count before; there must be no `older than the
  latency` lines. Flow requests logged as "held: our TX clock is not ready
  yet" in the first seconds are normal.
- **After the Dante address is removed and set again, restart dasio-N and
  dlisten**, even if they look healthy. On mbc (14.11.2026, dstack#282) a
  rollback re-set the address with netsh. dasio kept running and its ARC
  still answered direct queries, but its mDNS socket had lost its multicast
  membership. mbc-snv vanished from mDNS, stream-obs could not ask for its
  flow again, and the stream had no program audio for 17 minutes. The same
  fault showed in dtray as "expected, not running" for devices that were
  running. This holds until dstack#282 ships a rejoin. Check the receivers
  (stream-obs) after the restart, not only dasio's log.
- **After a reboot of a PC whose Dante NIC is USB (mbc), check dsync
  first** (19.11.2026): dsync and dasio's in-process follower can start
  before Npcap lists the NIC ("Interface '{GUID}' not found. Available:
  [loopback]" → "Service loop failed" in C:\ProgramData\dsync\dsync.log)
  and neither retries (handed to dstack); the device's media clock then
  never becomes ready, every TX flow request is dropped ("our TX clock was
  not ready within 3 s") and its receivers get silence. dsync is the one
  writer on its box: ask dstack for the dsync restart (peer); restart it
  yourself (`Restart-Service dsync`) only while a receiver is silent and
  dstack does not answer at once, and tell dstack. Then wait for "===
  LOCKED ===" and the device's "TX flow started" lines; receivers still
  see late packets for ~2 min while the clock converges (mbc 19.11:
  stream-obs clean from 01:00:45Z, 2 min after the flow started). Fixes
  pending: dstack#431 (the in-process follower retries), dsync's own.
- **netaudio's `subscription add` cannot query the Yamaha card** ("TX
  channel ... not found", by number and by label, 23.11 and 24.11.2026).
  Subscribe our own receiver with `/opt/pipx/venvs/netaudio/bin/python
  scripts/dante_sub_rx.py <rx-device> <n>=<channel>@<device>` (`<n>=-`
  clears), then verify in dcontroller `/api/devices` and by signal.
  - mDNS discovery misses a device now and then (alex-klavir 26.11.2026: 6 of
    ~14 calls). The script looks for the RX device up to `FIND_TRIES` (4)
    times before it gives up. Still read the RX back in dcontroller after a
    timed on/off; a status of `Unresolved` turns `connected` within ~1 min.
- **A dead-man script undoes its change** when no `keep` file comes. It does
  not only restart the NIC: on alex-nb (26.11.2026) a NIC registry change was
  left in place by a script that only restarted.
- **A NIC A/B on a USB Dante NIC (alex-nb, dstack#498, 11.12.2026):** a Dante subscription change for it (the RX keepalive flow off/on) goes through dcontroller (peer), never `netaudio` or dcontroller's HTTP API from dev1 (read-only proxy, 405). `Set-NetAdapterPowerManagement -SelectiveSuspend Disabled` leaves an RTL8153 reading Enabled: read the power plan's USB selective suspend (`powercfg /q SCHEME_CURRENT 2a737441-1930-4402-8d77-b2bebba308a3 48e6b7a6-50f5-4782-a5d4-53bb8f07e226`) first. Send each change's exact UTC time to the reader before the next step (dsync could not tell a restore from a test change). Without the keepalive flow alex-nb's PTP was clean but its TX reached iem-mixer ~0.9 ms later (61 late in 25 min): the flow stays on.

## The graphics driver (dasio#296)

- **A PC with an AMD chip and a second graphics card (a gaming laptop: AMD + NVIDIA) needs AMD's driver
  32.0.32031.5009 or newer before any remote shell work on it.** 32.0.21028.21 copies every new process's command line
  into a 0x480-byte kernel buffer with no bound: 318 characters fit, and every remote shell call is longer. The songs
  PC stopped with a blue screen six times, 16.-18.12.2026 (0x3B, the pool manager `RtlpHpVsChunkSplit` /
  `RtlpHpVsChunkFree`, the crash seconds or hours after the write). `dasio pc-profile check` names such a driver
  (`[[gpu_driver]]`, `pc-profile.md`); before dasio is there, read `DriverDesc` and `DriverVersion` of
  `HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000`, `0001`, ... with RegRead,
  which starts no process. A key there can belong to a card that is gone.
- With one graphics card the code does not run: mbc has the same copy in its driver (31.0.21923.11000), takes remote
  calls all day and has no crash dump. FOH has one AMD card, dsg an Intel one. Nothing to change there.
- **A thread that never yields on a processor of its own stops Windows as soon as a program with graphics contexts
  closes** (songs-snv with Resolume, dasio#351): Windows moves the closing thread onto every processor in turn. Proven for
  28.12.2026; Defender's KslD and Resolume in the realtime class, named before, were both off then and stay off. The
  `ResourceTimeout` reports from March 2025 on, before dasio was there, stay unexplained. Any new wait in dasio's media
  threads must yield in the end; a spin "until the deadline" does not when the next block is due by then.
- **Installing it** (19.12.2026, 41 s plus two reboots). The install itself is the one remote shell work the old driver
  has to bear: nothing else before it, few calls, files through the agent's upload, the reboot right after.
  1. AMD's download answers only with the header `Referer: https://www.amd.com/`. Compare the file with the MD5 on
     AMD's page and read its signature.
  2. Unpack only `Packages/Drivers/Display/WT6A_INF` with Windows' own `tar.exe`; AMD's setup would add its programs.
  3. As SYSTEM: `pnputil /add-driver <folder>\u0206916.inf /install`. It stages the package's other INFs itself.
     `Win32_PnPSignedDriver` shows the old version until the reboot. Reboot.
  4. With dasio on the PC: `dasio pc-profile apply` as SYSTEM and a second reboot, then `dasio pc-profile check`. The
     driver turns `AMD External Events Utility` and `AMD Crash Defender Service` on again and drops the card's
     interrupt policy. One reboot for both steps was not tried.
  5. Delete the old packages with `pnputil /delete-driver <oem inf>` (no `/force`; it refuses one a device still uses).
- **A kernel dump is read first, not last.** The first dump held the answer: the overwritten pool block carried the
  remote shell's own command line as UTF-16 text. On a pool corruption (0x3B, 0x139, 0x13A, 0x19) look at the
  neighbouring blocks' text (`!pool`, `db`) and their tag before swapping drivers or testing RAM.
