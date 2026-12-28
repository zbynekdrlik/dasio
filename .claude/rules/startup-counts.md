---
paths:
  - "crates/dasio/src/startup.rs"
  - "crates/dasio/src/startup/**"
  - "crates/dasio/src/losses.rs"
  - "crates/dasio/src/losses/**"
  - "crates/dasio/src/boot_calm.rs"
  - "crates/dasio/src/boot_calm/**"
  - "crates/dasio/src/service/windows.rs"
  - "crates/dasio/src/run.rs"
  - "crates/dasio/src/run/counts.rs"
  - "crates/dasio/src/run/serve.rs"
  - "crates/dasio/src/run_bridge.rs"
  - "crates/dasio/src/run_bridge/**"
  - "crates/dasio/src/app_status.rs"
  - "scripts/ci-service-test.ps1"
  - "crates/dasio/src/shape_publish.rs"
  - "crates/dasio/src/shape_publish/**"
  - "crates/shm/src/record.rs"
  - "crates/shm/src/record/**"
  - "crates/asio-driver/src/freerun.rs"
---

# The boot wait and the start-up counts (dasio#28, 0.1.158)

Owner 23.11.2026: dropouts while Windows starts do not count, and dasio
starts its media only once Windows is calm after a reboot.

dasio#269 (30.11.2026) changed the second half for the DAW kind: see "What a
DAW sees before its device is up" below. The first half still holds, through
the start-up counts.

## The boot wait (`boot_calm`)

- Only `dasio service` of a BRIDGE instance waits (dasio#269), and only when
  the system uptime is under 10 min at the service's start. `dasio run`, a
  restart outside that window, the test clock (`--clock system`) and every
  DAW-kind instance start at once.
- Why the DAW kind no longer waits (mbc, 30.11.2026): Live opened the driver
  in the wait, saw the fallback 8 x 8 and lost every channel it had enabled
  above 8 for good. Live's own load kept the PC from ever being calm, so the
  wait ran the full 300 s. A DAW kind that starts with the service gives a DAW
  nothing to lose; dropouts in its first minutes are start-up counts
  (below), so the owner's 23.11 rule that they do not count still holds.
  `boot_calm::at_once` takes the kind (`kind_waits`): the bridge waits, a DAW
  instance ends the wait line with `reason=daw-kind`. Which kind an instance
  is comes from `shape_publish::plan` (the config's `[bridge]` table through
  `kind::kind`); a config that does not read starts at once and the device
  refuses it with its own error.
- Why the test clock never waits: a fresh CI runner can be minutes past its
  boot. `ci-service-test.ps1` checks the line with `reason="test-clock"`.
- One sample a second, taken before the address wait:
  - the CPU busy: `GetSystemTimes` deltas, total;
  - the disk queue: PDH `\PhysicalDisk(_Total)\Avg. Disk Queue Length`.
- 20 calm seconds in a row start the media: CPU <= 20 % and queue <= 0.5,
  or the queue unread. The cap of 5 min starts it anyway, with a WARN.
- The thresholds are constants in `boot_calm.rs`. Never make them a
  device.toml key: dtray's `Fields::read` would refuse the file
  (bridge-kind.md).
- Read a boot in the instance log:
  - `a boot: the device waits for a calm Windows ...`;
  - `waiting for a calm Windows` every 10 s (`cpu_percent`, `disk_queue`,
    `calm_s`): these are each PC's real numbers for tuning;
  - the end line, `reason=calm|cap|not-a-boot|test-clock|daw-kind`
    (`daw-kind`: a DAW instance within 10 min of a boot, no wait).
- During a bridge's wait the device does not run, so dtray shows it as not
  running.
- A second instance on one PC sees the first one's spinning media threads
  in the CPU busy. It may wait for the cap.
- In the log, tracing prints a `&str` field quoted (`reason="calm"`) and a
  number bare (`waited_s=0`). A regex over `dasio.log` (CI, a deploy
  check) matches `reason="?calm"?`.
- `boot_calm/tests.rs` guards the service's wiring as text: the shape record
  write first, then the wait with the uptime, the test clock, the kind
  (`published.waits_for_calm()`) and the reader, then its stop, then the
  address wait and the device.

## What a DAW sees before its device is up (dasio#269)

- The service writes the instance's shape record BEFORE the boot wait and
  the address wait (`shape_publish::at_start`, service glue in
  `service/windows.rs`): `<ProgramData>\dasio\instance-<n>\shape.rec`, 28
  bytes (`shm::record`: magic `DSHP`, version 1, rx, tx, block, rate,
  FNV-1a checksum). It is taken from the config text the device will read
  (`kind::kind`, `place::device_config`), not from another source, and
  carries no site data. `dasio run` and `run::run` never write it (a test or
  probe `dasio run` must not leave another device's shape; a text guard in
  `shape_publish/tests.rs` holds that).
- ACL: `install.ps1` makes `C:\ProgramData\dasio` SYSTEM/Administrators
  full control and Users read-only, inherited by `instance-<n>` and so by
  the file the SYSTEM service creates there. A DAW as another, non-elevated
  user reads it; nobody but an administrator changes it. The record is only
  as safe as that folder: never write it from a folder a user can change.
  `ci-service-test.ps1` reads the file and its ACL on the runner. The write
  is a temp file, flushed, then renamed over the record: a reader sees the
  whole old or the whole new one.
- The driver reads it ONCE, in `init` (the DAW's call, never the worker or a
  callback), through `freerun::FreeRun::from_read`. With a valid record
  the driver reports that shape everywhere: `getChannels`,
  `getChannelInfo`, `getBufferSize`, `createBuffers`, the free-run's period
  and the free-run's latencies (its block). Without one (missing, short,
  long, damaged, other version, out of range) it is the old 8 x 8 at block
  32. The shape a DAW has open never changes: a re-`init` with buffers out
  keeps it, and a record that changed meanwhile is read at the next `init`
  without buffers.
