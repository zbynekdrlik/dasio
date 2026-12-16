# dasio NDIS filter: the reader of a kernel RX ring (dasio#27, B23), dot-
# sourced by rxprobe.ps1 and tests/test_rxring_reader.ps1. It knows the ring's
# memory only (core/rx_ring.h), not the driver, so the test gives it a ring
# made by hand.
Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;

public sealed class DasioRxPort {
    public int Port;
    public long Frames;
    public long PayloadBytes;
    // Payload length -> frames. A Dante flow has one audio length; a multiple
    // of it is a run of packets the NIC joined (UDP receive coalescing) that
    // the filter did not split.
    public readonly SortedDictionary<int, long> Lengths = new SortedDictionary<int, long>();
    // Between two frames' receive times, and from a receive time to the
    // read, 100 ns. The age is mostly this reader's own poll (about 1 ms),
    // not the way through the kernel.
    public long GapMax;
    public long AgeMax;
    public long AgeSum;
    // Receive times that went back.
    public long TimeBack;
    internal long Last = -1;
}

public sealed class DasioRxReader {
    [DllImport("kernelbase.dll")]
    static extern void QueryInterruptTimePrecise(out ulong t);
    [DllImport("winmm.dll")]
    static extern uint timeBeginPeriod(uint ms);
    [DllImport("winmm.dll")]
    static extern uint timeEndPeriod(uint ms);
    public const uint MAGIC = 0x52585244u;
    readonly IntPtr mem;
    readonly uint slots;
    long tail;
    public long Frames;
    // Slots whose number is not the one their place says.
    public long BadSequence;
    // Slots whose lengths do not fit the slot.
    public long BadSlot;
    // The most frames found waiting in one read.
    public long MaxWaiting;
    public readonly SortedDictionary<int, DasioRxPort> Ports = new SortedDictionary<int, DasioRxPort>();

    public DasioRxReader(IntPtr address, long bytes) {
        mem = address;
        if (bytes < 4096) throw new InvalidOperationException("a ring of " + bytes + " bytes has no header page");
        uint magic = (uint)Marshal.ReadInt32(mem, 0);
        int version = Marshal.ReadInt32(mem, 4);
        slots = (uint)Marshal.ReadInt32(mem, 8);
        int slotBytes = Marshal.ReadInt32(mem, 12);
        int data = Marshal.ReadInt32(mem, 16);
        if (magic != MAGIC || version != 1 || slotBytes != 2048 || data != 4096)
            throw new InvalidOperationException("not a ring this script reads: magic " + magic.ToString("x8") + " version " + version + " slot bytes " + slotBytes + " data offset " + data);
        if (slots < 64 || slots > 4096 || (slots & (slots - 1)) != 0)
            throw new InvalidOperationException("a ring of " + slots + " slots");
        if (bytes < 4096 + (long)slots * 2048)
            throw new InvalidOperationException("a ring of " + slots + " slots in " + bytes + " bytes");
        tail = Marshal.ReadInt64(mem, 128);
    }

    public bool Detached { get { return Marshal.ReadInt32(mem, 256) != 0; } }

    long Head() {
        long head = Marshal.ReadInt64(mem, 64);
        Thread.MemoryBarrier();
        return head;
    }

    // Reads every frame published so far and gives its slot back. now: the
    // interrupt time, 100 ns. Returns the frames read.
    public int Drain(long now) { return Read(Head(), now); }

    // The same with the time taken after head is read: no frame of this
    // read came after it.
    public int DrainNow() {
        long head = Head();
        ulong now;
        QueryInterruptTimePrecise(out now);
        return Read(head, (long)now);
    }

    int Read(long head, long now) {
        long waiting = head - tail;
        if (waiting < 0 || waiting > slots)
            throw new InvalidOperationException("head " + head + " does not fit tail " + tail + " in " + slots + " slots");
        if (waiting > MaxWaiting) MaxWaiting = waiting;
        for (long n = tail; n < head; n++) {
            int at = 4096 + (int)(n & (slots - 1)) * 2048;
            long time = Marshal.ReadInt64(mem, at);
            int port = (ushort)Marshal.ReadInt16(mem, at + 18);
            int off = (ushort)Marshal.ReadInt16(mem, at + 20);
            int len = (ushort)Marshal.ReadInt16(mem, at + 22);
            int frame = (ushort)Marshal.ReadInt16(mem, at + 24);
            if ((uint)Marshal.ReadInt32(mem, at + 28) != (uint)n) BadSequence++;
            if (frame > 2048 - 32 || off + len > frame) BadSlot++;
            Frames++;
            DasioRxPort p;
            if (!Ports.TryGetValue(port, out p)) { p = new DasioRxPort(); p.Port = port; Ports[port] = p; }
            p.Frames++;
            p.PayloadBytes += len;
            long same;
            p.Lengths.TryGetValue(len, out same);
            p.Lengths[len] = same + 1;
            if (p.Last >= 0) {
                if (time < p.Last) p.TimeBack++;
                else if (time - p.Last > p.GapMax) p.GapMax = time - p.Last;
            }
            p.Last = time;
            long age = now - time;
            p.AgeSum += age;
            if (age > p.AgeMax) p.AgeMax = age;
        }
        Thread.MemoryBarrier();
        tail = head;
        Marshal.WriteInt64(mem, 128, tail);
        return (int)waiting;
    }

    // Reads for that many seconds at most, about once a ms; stops early when
    // the filter detaches the ring. Returns the seconds read.
    public double Run(int seconds) {
        ulong start, now;
        QueryInterruptTimePrecise(out start);
        now = start;
        ulong end = start + (ulong)seconds * 10000000ul;
        // Without it Sleep(1) may take a whole 15.6 ms tick.
        timeBeginPeriod(1);
        try {
            while (now < end && !Detached) {
                DrainNow();
                Thread.Sleep(1);
                QueryInterruptTimePrecise(out now);
            }
        } finally { timeEndPeriod(1); }
        return (now - start) / 1e7;
    }
}
"@
