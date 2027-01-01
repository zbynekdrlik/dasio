---
paths:
  - "drivers/ndis-pacer/**"
  - "crates/dasio/src/kernel_tx*"
  - "crates/dasio/src/kernel_tx/**"
---

# dasio's NDIS filter (dasio_pacer)

## dasio never runs without it (dasio#125, owner 15.11.2026)

- Every instance on a real clock sends audio through the filter: no
  `--kernel-tx` / `-KernelTx` any more. The device refuses to start when
  `\\.\dasiopacer` cannot be opened, and `install.ps1` refuses an
  instance whose adapter has no `dasio_pacer` binding. Only `-TestClock`
  (CI) runs without it.
- A new PC: Secure Boot off, `bcdedit /set testsigning on` + reboot, the
  filter (`drivers/ndis-pacer/scripts/install.ps1 -Adapter <Dante NIC>`),
  then dasio. mbc and dsg ran without it until 15.11.2026.

## Reinstalling it on a PC where dasio runs

- Each dasio instance holds `\\.\dasiopacer` open. A
  filter whose device is open cannot unload. With RxRingEnable 1 every
  dstack app on the PC (dlisten, dsend) may hold it too. Stop the dasio
  services and end those apps first, then `netcfg -u dasio_pacer`, then `install.ps1 -Adapter <NIC>
  -RxdCpu <n>`, then start the services again.
- `install.ps1 -RxdCpu` writes the service's Parameters (RxdEnable,
  RxdCpu). Give the CPU layout's rxd CPU (`dasio pc-profile layout`: the
  last system CPU or the last of the NIC's own core, FOH 3, dsg 0); dasio's baseline checks and sets it.
- Run the whole sequence from one scheduled task (Interactive, Highest):
  the MCP shell's call can end while the NIC rebinds.