- A device that comes up with the same shape still gets the DAW one
  `kAsioResetRequest` (the free-run's local buffers must be swapped for the
  shared memory, which only a reopen does; the budget is 3 per process,
  5 min apart). The channel count is the same before and after, so a DAW
  keeps its enabled channels. The reset also makes the DAW read the
  latencies again, which differ from the free-run's. The promise is the
  CHANNEL COUNT: a DAW that asked an app rate (44.1/48 kHz) gets the
  device's section at that rate, so its block and rate after the reset are
  the app's, not the record's (`app-rate.md`).
- Diagnostics: the service logs `the shape record for the ASIO driver is in
  place (Created|Replaced|Unchanged, ...)`, or a WARN naming why it could
  not write (audio is never stopped by it). The driver's
  `getErrorMessage` starts with `free-run 54x32 block 256 (record)` or
  `free-run 8x8 block 32 (no record|record refused)`, and `OutputDebugString`
  carries the full line. Uninstall removes the record; the service of an
  instance that is a bridge, or has a shape no driver can carry, removes
  an old one (a reused instance number).
- A driver DLL older than 0.1.194 shows 8 x 8 whatever the record says; a
  held DLL is replaced only by an install with the DAW closed (see
  `daw-device-switch.md`). Until every DAW PC has it, start a DAW only after
  its dasio instance is up (dtray shows it running).

## The start-up counts (`startup::Split`)

- The first 5 min after the device serves are its start-up window, on every
  start.
- In the DAW kind, a DAW that attaches opens a new window from the last
  tick (`Split::restart_window`). The owner's 21.11.2026 rule: misses count
  only from some minutes after a DAW's start.
  - `startup::Attach` decides an attach: a DAW off at the last tick, seen
    off by a loop pass since (`Counts::peek`, every 100 ms: an engine
    toggle), or on another section (a rate change re-serves).
  - A stop and start within one loop pass is not seen.
  - The log line is `a DAW attached: its start's counts are start-up
    counts for a new window`.
  - The start-up counts sum every window's.
- The split counters in both counts lines are the PHASE's counts, named in
  `phase="start-up"|"running"`.
- Each window's end logs the start-up counts so far: `the start-up window
  ended: ...`.
- A total since the start is that line's value plus the running value.
  Compare two counts lines only within one phase.
- The tray line's `late N/min (M total)`: M is the phase's count, so after
  the window it is the running total. The ` · at start-up: ...` part beside
  it holds the rest.
- NOT split: peaks (`late_max_us`, `gap_max_ms`, `max_process_us`);
  progress counts (`blocks`, `callbacks`, `to_asio_pulls`, `seq`/`ack`,
  `latency_reads`, `wait_gives`); gauges; the `from_asio_pull` view; dstack's own status
  and dcontroller's figures; the per-minute CSV (already per-minute
  deltas).
- A counter that went down restarted: a new driver run (the runner's counts
  are per run), or a new section after a rate change. This is the same
  restart `LateWindow` detects, but here the whole new value counts.
  A restart whose new count passes the old one within a tick (10 s) is
  undercounted.
- The split's glue lives in `run/counts.rs` and `run_bridge/counts.rs`.
  Both are excluded from mutants and guarded as text in
  `startup/tests.rs`.
  - DAW kind: the whole counts line.
  - Bridge: the totals and the named `Shown`. The "bridge counts" line
    itself stays in `run_bridge.rs`: its own text guards need it there.
- A new split counter goes into its totals array and the destructuring
  after `shown`, in the same order, in BOTH the tick and its
  `startup_ended` log.
- If the status shows the counter, it also goes into the status read
  (`serve::header_totals`, which the tick and the status share, or
  `StatusSplit::shown`) and into `app_status::DAW_STARTUP` /
  `BRIDGE_STARTUP`.
- The status JSON's start-up keys come LAST (`,"phase":...`). Older tests
  match runs of keys between `pc_profile_problems` and `kernel_tx`, so a
  key inserted there splits them. The bridge's runs also reach back from
  `pc_profile_problems` through the lateness bins and converter delays
  (`bridge_figures.rs`), so a new bridge key goes after `state`, as
  `low_latency` does (dasio#237). In the DAW object, `low_latency` sits
  between `heartbeat_ms` and `pc_profile_problems`.
- Text guards on the bridge counts line:
  - `app_status/tests.rs`: `late_callbacks = c.late_callbacks,`, then
    `late_bins = ?c.late_bins,` right before `late_max_us = s.late_max_us,`;
  - `app_status/tests/bridge_figures.rs`: `late_bins = ?c.late_bins,`
    inside the tick.

## The device's losses over the network (dstack issue 673, 0.1.247)

- Any PC on the Dante network reads them with dstack's `info::client::loss_figures`, twice, and takes the difference. dasio's part (`losses.rs`): `app_missed` = `driver_missed`, `app_late` = late + stale, `app_startup_missed` = all three of every start-up window.
- dasio hands them over at the 10 s counts tick: read the second time at least 12 s after the window's end.
- A rise of `app_startup_missed`, or a new `run_start_unix_ms`, means a DAW (or the device) started inside the window: it proves nothing then.
- A DAW that is stopped loses nothing in any count, its output is plain silence: only a check of the sound itself sees that.
- The bridge kind hands nothing over; its underruns are in its bridge figures.
