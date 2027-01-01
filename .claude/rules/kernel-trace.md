---
paths:
  - "scripts/trace/**"
---

# Kernel trace of an audio thread (`scripts/trace/`, dasio#207)

Found why master Ableton clicked (25.11.2026). Tools: `dasio-csw.wprp`, `dasio-csw-stk.wprp`, `rec-trace.ps1`
(+ `ableset-osc.ps1`), `tone-trigger.ps1`, `arm-event-trace.ps1` + `trace-run.ps1`, `etl-cut.ps1`, readers `csw_an.py` `csw_res.py` `csw_smp.py` `csw_stk.py`
`csw_dump.py` `csw_dpc.py` (shared `cutlib.py`). Tests: `python3 -m unittest discover -s scripts/trace` (a synthetic cut,
`fixtures/mini.cut`; CI has no ETW). No site data in the files: process images, tags, addresses, song indexes are arguments.

## Capture

- `wpr -start <profile>!DasioCsw` (memory mode, no file IO while it records), `wpr -stop <out.etl> -skipPdbGen`.
- On a 32-CPU DAW PC while it plays: about 1 M events/s, 38 MB/s. 512 x 1024 KB reaches back about 14 s.
  The ring is shared, not per CPU.
- The trigger: `rec-trace.ps1` listens on UDP and stops the trace; `tone-trigger.ps1` on the PC that listens to the
  tone sends at the first dasio.log line its `-Match` takes (the default: see the service rule below)
  (about 0.2 s after the log line). `-GoLive`, `-Songs` (one string: `-Songs 7,3,6,4,5`), `-RecStop` are the AbleSet
  setlist indexes of the set. `rec-trace.ps1` finds `ableset-osc.ps1` beside itself unless `-Osc` is given.
- A reader ends with exit 1 and `no process X in the cut` when `--proc` is not in the cut; a damaged cut (stopped
  mid-line) is read, the bad rows are skipped and counted (`N malformed rows skipped`). `--proc` matches every pid of
  the image (a dead earlier process stays in the P rows).
- Not tracerpt: 3.8 MB/s of CSV (14 min for 231 MB). `etl-cut.ps1` uses the ETW consumer API from PowerShell
  (the offsets of EVENT_TRACE_LOGFILEW it uses: callback at 424, mode at 28). Verified by the header read-back in
  the summary: cpus, pointer size, perf_freq. If these look wrong, the offsets are wrong; do not trust the rows.
