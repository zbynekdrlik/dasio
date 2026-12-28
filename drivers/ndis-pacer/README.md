# ndis-pacer

An NDIS 6 lightweight filter for the Dante NIC of a Windows PC running dasio.

**Why.** Windows sends all frames of a single-queue NIC in one FIFO. When any
application sends a burst (a 1.5 MB HTTP answer), every Dante packet sent
behind it waits until the burst is on the wire: ~5 ms at 2.5 Gbit/s
(measured on the FOH PC and, with a controlled TCP burst, on a second PC;
dasio#1). Linux avoids this with BQL and fq_codel. TCP pacing, bbr2, QoS
policies, NIC buffer sizes and Npcap sends were measured and do not remove
the wait.

**What it does.** Priority frames (IPv4/IPv6 DSCP 46 or 56, PTP over
Ethernet, PTP over UDP 319/320) go to the miniport at once. All other frames
are paced in time: a token bucket at 85 % of the link speed with a burst of
one timer tick (~0.5 ms, Windows' high-resolution timer), so at most one
tick of other data sits ahead of a priority frame. What does not fit waits
in the filter, in order, for a DPC of its own on the CPU for other traffic
(`RxdCpu`), started by the timer or a send completion: never sent from the
audio thread (dasio#333). (A cap on bytes
"in flight" does not work: the Realtek miniport completes a whole burst
before it is on the wire; measured on iem-snv, dasio#1.)

**Kernel RX (dasio#27, off by default).** A dasio process can open a ring
(`IOCTL_DASIO_RX_OPEN`) on one adapter and name its flows (destination IPv4
and UDP port, `IOCTL_DASIO_RX_MATCH`): each received frame of those flows
is copied, with its receive time, into memory mapped into that process,
before tcpip. Copy mode keeps the socket path as it was; steal mode keeps
the frame from tcpip. The service's `Parameters\RxRingEnable` (REG_DWORD)
turns it on; `scripts/rxring.ps1 status` shows each open ring. The ring's
layout is in `core/rx_ring.h`.

**The card's own threads (dasio#24).** A NetAdapterCx
driver brings received packets up, and sends and completes the others, from
worker threads of Windows at priority 8, which an app's audio threads push
off their CPU. The service's `Parameters\NicThreadPriority` (REG_DWORD, 16
to 23; 0 or missing leaves them alone; `install.ps1` writes 16 for a
NetAdapterCx card unless `-NicThreadPriority` or an earlier install, whose
values `netcfg -u` deletes, says otherwise) is the priority the filter gives those threads, from inside them: nothing
outside may. Only for a NetAdapterCx card. `scripts/rxd.ps1 status` shows
how many are raised and the last one's id on each path. The filter also
keeps them off the processor of its own DPCs (`RxdCpu`), which a transfer
out of the PC holds for up to 2 ms, and off Windows' `ReservedCpuSets`
(`NicThreadCpus` in the same status). A thread keeps that limit until it
ends (a restart of the adapter or of Windows).

**Layout.**
- `core/` the decisions (classifier, budget queue, kernel RX's parser,
  match and ring producer), plain C with no kernel types; `tests/` their
  unit tests and fuzz targets (CI: gcc with sanitizers and a coverage
  floor on Linux, libFuzzer, MSVC on Windows).
- `driver/` the NDIS glue, from Microsoft's NDIS LWF sample (`rxring.c`:
  kernel RX's rings and IOCTLs).

**License.** This directory is a separate program from the rest of dasio:
it derives from Microsoft's Windows-driver-samples
(network/ndis/filter), which is under the Microsoft Public License
(MS-PL), so the whole directory is under the MS-PL (see LICENSE).
