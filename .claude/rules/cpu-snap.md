---
paths:
  - "crates/dasio/src/cpu_snap.rs"
  - "crates/dasio/src/cpu_snap/**"
---

# The burst line (cpu_snap): who ran, what the disks did

At a burst of missed DAW blocks the device logs one `who ran since the
last CPU sample` line. It covers a span of at most ~1 s before the burst
(`span_ms`). Read it like this (dasio#22, 24.11.2026):

- **A burst at a play start: first ask how far right in the arrangement band was before.** Live prepares the set up to the
  play position once per load: a start beyond the furthest point reached so far costs about 1.1 to 1.5 ms per 1000
  beats, a start before it nothing, and a take recorded into the arrangement sets the point back (Model M, dasio#22, 24.11.2026,
  again 23.12.2026: 39 blocks for 91,700 beats). So count starts only after one play behind the last song. After every
  reload before an event make that play yourself, hall muted: on 27.12.2026 it was left out, and the rehearsal's first play and its
  furthest song lost 10 and 5 blocks (the service itself 0).
  Changing one track's input channel in Live does the same as a load: Live stands 4.8 s (4 missed blocks at its end) and the next
  start costs 19 to 22 blocks again, also for a track without devices (fohmixer issue 373, measured 1.1.2027).
- **`procs=`** lists the top 8 processes by CPU ms in the span. Divide by
  `span_ms` for cores: band Live at ~4.3-5.3 is ordinary playback on FOH,
  and it rose to 5.8-7.0 at the record-start bursts. A process new since the
  last refresh (every 10 s) counts all its time.
- **`disks=<n>:r<KiB>/w<KiB>/n<requests>/q<depth>`** shows each physical disk
  (`\\.\PhysicalDrive<n>`, 0..15). Its bytes and completed requests are
  counted in the span; `q` is read at the burst's sample, i.e. after the
  stall.
  - Disks are matched by number only, and each is opened, read and closed
    per sample, so no handle blocks a USB disk's removal.
  - A disk whose byte counters went back is left out of that span.
  - There is no busy time: `IdleTime` is booked only when the next request
    starts, and `ReadTime`/`WriteTime` carry no documented unit.
- **`io=name(pid)=r<KiB>/w<KiB>/o<KiB>`** lists the top 8 processes by bytes
  read plus written (file and device IO, cached reads included). Socket
  traffic is in `o`: band Live streams to AudioGridder there.
  - Only a process with readable counters in BOTH samples is counted, so a
    newly opened process never shows its lifetime bytes. A process that moved
    under 1 KiB read and under 1 KiB written is not listed.
- **`daw_threads=`** names band Live's threads: `AudioCalc` are its audio
  workers, and `dasio` is its ASIO callback thread (named by our driver).
  `MainThread` is its GUI/main thread.
- **`dasio_threads=`** lists the device's 4 busiest threads in the span
  (`TOP_THREADS`), e.g. `dstack-engine`, `dstack-rx`, `dstack-tx`,
  `dstack-tx-relay`, `mDNS_daemon` and `cpu-snap`. A thread missing from
  it may have run, just less.
  - Their sum is a lower bound on the instance's CPU use, within the tick
    error below. Compare it with the CPUs the instance is pinned to
    (mbc: 2).
  - Windows counts thread time in 15.6 ms ticks, so each value is
    ±15.6 ms. The mbc example below, with `mDNS_daemon` 15.6 ms, sums to
    312.4 ms as printed (20 ticks = 312.5 ms) against the 304 ms that 2
    CPUs give in 152 ms: that means full, not over.
  - mbc 18.12.2026: in the span 22:26:37.664-37.816Z, `dstack-engine` and
    `dstack-rx` each ran 140.6 ms of 152 ms. Both CPUs were full and
    `dstack-tx` got 15.6 ms.
  - Its RX lost packets from every source from 22:26:37.687Z to
    38.320Z. From 22:26:37.709Z, inside that span, the device logged `the
    TX schedule starts again` every ~34 ms (oversleep 15-26 ms).
  - The logs cannot tell which came first: the threads spinning because
    packets came late, or the packets coming late because something held
    CPUs 2-3 (dasio#24). System ran 109 ms in the span, but the snapshot
    does not say on which CPUs, and dasio's own threads filled 2-3.
  - The stream box lost 18816 frames of the device's flow. Its resend
    asked 1140, lost 350 and recovered 0 (camera-box#1553).
- **`cpus=<n>:<busy ms>/d<DPC ms>/i<interrupt ms>`** (0.1.229, dasio#24)
  shows each logical CPU in the span, numbered as in an affinity mask.
  `busy` is all but idle: threads plus DPCs plus interrupt routines.
  `d`/`i` is the part of it in drivers' DPCs and interrupt routines, which
  no thread's time holds.
  - All of them are tick samples: each 15.6 ms tick is booked whole to
    what ran at that moment, so values are multiples of 15.6 ms and the
    0.1 ms is not precision. A DPC or interrupt shorter than a tick shows
    only when a tick lands in it (timer DPCs hardly ever).
  - `d0.0` does not rule out a short driver stall; only the kernel trace
    (`scripts/trace/`, its DPC and interrupt events) does. Several ticks
    of `d`/`i` on the instance's CPUs (mbc: 2-3) is a real driver load.
  - That driver can be our own path: dasio_pacer's timer and receive DPCs
    (`drivers/ndis-pacer/driver/filter.c`), or the USB controller's DPCs
    for a USB Dante NIC. Driver work in System threads (threaded DPCs,
    NDIS workers, work items) shows in `procs=` as System, not in `d`/`i`.
  - All CPUs busy at once with several ticks of `d`/`i` each: a whole-PC
    DPC/ISR stall (dstack#534's class).
  - The start line and the 10-min cost line carry `cpus=` (how many CPUs
    were read) and `cpus_status` (the last sample's NTSTATUS, `0x0` when
    read). A failure between two cost lines shows only as an empty
    `cpus=` on a burst line.
  - Read through `NtQuerySystemInformation`
    (SystemProcessorPerformanceInformation); DPC and interrupt time are the
    struct's two `Reserved1` fields in winternl.h.
- **The 10-min cost line** carries `io_refused` (processes whose counters
  Windows refused) and `disks` (disks read). The sampler costs ~3.3 ms mean
  and ~26 ms max, where the max is the refresh.

Reading the lines: `C:\dasio-runs\an-window.ps1` cuts lines at 420 chars,
which drops `disks=`/`io=` and always `cpus=`, which comes after them
(FOH's 32 CPUs make it ~600 chars). Read them raw with `C:\dasio-runs\burst-read.ps1
-From <ts> -To <ts>`, or with a FileShare `ReadWrite,Delete` reader.

"What ran on that PC at second S" (a peer asks after a loss), read in
this order (mbc, 19.12.2026, dasio#24):

1. `C:\ProgramData\dasio\instance-<n>\counters-<date>.csv`: one row a
   minute, in UTC (late, missed, rebootstraps, max_us, wake_max_us). It
   says whether the minute stands out over days.
2. `dasio.log` / `dasio.log.<n>` (UTC; 16 x 10 MB, 4 before 0.1.238): the burst line
   above, `RX packets missing`, `the TX schedule starts again`, and
   `kernel TX: the filter took every frame`.
3. Windows' event logs: usually nothing in that second.
4. Scheduled tasks: the Task Scheduler Operational log is off (Windows'
   default), so past runs are not logged and `LastRunTime` holds only the
   latest run. Judge a task by its triggers.
5. The fleet backup: `C:\ProgramData\fleetbackup\logs\fbagent.log`. Each
   JSON line carries a local time with its offset and, at the run's end,
   its `outcome` (mbc, the 18.12 run at 22:09:03+01:00: `noop`,
   done-for-today). Never open `fleetbackup\secrets`.
   On FOH the end of a run over about 24 minutes costs band Live 1-5 blocks within a second of
   `restic backup finished` (18., 21. and 24.12.2026; asked of the backup's owner, airuleset issue 1544).
6. The closed-lid watch (UTC):
   `C:\Program Files\dasio\closed-lid\closed-lid.log`.

Never run anything on FOH during a measured span. Every MCP shell call
starts a process, and a process start on FOH stalls band Live: 61-83 blocks
at a script launch, and 36-64 for a log read mid-run (24.11.2026).
