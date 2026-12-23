#!/usr/bin/env python3
"""dasio#333: how long a driver's DPC did not run on its CPU, and who held that CPU meanwhile.

    csw_dpc.py <cut file> --module ndis.sys [--cpu 0] [--min-us 200] [--tag NAME=image.exe]

First the DPCs and ISRs by CPU and module (count, total, longest), then every gap of at least --min-us between two
DPCs of --module on one CPU: the thread on the CPU when the gap began, the threads switched in during it, the longest
other DPC or ISR in it, and the kernel modules of the stacks taken on that CPU (dasio-stk.wprp, which has no ISRs).
Needs a cut whose I/D rows carry the start (etl-cut.ps1 since 0.1.242).
"""
import argparse
import bisect
import collections
import sys

import cutlib


def starts(cut):
    """The DPCs and ISRs as (start ms, end ms, cpu, routine, kind). The start counts 100 ns steps from another zero
    than the end: the shortest routine of the cut, taken as 0 long, gives the offset."""
    rows = [(r, k) for k, rs in (("DPC", cut.dpc), ("ISR", cut.isr)) for r in rs if r[3]]
    if not rows:
        return []
    off = min(round(r[0] * 1e4) - r[3] for r, _ in rows)
    return sorted(((r[3] + off) / 1e4, r[0], r[1], r[2], k) for r, k in rows)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("cut")
    ap.add_argument("--module", required=True, help="the driver whose DPCs must keep running, e.g. ndis.sys")
    ap.add_argument("--cpu", type=int, help="only this CPU (default: each one the module's DPCs ran on)")
    ap.add_argument("--min-us", type=float, default=200)
    cutlib.add_tag_option(ap)
    a = ap.parse_args(argv)
    cut = cutlib.load(a.cut, kinds="CIDTPMK", tags=cutlib.parse_tags(a.tag))
    cut.report_skipped()
    runs = starts(cut)
    if not runs:
        print("no DPC or ISR with a start time in the cut: cut the trace with this folder's etl-cut.ps1")
        return 1

    def module(addr):
        return cut.mod(0, addr).split("+")[0]

    total = collections.defaultdict(lambda: [0, 0.0, 0.0])
    for s, e, cpu, addr, kind in runs:
        t = total[(cpu, kind, module(addr))]
        t[0] += 1
        t[1] += e - s
        t[2] = max(t[2], e - s)
    for (cpu, kind, name), (n, ms, longest) in sorted(total.items(), key=lambda x: -x[1][1])[:20]:
        print(f"cpu{cpu:2} {kind} {name:24} n {n:7} total {ms:9.1f} ms longest {longest * 1e3:7.0f} us")

    want = a.module.lower()
    mine = collections.defaultdict(list)
    for r in runs:
        if r[4] == "DPC" and module(r[3]) == want and a.cpu in (None, r[2]):
            mine[r[2]].append(r)
    if not mine:
        print(f"no DPC of {a.module}" + ("" if a.cpu is None else f" on cpu{a.cpu}") + " in the cut")
        return 1
    for cpu, rs in sorted(mine.items()):
        switches = [r for r in cut.cs if r[1] == cpu]
        times = [r[0] for r in switches]
        stacks = [(ms, tid, addrs) for ms, _, tid, _, addrs, on in cut.ks if on == cpu]
        # Before the CPU's first switch its old thread ran; a CPU with no switch kept the thread of its stacks.
        first = switches[0][3] if switches else stacks[0][1] if stacks else None
        gaps = [(x[1], y[0]) for x, y in zip(rs, rs[1:]) if (y[0] - x[1]) * 1e3 >= a.min_us]
        print(f"cpu{cpu}: {len(rs)} DPCs of {a.module}, gaps >= {a.min_us:g} us: {len(gaps)}")
        for lo, hi in gaps:
            i, j = bisect.bisect_right(times, lo), bisect.bisect_left(times, hi)
            before = switches[i - 1][2] if i else first
            during = [r[2] for r in switches[i:j]]
            other = max((r for r in runs if r[2] == cpu and lo < r[1] < hi), key=lambda r: r[1] - r[0], default=None)
            print(f"{lo:10.3f} ms, {(hi - lo) * 1e3:6.0f} us: on it {'an unknown thread' if before is None else cut.who(before)}"
                  + (", then " + ", ".join(cut.who(t) for t in during[:4]) if during else "")
                  + (f"; longest other {other[4]} {module(other[3])} {(other[1] - other[0]) * 1e3:.0f} us" if other else ""))
            seen = collections.Counter()
            for ms, _, addrs in stacks:
                if lo <= ms <= hi and addrs and addrs[0] >= cutlib.KERNEL:
                    chain = [module(x) for x in addrs]
                    seen[" < ".join(m for n, m in enumerate(chain) if not n or chain[n - 1] != m)] += 1
            for chain, n in seen.most_common(3):
                print(f"           {n} x {chain}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