- Check afterwards: the sys file's hash, `rxd.ps1 status`, and `ktx.ps1
  status` (Ready 1, Failed 0, TxNoSlot 0). Each dasio log must have
  "audio TX goes through dasio's NDIS filter (kernel TX)".

## Dante on a VLAN adapter (dasio#151)

- The filter sits on the physical NIC; dasio passes the VLAN ID in
  `DASIO_TX_SEND.Tag` and the filter puts it into the NBL's
  `Ieee8021QNetBufferListInfo`; the miniport inserts the tag. dasio
  refuses to start there on a NIC whose `*PriorityVLANTag` is not 2 or 3 and
  on a filter older than the tag. `ktx.ps1 tag`: the last send's VLAN.
- A new filter capability gets its own IOCTL, never a newer
  `DASIO_KTX_STATUS`: an older dasio.exe reads no record of a version it does
  not know and would not start (a filter updated before dasio, a rollback).
- A tagged frame keeps the VLAN adapter's source MAC (ARP answers with it).
- The VLAN adapter is never directly on its NIC in `GetIfStackTable`: each
  filter between them is an interface of its own (11 > 26 > 25 > 24 > 23 >
  14 on a PC at SNV). `kernel_tx::below` follows the whole chain;
  `Get-NetAdapter`'s LowerLayerInterfaceIndices names only the first step and
  does not list the filter interfaces.
- Proving the tag on the wire without any real receiver (songs-snv,
  19.12.2026, dasio#151): dev1 is the receiver.
  - dev1's Dante VLAN interface is `enp38s0.70` (`dstack-deps.md`; `ip -br
    addr` prints it with an `@enp38s0` suffix, which is not part of the
    name). Linux counts only frames tagged 70 there.
  - Build `dstack-dev` in dstack's source at the tag dasio pins: cargo's
    own `~/.cargo/git/checkouts/dstack-*/<rev>/`, where `<rev>` is the
    first 7 hex digits after `#` in `Cargo.lock`'s dstack `source` line,
    or a clone at the tag. Run `CARGO_TARGET_DIR=<scratch> cargo build
    --locked --release -p dstack --bin dstack-dev`. The binary is
    `<scratch>/release/dstack-dev`.
  - Run it, no root needed: `dstack-dev peer --iface enp38s0.70 --name
    <test name> --rx-from <device>:<TX label> --rate <the device's rate>
    --latency-ms 40 --status <file>` (songs-snv: 96000). It asks the PC
    for one flow.
  - Read `/sys/class/net/enp38s0.70/statistics/rx_packets` during the flow
    and after SIGTERM. One flow at 96 kHz, fpp 32, is 3000 packets/s; the
    background is about 20/s.
  - Keep the flow over 70 s. The PC's `kernel TX: the filter took every
    frame ... vlan=70 frames=` line comes once a minute and counts the
    last 10 s of all media TX frames the filter sent on that adapter (a
    window with `no_slot` or `failed` logs a warning at once instead).
    Compare the line during the flow with the one before it: songs-snv
    had `frames=0` before and `frames=29798` during, about 3000/s.
  - The peer's late/hole counts mean nothing: it runs on the system clock.
  - Afterwards dcontroller keeps the gone device under `absent` for days.
    Stop the peer first, then ask the dcontroller peer to drop it
    (`POST /api/forget {"device":"<name>"}`; its API is read-only from
    here).

## Other traffic is sent only in the filter's own DPC (dasio#333)

- rt640x64 finishes a send inside `NdisFSendNetBufferLists`, so
  `FilterSendNetBufferListsComplete` runs in any sending thread, the audio
  TX thread inside `IOCTL_DASIO_TX_SEND` included. Never send, complete
  upward or arm a timer there. Until 0.1.240 the pacer's pump ran there: a
  1.6 MB answer of another program put its packets into the audio thread's
  send, up to 1.1 ms late (FOH, 20. and 22.12.2026).
  Test it with a song on FOH over its part changes: pulling the same answer
  from dev1 with the song stopped raised no delay with the old filter either.
- `paceDpc` does that work on `RxdCpu` (CPU 0 without one): 64 finished
  sends up and 16 packets down a run. The decisions are `pacer_tx_done` and
  `pacer_tx_dpc` in the core, tested with a miniport that finishes inline.
- A DPC that queues itself again never lets its CPU below DISPATCH_LEVEL;
  after 120 s the DPC watchdog stops the PC (0x133). So after 32 runs in a
  row with packets still waiting the timer starts the next run.
- A DPC queued for another CPU waits there unless its importance is
  MediumHigh or High (Microsoft's "Organization of DPC Queues").

## Deferred receive (rxd)

- `rxdDpc` (the core's `pacer_rxd_dpc`, host tests) ends a run by time, 100 us (`PACER_RXD_LIMIT`), and queues itself again behind the
  CPU's other DPCs; TCP goes up 8 at a time, discovery one by one. A limit by count (64, until 1.0.34) was 12.4 ms on songs-snv: a
  multicast discovery packet costs Windows about 0.2 ms there (each listener, each with the firewall's check), and the USB Dante card's
  DPCs on the same CPU waited (kernel trace, 1.1.2027, dasio#396). `rxd.ps1 status` `LongestRun` (100 ns units, since the filter was attached).
- `LongestRun` far over the limit is one discovery packet, which cannot be cut: songs-snv read 3.7 ms with 1.0.35 and lost nothing. Most of
  it is Windows' firewall looking at the packet anew for each listener (`WfpAleReauthorizeInboundConnection`; stacks by
  `dasio-stk.wprp`, `etl-cut.ps1 -StackCpus 1`). It matters only where the filter and the card share a CPU.
- CI's artifact `dasiopacer-<sha>` holds the four driver files only; the PC's package also needs `drivers/ndis-pacer/scripts/*.ps1` and a `SHA256SUMS`.
- After 32 runs in a row with packets still waiting the CPU rests 50 us, up to a timer tick of 0.5 ms (0x133, as on the send side): only the
  timer starts the next run, no arrival does.
- `RxdCpu` is apart from the Dante card's interrupts wherever the PC has more than one system CPU. A PCIe card stays where RSS puts it; a USB
  card's wander over the system CPUs until the power plan fixes them on CPU 0 (`SUB_INTSTEER` mode 5, `pc-profile.md`). Up to 8 CPUs both are
  on CPU 0 (dsg): there only the time limit protects the card.
- Update dasio before the filter: an older dasio calls a newer filter's status "not known here".

## Kernel RX rings (dasio#27 B23)

- Off while the service's `Parameters\RxRingEnable` is 0 or missing; any
  other REG_DWORD turns it on (write 1). It is read with RxdEnable when the
  driver loads: a reinstall, a reboot or a reload of the
  driver (`sc stop`/`sc start dasiopacer`, below) applies it, a NIC pause does not. Off: `IOCTL_DASIO_RX_OPEN` answers
  STATUS_NOT_SUPPORTED and the receive path reads one count.
- Every Parameters value (RxdEnable, RxdCpu, TxMaxOut, RxRingEnable,
  NicThreadPriority) is read in a query of its own (`pacer_params_read`): a value of another
  type (`reg add` without `/t` makes a REG_SZ) keeps only its own default
  (TxMaxOut 200, never unbounded; RxdCpu -1; the switches off), shows in `rxd.ps1 status` ParamBad (bit 0 RxdEnable, 1 RxdCpu,
  2 TxMaxOut, 3 RxRingEnable, 4 NicThreadPriority) and is logged with DbgPrintEx. In one shared
  query it had turned rxd off and left media TX unbounded (proven fixed on
  mbc, 16.12.2026).
- The decisions (parse, match, the ring's producer, steal or not, the port
  set, the NBL chain work through a next-linked node) are
  `core/rx_ring.c`, host-tested and fuzzed in `pacer-core` (100 % of its
  lines); the NDIS/IOCTL glue is `driver/rxring.c`. filter.c and device.c
  get only hook calls. Ring layout: `core/rx_ring.h`. The MSVC host test
  compiles the same interlocked branch the x64 driver runs (one `_MSC_VER`
  branch for both). x64 only: rx_ring.c stops an ARM64 build with
  `#error` (no CI build, no acquire load there) until one is added.
- The receive path parses each frame on the stack with no lock; it takes
  the RX ring lock only for a frame on a port some ring's table names
  (`pacer_rx_ports`: one bit per port, rebuilt under the lock), and does
  nothing while no ring names a port. What keeps a still-named port safe
  from a racing reader is `named()`: the rebuild's clear pass skips every
  port some table still names, so its bit is never cleared (the order of
  setting and clearing adds nothing to that). The lock sits alone on its
  cache lines, and a cache line separates the lock-free port count from
  the Scratch the lock holder writes. Each frame gets its own receive
  time. Readers' events are set after the lock, through a reference of
  their own.
- The rings take untagged Dante only (no PC with a tagged Dante leg may
  use them yet, dasio#151): a frame with a
  VLAN ID (a tag in the frame, or one the NIC took off; a priority tag,
  VLAN ID 0, counts as untagged both ways) never goes into a ring (status
  Tagged); nor does one whose IP or UDP checksum the NIC
  found bad (BadChecksum). Both go up as ever. A 0.0.0.0 entry matches
  only a frame to a unicast MAC (never a subnet broadcast).
- Steal mode: NBLs that may pend are split (stolen ones returned to the
  miniport, the chain untouched when none is); a chain that cannot pend is
  decided 64 NBLs a segment, then the kept NBLs go up in runs of
  consecutive ones (the whole chain when it is one segment and none was
  taken), each run's last link restored right after. While no attached
  ring steals (copy mode), a chain that cannot pend is only offered, never
  taken, and goes up whole however long.
- The reader's contract (filteruser.h): a non-inheritable handle; stop
  reading before RX_CLOSE or the handle's close (the mapping goes at
  once); RX_CLOSE before a second RX_OPEN on one handle; an orphan (owner
  gone, a duplicated handle alive) stays attached until that handle
  closes.
- A ring belongs to its handle and its process: mapped in RX_OPEN's
  context, unmapped in RX_CLOSE (owner only) or IRP_MJ_CLEANUP. A last
  close from another process leaves the memory allocated and mapped (a
  leak, never a free under a live mapping).
- A pause or detach of the filter detaches every ring (`rxring.ps1 status`
  Attached 0, the ring's detached word 1, its event set): the reader closes
  and opens again. IRP_MJ_CLOSE frees a ring an RX_OPEN on an overlapped
  handle attached after the cleanup.
- An older filter answers codes 23-26 with success and no output (device.c's
  default case): a reader checks the output's size.
- `rxprobe.ps1 -IfIndex <n> -Port <ports> [-Address <own IP>] -Seconds 60`
  opens one ring in copy mode, reads it and prints the filter's counts and
  the reader's. Good: Delivered = Frames, every port's Frames > 0, Detached
  False, the error counts (Full, TooBig, Tagged, BadChecksum, BadSequence,
  BadSlot) 0; all zero Frames prove nothing (a wrong port or address). The
  ports are the device's RX ports (dcontroller's `carriage` shows
  `-> <IP>:<port>`). It refuses to start while another ring is open.
  Call it with `&` (through `-File` the port list arrives as one string).
- The NIC may join several packets of a flow into ONE frame (UDP receive
  coalescing) before the filter sees it: on mbc (RTL8156B, NDIS 6.89)
  16.12.2026 0.1-1.1 % of the frames, from every sender (the hardware
  AIC128-D too), 2-9 packets and more; one IP/UDP header with the run's
  lengths. `netsh int udp set global uro=disabled` changed nothing in 60 s.
  The filter splits a run by NDIS's SegCount/SegSize (`pacer_rx_set_run`,
  used only when it fits the payload), one slot per packet; the counts are
  packets. Proven on mbc 16.12.2026 (480 s: only one length, TooBig 0). The probe's Lengths must show one audio length per port: a
  multiple of it means NDIS gave no usable size. A slot's copied IP/UDP
  headers keep the run's lengths: read the slot's payload offset and length.
- RxRingEnable is read at the driver's load; `sc stop dasiopacer` + `sc
  start dasiopacer` with the dasio service stopped reloads it in under 1 s,
  with no reinstall (mbc 16.12.2026). The REG_SZ proof is done there:
  ParamBad 8, rxd on, TxMaxOut 200. Any other process holding a ring
  (dlisten, dsend: every dstack app opens one) must be ended first: with a
  handle open `sc stop` stays in STOP_PENDING, gives the rings no detach
  signal, `sc start` fails with 1056 and dasio does not start (os error
  433; mbc was without its device for 50 s, 16.12.2026). After the stop
  check `sc query` reads STOPPED before the start.
- Traffic between two devices on one PC never passes the filter, so a ring
  gets nothing of it: dstack before v0.6.304 left such a receiver silent
  (dlisten on mbc). After switching RxRingEnable, check every Dante
  receiver on the PC in dcontroller, not only dasio's, also after each
  app's next start.
- **The ring stays off on every PC** (decided 26.12.2026, dasio#27, after a day with it on mbc between 14 h and 1 h without): it lost
  nothing itself (dasio 1.0.9, dstack v1.0.5, `NicThreadPriority` 16, `PendingReceives` 64), and it prevents nothing, because our
  losses arise below the filter (the card without interrupts) or at the sender. Steal mode starts above that point too. The trials
  of 18., 19. and 22.12. lost about 1 ms of every flow again and again only while a ring was open; since dstack's fixes (dstack
  issue 464) and the card's raised threads that has not come back. Do not switch it on again without a loss whose cause lies above the filter.
- Every dstack program holds a ring handle, smixer's engine too, and smixer's server starts that engine again within 2 s:
  disable the task `\smixer\engine` for the reload and enable it after (26.12.2026).
- To find where a gap's frames went, compare counts from before and
  after it, never a rate times the time (a gap is ~2 ms). Read two
  things: dstack's status JSON `rx_ring` (`packets` = read from the
  ring, `copies` = the same flows' socket datagrams, copy mode) and
  `rxring.ps1 status`.
  - `packets` and `copies` rise alike: the frames reached neither the
    ring nor the socket. Lost before the filter (NIC, USB, switch, or a
    CRC failure: the NIC drops those, so read its receive errors), or
    damaged.
  - `copies` rises more: the frames passed the filter and were not read
    from the ring. Delivered short as well: the ring did not get them.
    Delivered complete: lost in dstack's reader.
  - Full > 0: the ring was full, dstack's reader drained too late.
  - BadChecksum > 0 (only frames whose headers still match a table): a
    good Ethernet CRC, but the NIC's own IP/UDP checksum check failed.
    The frame was damaged inside the NIC before that check, or before
    the last CRC was written (the sender, a switch that rewrote it).
    Damage after the NIC's check (USB transfer, driver) is never
    flagged.
  - Tagged or TooBig > 0: frames the ring left out.
  - A frame with headers the filter cannot parse or match (damaged
    anywhere, flagged by the NIC or not) shows in no count.
- `Get-NetAdapterStatistics` showed 0 discards and 0 receive errors in
  one 45 s window with one gap. The chip's own RX-missed count
  (`rx_missed` in Linux's r8152, dstack#408) is not known to be in
  those statistics, so that does not clear the NIC.
- Verify on mbc first (the trial PC; dsg is PP's production bridge since
  18.11, no trials there), copy mode: Delivered = the flow's packets,
  Full 0, the ring's times against dstack's arrivals, and the longest DPC
  of `dasiopacer.sys` with a ring open; then steal. While a ring names a
  port, every frame of an indication (a segment of 64 for a chain that
  cannot pend in steal mode) waits until all of it has been offered, PTP
  319/320 frames included: compare the PTP follower's jitter with and
  without a ring open. A filter reinstall rebinds the
  NIC, and mbc's only NIC carries the remote path: a dead-man script at a
  fixed time, or someone at mbc.
- The before/after check, for a ring going on anywhere:
  - Count two lines per hour. One is `the TX schedule starts again`, per
    TX slot, single lines only (about a tick of oversleep). List the
    dstack#534 bursts apart: that line every ~34 ms for ~0.5 s.
  - The other is `RX packets missing from a flow`. dstack writes it per
    flow, so one whole-PC gap gives a line for each flow (about 6 on
    mbc).
  - Three spans, the same dasio version in all: at least 10 h before, at
    least an hour with the ring on, at least an hour with it off again.
    Count the last hour before the switch on its own, so a rise that
    began earlier shows.
  - Compare hours with a camera-box E2E only with such hours, and idle
    hours with idle ones. So each span needs a full hour of the same kind.
  - Read every receiver of the PC's TX flows: dcontroller's late history
    (`/api/history/{device}`) and the receiver's own missing-packet
    lines. On mbc, also ask camera-box for the stream box's holes.
- `pacer-driver` needs `pacer-core`: an MSVC warning in a host test skips
  the driver build (C4310: a cast that truncates a constant, PR #216).

## The card's own threads (NetAdapterCx, dasio#24)

- A NetAdapterCx card receives and sends in System threads of priority 8.
  Only code inside such a thread may raise it (OpenThread for a priority is
  refused, also for SYSTEM, build 26100), and its knobs under
  `NDIS\Parameters\Reserved` cannot even be read. So the filter does it;
  `install.ps1` sets 16 on such a card by itself when no earlier install
  left a value (`scripts/nic-threads.ps1`, copied beside it).
- Measured on mbc (24.12.2026, Live with its set, 3.5 s traces): the longest
  wait of the receive thread went from 802 to 120 us, of the send thread from
  703 to 52 us. The swap costs 5 s of sound (`dasio-1` stopped, filter out and
  in); Live stays open.
- The filter also keeps those threads off `RxdCpu`, its own DPCs' processor (`nicThreadPlace`, `NicThreadCpus` in `rxd.ps1 status`,
  since 1.0.22). During a transfer out of the PC those DPCs hold it in chains (92 in 1.76 ms), Windows put the receive thread there between
  two of them, and it stood still for 1.95 ms with any priority (mbc, 28.12.2026). Such a stop in a trace: one long run of the thread
  with `dasiopacer.sys` DPCs inside it.
- A thread's affinity goes before `ReservedCpuSets`: a mask that names a reserved processor lets the thread onto it. So the filter leaves
  the reserved ones out too (read at its load); without any affinity these threads never ran on them (0 of 25,000 runs).
- Never set it for a card on `rt640x64`: that driver completes sends inside
  the sending thread, so a file server's system thread would be raised.
  `install.ps1` refuses it (the driver's file must name NetAdapterCx).
- **A value in the registry proves nothing: an older filter ignores it.** songs-snv had 16 written and a filter without it: the card
  stood still for up to 19 ms at a time (1.1.2027, dasio#396). `dasio pc-profile check` asks the running filter since 1.0.34.
- A script that runs the filter's `install.ps1` twice (a swap with a way back) starts each run in a PowerShell of its
  own: `Add-Type` keeps `DasioRxd`, the second run in one process throws and leaves the receive thread off (27.12.2026).
- `netcfg -u` deletes the service with all its Parameters: give every value
  again at the next install.
- The CI build is the only full compile of the driver. A local
  `x86_64-w64-mingw32-gcc -fsyntax-only` with mingw's `ddk` headers has
  ~200 errors of its own; only the difference to the version before tells.

## Changing a status struct

- `ktx.ps1 status` splits the reply into records of a fixed field count.
  A new field in `DASIO_KTX_STATUS` (or the RXD/PACER ones) needs the
  script's name list and the version constant changed in the same commit.
- `rxd.ps1` and `rxring.ps1` split by each record's own Version
  (`scripts/records.ps1`, tested in `tests/test_records.ps1`), so new
  scripts read an older filter: a new version appends its fields behind a
  `// Version N:` marker in the struct, the script's `$layouts` gets the
  version, and the struct's `C_ASSERT` its size;
  `scripts/test_pacer_status.py` ties names, versions and sizes to
  `filteruser.h`.

## Media TX

- Media TX shares the test stream's slots and NBL pool, and completes
  through `ktxDone`.
- Two FOH devices send about 150 000 frames a second. With Realtek 10.79
  the miniport sometimes holds completions for milliseconds, so the slot
  count is sized for ~27 ms (`KTX_SLOTS`).
- When the slots run out, frames go back to the caller's UDP socket. The
  status counts them in `TxNoSlot`.
- Do not let media TX use every slot. With up to ~448 frames out, Realtek
  10.79 failed frames with NDIS_STATUS_RESOURCES (0xC000009A), and each
  failure was a hole at the receivers. `TxMaxOut` (Parameters, or `ktx.ps1
  txset`) bounds the frames out, 1..4095 (4096 is every slot);
  `install.ps1` writes 200, the
  value measured on FOH (0 failures, 0 holes overnight). Media TX is never
  unbounded since 0.1.152: a missing, unreadable, 0, 4096 or larger
  Parameters value is 200 (all but missing flagged in ParamBad and logged
  to the debug log), and `txset` refuses 0 and 4096 or more. Frames over the bound
  go to the socket and count in `TxNoSlot`.
- Copy the WHOLE `drivers/ndis-pacer/scripts` folder to a PC, never single
  scripts: `rxd.ps1` and `rxring.ps1` load `records.ps1` beside them since
  0.1.152, and without it every action of theirs fails (`install.ps1
  -RxdCpu`, `health.ps1`'s pacer status). The `dasiopacer-<sha>` artifact
  (sys, inf, cat, cer) carries no scripts.

## Test PCs and NIC drivers

- A test PC runs the current filter build or none, never a leftover one.
  Record which on the ticket.
- On a PC with one NIC, record on the ticket why, before any NIC driver
  install or uninstall. After it, ping the gateway with 1472-byte packets
  and see 0 % loss before leaving the PC.
- After a `/force` uninstall, never leave a PC on a fallback driver without
  saying so on the ticket.
- Never turn interrupt moderation off on a USB NIC. An AX88179 lost the
  PC's network that way (dasio#1, 5.11.2026). Middle is the known-good
  setting.

## Parsing the filter's replies

- A walk over a reply must end even when a size is wrong. A mutant that
  stopped `parse_status` advancing grew its Vec until the mutation runner
  ran out of memory; CI showed only "The runner has received a shutdown
  signal" ~80 s into `cargo mutants` (three times, 13.11.2026). Bound the
  walk by a count a test can check (`MAX_STATUS_RECORDS`), not by an
  iteration cap equal for valid input (that is an equivalent mutant).