- A trace that ran for hours has its own clock: it does not follow the corrections of the system clock (mbc, 24.12.2026:
  1.37 s behind after 4 h 53 min, dasio#24; the first cut at the log's time showed the wrong moment and a wrong cause).
  Tie it down before you read: cut 2-3 s, take the bursts of dasio's 100 ms loop (the thread that wakes every ~100.4 ms)
  and match them to its log lines; the first run of `wpr.exe` = the save, just after the trigger's logged time.
- **Master's audio thread in time in the whole trace, and yet a break: look at the card's DPC** (dasio#207, 26.12.2026).
  For each DPC of `yaic128-d.sys` compare its end with the first run of the thread that starts in `yaic128-dasio_x64.dll`
  (start and end as in `csw_dpc.py`'s `starts`). The driver wakes that thread about 1.8 us into the DPC and works on for
  1 to 2 us; an interrupt nested there (NIC, 2.2 us) let the thread run 1.5 us before the DPC's end, once in 1731 and
  once in 1995 blocks, exactly at the two breaks. Cure: the card's interrupts on a CPU no other device interrupts.
- Whose loss is it: a flow of another sender that arrives on time at the same card proves PC, card and port innocent.
- Stack profile `dasio-csw-stk.wprp`: 1.5 GB ring, heavy, seconds only. `etl-cut.ps1` writes K rows only for
  threads whose last wait was WrResource.

- Reading a trace on the PC that plays costs its sound (mbc, 22.12.2026: losses in the minutes of `xperf -a dumper`,
  and 2,736 frames at once while a 215 MB .etl was fetched). Dump only the few ms around a loss (`-range`, us), gzip, fetch
  that. Never count a version's losses over minutes with our own reads in them.
- All flows late or lost at once, `socket_drops=0`, and the card's interrupts stop on every CPU while the other CPUs run on
  (mbc, 26.12.2026, dasio#24): one CPU freed a big block of non-paged pool (`MiDeleteNonPagedPoolPte`, `MiCoalesceFreeSmallPages`
  in the thread that happened to run there). Look for a reply of several MB of the fleet gateway in the seconds before.
- **No interrupt of the USB controllers on any CPU for milliseconds, no long DPC, and one thread that runs on at the same address outside every loaded
  module: Windows is inside a call into the firmware** (UEFI variables). Look for a sample of that thread in its own program before or after it and name that
  function. So was `wininit.exe`'s `SbGetUEFIEncodedInfo` found on songs-snv, 5 min 9 s after each start (dasio#396, 1.1.2027).
- An address `ntoskrnl.exe+X` to a name: the PDB's GUID and age from the PC's own ntoskrnl.exe (debug directory), then
  `https://msdl.microsoft.com/download/symbols/ntkrnlmp.pdb/<GUID><age>/ntkrnlmp.pdb`, public symbols in stream `SymRecordStream`.
- What code a thread is in for a few ms without a switch: `xperf -on PROC_THREAD+LOADER+DPC+PROFILE -stackwalk Profile
  -SetProfInt 1221`, then the addresses against Microsoft's public symbols on the dev box (dasio#27: dstack's peek).

## Reading a cut

- The ASIO thread = started in the card's ASIO dll; workers are named `AudioCalc`. `csw_an.py --tid` when the
  guess (the most regular thread) is wrong.
- `Waiting/WrResource` = a kernel lock; the window lock when the wakers are other processes' GUI threads.
  `WrAlertByThreadId` = a user-mode lock.
- R rows (ReadyThread) carry byTid/byPid from the event header; in a kernel trace both read 4294967295, so the readers
  ignore them and take the thread running on that CPU at that time as the waker.
- ISR-MSI is opcode 50.
- **Every program of the PC needs 18-35 % more processor time at once, no switch shows why, and one program on quite other
  CPUs starts in that second: it empties the address tables of all CPUs** (FOH 30.12.2026, dasio#384). Sum the running time per
  program in bins of 100 ms: Live, AudioGridder, the master and dasio all rise together. Then name the kernel functions of the 1 ms samples on the
  DAW's CPUs, the burst against a quiet second: `KiIpiInterruptSubDispatch` + `KiIpiProcessRequests` + the flush 970 a second against 3-32, and
  `KiIpiSendRequestEx` in the thread that asks for it. No CPU mask and no priority helps, the program has to go. FOH's was Chrome's extension AdBlock,
  12 MB of memory and file once a minute, second 7 to 10.
  Why it hits every CPU (stacks, FOH, 30.12.2026 07:10 CET): Windows clears free pages through another cache type than a program uses, so each
  batch of new pages changes type, and `MiChangePageAttribute[Batch]` -> `MiFlushEntireTbDueToAttributeChange` -> `KeFlushTb` goes to all
  processors at once. `ntoskrnl` reads no registry value for it (its whole `CmControlVector` list looked through, 19041.7844).
  What costs (samples/s in it on the band's 16 CPUs, one Idle process on CPUs 0-1 doing nothing else for 2 s): fresh private memory 968, a new
  shared section 1305, writing a file 853-1053, starting programs (35 a second) 767; free: reading a cached file 53, mapping it 88, `VirtualProtect` 45,
  nothing 76. So beside a playing DAW a helper keeps its buffers, writes no big files and starts no programs; reading a cached file costs nothing.
- Misses at the same second of every minute: look for a process start of that rhythm in `pc-keep.log` (`kept <name> (pid ..)`), then for the file it writes.
  A person's browser extension shows only as `chrome.exe`; its id is the folder name under `IndexedDB` / `Local Extension Settings`.
  Chrome takes a new policy value within 15 minutes, without a restart.
- **Packets late in both directions at once, no thread of ours late:** `csw_dpc.py <cut> --module ndis.sys` (0.1.242)
  lists the gaps between the Dante NIC's DPCs with the thread that held that CPU and its stack. A thread inside tcpip
  runs at DISPATCH_LEVEL, so it stops every DPC of its CPU however low its priority is, and no switch shows it.
  FOH 23.12.2026: AbleSet's main thread in one 1.6 MB `send`, 1355 and 1422 us (dasio#333); the GPU scheduler
  (`dxgmms2`) 329-393 us. The answer is a CPU no program runs on, not a priority. A long ISR is listed only from a
  `dasio-csw*.wprp` trace: `dasio-stk.wprp` records no ISRs.
- Which code a busy thread runs (not where it waits): `dasio-stk.wprp` (a stack per CPU sample, 768 MB ring) and
  `etl-cut.ps1 -StackCpus 6,7` (K rows of these CPUs' samples). The chain of drivers in the K rows named dasio#333.
- `csw_stk.py` joins the kernel and the user part of a stack by its stamp and names system dll exports from
  `C:\Windows\System32` of the PC it runs on.
- A long WrResource wait: follow its holder. `csw_res.py` prints the holder chain under each long wait (`--chain`,
  default 3 steps). It names who made the waiter ready, what that thread had waited on itself, and who made it
  ready. The chain also ends early:
  - at an idle or unknown waker (an interrupt or DPC, or a CPU with no rows);
  - at a thread already in the chain;
  - at a holder that was not waiting (preempted: `Ready, not a wait`; or running since before the cut).
  Switches with one stamp are put to alternate in/out per thread, so a preemption at the stamp of the next
  switch-in is not read as the older wait. FOH 26.11.2026 (1.60.0, one late master block in 200 record starts), all from one cut with no stacks:
  - master's AudioCalc waited 1455 us on WrResource, made ready by master's MainThread;
  - MainThread had waited 2006 us on WrPushLock, made ready by System 976, started in `dxgmms2.sys` (the GPU
    scheduler);
  - so master's window drawing waited on the GPU while holding the window lock.
  A System thread's start module is not in a cut without kernel M rows: read the PC's driver bases
  (`EnumDeviceDrivers` + `GetDeviceDriverBaseNameW`; valid until its next reboot).
- `csw_an.py` lists the 22 threads with the most switch-ins. A card's ASIO thread can fall below them (FOH master:
  6945 against 8700+ per AudioCalc in 2.7 s), and the "most regular" guess then takes an AudioCalc. Find the
  thread started in the card's ASIO dll and pass `--tid`.
- The readers on a PC are copies: copy the repo's version there before reading a cut (FOH's `csw_an.py` had no
  `--period-ms`, 26.11.2026).
- A rec-trace cut (`dasio-csw.wprp`) has no stacks, so `stk_sig.py` and `csw_stk.py` print nothing for it.
  That is no proof that there was no PostMessage; only the stack profile shows the posting module.
- **A running `dasio-stk.wprp` makes master Live on the Yamaha card click.** FOH 23.12.2026: 7 clicks on master's pilot in
  the 10 min it ran beside a playing song, 0 in the 47 min of songs around it. In the cut the card's ASIO thread is in time
  in all 127 blocks and the card's DPC too, so the reader shows no cause. Use it with the hall muted, and do not count
  master's clicks in those minutes. An armed `tone-trigger.ps1` takes such a click as its hit and saves the ring early.
  With both sets idle it made none (FOH 30.12.2026, two runs of a minute beside the memory test, tone checked). Its ring holds only the last 30 s there.
- `wpr -setprofint` takes 1221 at the least (0.1221 ms): 1000 fails with 0x80070057, and the trace then runs
  at the default 1 ms.

## Two hard rules

- Never run a trace, or start any process, on a DAW PC during a measurement other than the planned one. That
  includes a waiting trigger trace (`txev-trigger.ps1`): analyse off the box, or stop the trigger first. Only one
  kernel trace runs at a time, so a stack probe also stops the trigger, and the trigger is armed again after.
- **No trap is armed since 28.12.2026** (dasio#207): its trigger listened on mbc, which has no dasio device any more; the FOH task and
  firewall rule are removed. To have one for a service, arm both roles again (below), the trigger on the PC that gets the tone (songs-snv).
  Then `event-trace.ps1` holds the csw ring on the DAW PC, and the listening PC runs `tone-trigger.ps1` with its default `-Match`
  (`a watched output broke`; `a watched test tone broke` as long as a host's own miss, 1 sample or a silent block of 128, 256 or
  512: other lengths are the listening PC's lost packets, 3 of 5 saves on 26.12.2026; `output looped` / `output jumped` with
  `peak_dbfs` louder than -46 dBFS, i.e. -45.x up to a full-scale 0.0, 27.11.2026; loops took no floor until 0.1.193:
  mbc 29.11.2026 01:18:14Z, a 63-sample loop at -138.5 dBFS on a near-silent channel saved a ring). An RX stall's cuts (`a watched output was cut while RX
  packets were missing`, `a watched program audio step came while RX packets were missing`, several sources at once) are
  not matched. The trace is saved once, at the first miss the
  hall can hear, and then the script ends. The save writes the whole ring to disk, so a run keeps one save. Without `-Etl` the save is `C:\ProgramData\dasio\tmp\event-<yyyyMMdd-HHmmss>.etl` (UTC,
  the trigger's moment; the log's `trace saved <path>` line names it) and no existing file is overwritten, an explicit
  `-Etl` too (`-2`, `-3` appended): 27.11.2026's 20:21Z TX-late trace was lost to the 21:27Z save of a fixed `event.etl`.
  Read the saved trace off the PC the same day. A run counts as no measurement: stop it (`event-trace.stop` flag) before any planned probe or test, and arm it again after (installed as below: delete the flag).
- **A save does cost programs on processors 0-1** (mbc, 26.12.2026, dasio#24): writing 130 MB took 22 s and 32 s, and three sound programs of
  another project there woke 25-48 ms late in that time. Late moments between the log's `trigger:` and `trace saved` lines are the trace's own:
  compare the times before naming a cause to somebody.
- A ring save does not cost band anything (FOH 6.12.2026, dasio#207): 5 saves of about 509 MB in 31-38 s, 3 idle and
  2 while band played, and band's late / driver_missed stayed flat across every one. The ring may run through a service.
- `output jumped` fires on program content too: on 6.12.2026 mbc logged 2149 of them in one day, at 24-34 dB on
  random grids, and one cluster (grids 4/12/37/50) repeated exactly at each play of the same song. A trigger on a
  `jumped` line can save a ring with no dropout in it: check the cut (the card's ASIO thread gaps, band's counts, mbc's
  RX lines) before reading it as a miss.
- Never read or sweep another process's memory on an audio PC (it stopped a production PC on 25.11.2026).

## Armed by itself (`arm-event-trace.ps1`, `trace-run.ps1`, 0.1.183)

- Once per PC, as administrator: DAW PC `arm-event-trace.ps1 -Role Ring`; watching PC `arm-event-trace.ps1 -Role Trigger -To <DAW PC>`
  (the address is a parameter, none is in the repo; a host name is resolved at the trigger's start and a name that does not
  resolve ends it at once with `FAILED:` in `tone-trigger.txt`). It copies the scripts (and `trace-run-lib.ps1`) to `C:\ProgramData\dasio\trace` and registers a
  SYSTEM task (`dasio-event-trace-ring`, `dasio-tone-trigger`): at boot, plus a repetition every 5 min that only brings back a
  crashed runner (`MultipleInstances IgnoreNew`). The ring role also adds a Windows firewall rule, inbound UDP 39099 only
  (`dasio event trace (UDP 39099)`): the trigger's packets do not reach a SYSTEM task's powershell without it. The installer logs
  what it did to `C:\ProgramData\dasio\tmp\arm-event-trace.txt`.
- Off means `arm-event-trace.ps1 -Role Ring -Remove` (put it on the PC first, it is not left there). "not armed: 6 saved traces"
  is not off: the task looks again every 5 min and arms by itself once the saves are gone (FOH 28.12.2026).
- `trace-run.ps1` loops by itself (what is a hit and what refuses to arm are in `trace-run-lib.ps1`): `event-trace.ps1` (with `-KeepFlag`) / `tone-trigger.ps1` with `-Minutes 1440`. After a run
  to its timeout it starts again at once; a child that ended in under 60 s (a failed start) is followed by 30 s; after a hit it
  waits `-GapMinutes` (10) and no more, so one burst does not save twice. A hit counts only from lines the child wrote in its own run (the
  log's last `start` line on, and only if the file was written since the child began). Before every ring start it runs
  `wpr -cancel` (a ring killed hard leaves a session and every later `wpr -start` fails). Log:
  `C:\ProgramData\dasio\tmp\trace-run-ring.txt` / `-trigger.txt`, with the child's `FAILED` lines.
- The ring refuses to arm (logged once per change, re-checked every 30 s, nothing is deleted) while: `event-trace.stop` exists;
  `-KeepSaves` (6) or more `event-*.etl` are in the tmp folder (512 MB each: read them off the PC, remove them by hand,
  and it arms again); under `-MinFreeGB` (20) is free on its drive. `event-trace.ps1 -KeepFlag` ends without arming when the
  flag exists at its start (without `-KeepFlag`, by hand, it still deletes the flag at the start).
- A planned probe on the DAW PC: create `C:\ProgramData\dasio\tmp\event-trace.stop`, wait until `event-trace.txt` has been rewritten
  after the flag was made and says `end` (an `end` from an earlier run is no proof; the runner re-tests the flag after its
  `wpr -cancel`, but a probe's own trace started in that second is cancelled), probe,
  delete the flag, and the ring is back within 30 s. Without the flag the ring is always on: that is the point.
- A site's own trigger pattern: `arm-event-trace.ps1 -Role Trigger -To <DAW PC> -Match <regex>` (0.1.192) puts it in the task, and
  trace-run.ps1 passes it to tone-trigger.ps1. mbc 28.11.2026: CG SNV content steps at -41..-46 dBFS saved three rings in
  an afternoon, so mbc's pattern takes `output jumped` only when master's PA outputs are among the channels; channel names
  are site data, never in the repo.
- `-Remove`: the stop flag is made first (an operator's own flag stays), the ring is awaited (30 s), the task is stopped and
  removed, then only THIS role's runner and its children are ended, `wpr -cancel`, and the firewall rule goes (ring).
- CI parses every `*.ps1` of the repo (not `target/`, `.git/`) in Windows PowerShell 5.1 (job `ps-parse`), and in the same job
  `test-trace-run-lib.ps1` runs `trace-run-lib.ps1`'s decisions against fixture logs (a stale hit before the last `start` line,
  a log not written since the child began, a fresh hit; the flag, `-KeepSaves`, `-MinFreeGB` refusals). The python tests read the
  scripts for a variable
  followed by a colon in a string (`"$name: x"` is a parse error) and for a function named like a built-in alias
  (`Kill` is shadowed by `kill` = Stop-Process in 5.1). The installer, the task and the loop themselves are not run in CI (no task scheduler, no ETW).
