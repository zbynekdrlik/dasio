/* dasio NDIS send pacer: the decisions, free of any kernel type.
 *
 * Windows sends every frame of a single-queue NIC in one FIFO, so a
 * Dante packet waits behind whatever bulk data (a 1.5 MB TCP answer) is
 * already queued for the NIC: up to ~5 ms at 2.5 Gbit/s (dasio#1). Linux
 * avoids this with BQL and fq_codel. The Realtek miniport takes a whole
 * burst and completes it before it is on the wire (measured), so a cap on
 * bytes "in flight" bounds nothing; this filter paces in time instead:
 * priority frames go down at once, other frames at a rate below the
 * link's with a small burst, and wait here otherwise.
 *
 * The NDIS glue (filter.c) calls these functions under its own lock. */
#ifndef PACER_CORE_H
#define PACER_CORE_H

#if defined(_KERNEL_MODE)
/* The driver: kernel types, no user-mode C library headers. */
#include <ntdef.h>
typedef UCHAR uint8_t;
typedef USHORT uint16_t;
typedef ULONG uint32_t;
typedef ULONG64 uint64_t;
typedef LONG64 int64_t;
typedef LONG int32_t;
#else
#include <stddef.h>
#include <stdint.h>
#endif

/* DSCP values that mark priority traffic: Dante audio (EF) and Dante
 * PTP / control (CS7). */
#define PACER_DSCP_EF 46u
#define PACER_DSCP_CS7 56u

enum pacer_class {
    PACER_OTHER = 0,
    PACER_PRIORITY = 1,
};

/* The class of one Ethernet frame from its first `len` bytes: priority
 * for an IPv4/IPv6 packet marked DSCP 46 or 56, a PTP frame (EtherType
 * 0x88F7) or PTP over UDP (destination port 319 or 320); everything else,
 * and anything too short to read, is other. One or two VLAN tags are
 * skipped. */
enum pacer_class pacer_classify(const uint8_t *frame, uint32_t len);

struct pacer {
    /* Other traffic may go down at `rate` bytes per second, with at most
     * `burst` bytes at once: the miniport is never handed more than that
     * ahead of a priority frame. 0 = no pacing (everything goes down). */
    uint64_t rate;
    uint32_t burst;
    /* Bytes that may go down now; below zero after a send larger than
     * what was there (the debt is paid before the next send). */
    int64_t tokens;
    /* Time of the last refill, 100 ns units (the caller's clock). */
    uint64_t last;
    /* Other sends waiting here, in order, and their bytes. */
    uint32_t queued;
    uint64_t queued_bytes;
    /* A run of the DPC (pacer_tx_dpc) sends entries it took off the queue:
     * until they are down, a new send waits behind them. */
    uint32_t sending;
    /* Runs in a row that queued the next one themselves. */
    uint32_t chained;
    /* Counters for the status line. */
    uint64_t priority_sent;
    uint64_t admitted;
    uint64_t deferred;
    uint32_t max_queued;
};

/* The rate (bytes/s) and burst (bytes) for a link of `link_bps` bits/s:
 * `percent` of the link (0 = no pacing; above 100 counts as 100), and
 * `burst_bytes`, or when that is 0 the bytes of one `tick_100ns` at the
 * rate; never below `min_burst`. A zero or unknown (all ones) link speed
 * means no pacing: rate and burst 0. */
void pacer_rate_for(uint64_t link_bps, uint32_t percent, uint32_t burst_bytes, uint32_t tick_100ns,
                    uint32_t min_burst, uint64_t *rate, uint32_t *burst);

/* `rate` bytes per second (0 = no pacing), `burst` bytes, starting full at
 * time `now` (100 ns units). */
void pacer_init(struct pacer *p, uint64_t rate, uint32_t burst, uint64_t now);

/* A priority send: it goes down at once and never uses tokens. */
void pacer_note_priority(struct pacer *p);

/* A new other send of `bytes` at time `now`. Returns 1 when it may go down
 * now (it then uses tokens), 0 when it must wait at the end of the queue.
 * Order is kept: while anything waits, a new send waits too. A send goes
 * down whenever some tokens are left, even a larger one (the debt is paid
 * by waiting before the next). */
int pacer_offer(struct pacer *p, uint32_t bytes, uint64_t now);

/* The head of the queue holds `bytes`. Returns 1 when it may go down at
 * time `now` (it then leaves the queue and uses tokens), 0 otherwise. */
int pacer_take(struct pacer *p, uint32_t bytes, uint64_t now);

/* 1 when pacer_take would let the head of the caller's queue go now. */
int pacer_due(struct pacer *p, uint64_t now);

/* Time (100 ns units) from `now` until the queue's head may go down: 0 when
 * it may now or nothing waits. The caller arms its timer with it. */
uint64_t pacer_wait(struct pacer *p, uint64_t now);

/* `count` queued sends of `bytes` in all left the queue without going
 * down (pause, cancel). */
void pacer_drop_queued(struct pacer *p, uint32_t count, uint64_t bytes);

/* Other traffic's work: its waiting entries go down, and its finished sends
 * go up, only in a DPC of the driver's own, on the CPU for other traffic.
 * The Realtek miniport finishes a send inside the send call, so a
 * completion runs in whatever thread sends, dasio's audio TX thread
 * included. Sending from there put a whole TCP burst into the audio send
 * (up to 1.1 ms late, dasio#333). */

/* What one run of the DPC does at most, so other DPCs on its CPU run in
 * between: sends that go down, finished sends that go up. */
#define PACER_PUMP_BATCH 16u
#define PACER_DONE_SLICE 64u
/* After so many runs in a row with sends still waiting, the timer starts
 * the next one: the CPU leaves DISPATCH_LEVEL for a moment. Without it a
 * long copy that costs as much CPU as its tokens take time would hold the
 * CPU there until the DPC watchdog stops the PC (bugcheck 0x133). */
#define PACER_CHAIN_RUNS 32u

/* One entry taken off the caller's queue: its send and its flags. */
struct pacer_taken {
    void *item;
    uint32_t flags;
};

/* The driver around it; `lock` is the caller's one lock. */
struct pacer_tx_ops {
    void (*lock)(void *ctx);
    void (*unlock)(void *ctx);
    /* Under the lock: moves up to `max` due entries, in order, into `out`
     * and returns their number (0 when nothing is due). */
    uint32_t (*take)(void *ctx, struct pacer_taken *out, uint32_t max);
    /* Under the lock: nothing is due now; arms the timer for what waits. */
    void (*idle)(void *ctx);
    /* Outside the lock: one entry goes down. */
    void (*send)(void *ctx, const struct pacer_taken *t);
    /* Under the lock: 1 while the filter runs. */
    int (*running)(void *ctx);
    /* Under the lock: 1 when the DPC has something to do now: finished
     * sends are kept, or a waiting entry is due. */
    int (*work)(void *ctx);
    /* Under the lock: a chain of finished sends, to go up in the DPC. */
    void (*keep)(void *ctx, void *chain);
    /* Under the lock: up to `max` kept sends as a chain, 0 when none. */
    void *(*next)(void *ctx, uint32_t max);
    /* Under the lock: queues the DPC that calls pacer_tx_dpc. */
    void (*wake)(void *ctx);
    /* Outside the lock: a chain of finished sends completes upward. */
    void (*up)(void *ctx, void *chain);
};

/* The miniport finished sends: `chain` is the other traffic among them, 0
 * when all of it was dasio's own. Keeps the chain and queues the DPC when
 * there is something to do now; sends, completes and arms nothing, whatever
 * thread it runs in (what waits for tokens has the timer already: the send
 * that queued it, or the DPC, armed it). While the filter does not run, no
 * DPC may be queued: the chain then goes up here. `p` is read and written
 * only under the lock. */
void pacer_tx_done(const struct pacer *p, const struct pacer_tx_ops *ops, void *ctx, void *chain);

/* The DPC's body: one slice up, one batch down, then the DPC queued again
 * while there is more to do now (at most PACER_CHAIN_RUNS times in a row),
 * else the timer armed for what waits. The caller's timer only queues the
 * DPC. */
void pacer_tx_dpc(struct pacer *p, const struct pacer_tx_ops *ops, void *ctx);

/* A send of many packets in one NBL (tcpip hands a TCP burst down as one
 * NBL of up to hundreds of packets, dasio#1) is split into child sends of
 * one packet each, paced one by one. The parent completes upward when its
 * last child has completed, with the first failure among them. Called
 * under the caller's lock. */
struct pacer_split {
    uint32_t pending;
    int32_t status;
};

/* A parent split into `children` (at least 1). */
void pacer_split_init(struct pacer_split *s, uint32_t children);

/* One child completed with `status` (0 = success). Returns 1 when it was
 * the last: the parent completes now with `s->status`. */
int pacer_split_done(struct pacer_split *s, int32_t status);

/* Deferred receive (rxd, dasio#1): which received frames wait for the
 * filter's own DPC. Only bulk and chatter whose upper-layer work may be
 * long: TCP, discovery (mDNS 5353, LLMNR 5355, NetBIOS 137/138, SSDP 1900)
 * and Ethernet broadcast. Everything else, Dante audio of any DSCP, PTP
 * and control included, goes up at once from the NIC's DPC; anything
 * unreadable too. */
#define PACER_RX_NOW 0
#define PACER_RX_BULK 1
#define PACER_RX_DISCOVERY 2
int pacer_rx_defer(const uint8_t *frame, uint32_t len);

/* How long one run of the deferred receive's DPC lasts, 100 ns units
 * (100 us): then it ends with the piece it is at. What a packet costs Windows is not ours: about 10 us for
 * TCP, 0.2 ms for a multicast discovery packet with many listeners, each
 * with the firewall's check. Limited by a count alone, one run took 12.4 ms,
 * and the Dante card's DPCs on that CPU waited (dasio#396). */
#define PACER_RXD_LIMIT 1000u
/* TCP packets that go up together at most; discovery goes up one by one. */
#define PACER_RXD_BULK 8u

/* The deferred receive's state; read and written under the caller's lock. */
struct pacer_rxd {
    int running;      /* a run hands packets up */
    int resting;      /* the timer starts the next run, nothing else does */
    uint32_t chained; /* runs in a row that left packets waiting */
    uint64_t runs;    /* runs that had something to do */
    uint64_t most;    /* the most packets one run handed up */
    uint64_t longest; /* the longest run, 100 ns units */
};

/* The driver around it; `lock` is the caller's one lock. */
struct pacer_rxd_ops {
    void (*lock)(void *ctx);
    void (*unlock)(void *ctx);
    /* Under the lock: the kind (PACER_RX_...) of the packet `at` places
     * behind the queue's first, PACER_RX_NOW when none is there. */
    int (*kind)(void *ctx, uint32_t at);
    /* Under the lock: takes the queue's first `count` packets as a chain;
     * 0 when none waits. */
    void *(*take)(void *ctx, uint32_t count);
    /* Outside the lock: the chain goes up to Windows. */
    void (*up)(void *ctx, void *chain, uint32_t count);
    /* The clock, 100 ns units. */
    uint64_t (*now)(void *ctx);
    /* Under the lock: 1 when more waits and the filter runs. */
    int (*more)(void *ctx);
    /* Under the lock: queues the DPC that calls pacer_rxd_dpc. */
    void (*wake)(void *ctx);
    /* Under the lock: arms the timer that calls pacer_rxd_rested. */
    void (*rest)(void *ctx);
};

/* The DPC's body: piece after piece up until the time is over (a piece:
 * TCP packets in a row, at most PACER_RXD_BULK, or one discovery packet),
 * then the DPC queued again while more waits, behind the other DPCs of its
 * CPU. After PACER_CHAIN_RUNS such runs in a row the CPU rests: only the
 * timer starts the next one. One run at a time, so the packets go up in order
 * also when the DPC runs on two CPUs. */
void pacer_rxd_dpc(struct pacer_rxd *r, const struct pacer_rxd_ops *ops, void *ctx);

/* Under the lock: packets joined the queue. */
void pacer_rxd_arrived(const struct pacer_rxd *r, const struct pacer_rxd_ops *ops, void *ctx);

/* The timer's body: the rest is over. */
void pacer_rxd_rested(struct pacer_rxd *r, const struct pacer_rxd_ops *ops, void *ctx);

/* The kernel test stream (ktx): the filter sends timed UDP frames of its
 * own straight to the miniport, below tcpip and WFP, to measure whether a
 * frame sent from the kernel goes out on time while the socket path
 * stalls (dasio#1). These build the frames and count the due ones. */

/* Ethernet (14) + IPv4 (20) + UDP (8). */
#define PACER_KTX_HEADER 42u
/* The payload carries the sequence number and the send time. */
#define PACER_KTX_MIN_PAYLOAD 16u
/* One unfragmented frame on a 1500-byte MTU. */
#define PACER_KTX_MAX_PAYLOAD 1472u

struct pacer_ktx_addr {
    uint8_t dst_mac[6];
    uint8_t src_mac[6];
    uint8_t dst_ip[4];
    uint8_t src_ip[4];
    uint16_t dst_port;
    uint16_t src_port;
    uint8_t dscp;
};

/* The IPv4 header checksum of `len` header bytes whose checksum field is
 * zero (RFC 791: one's complement of the one's complement sum). */
uint16_t pacer_ipv4_checksum(const uint8_t *hdr, uint32_t len);

/* Writes one test frame into `frame`, which holds at least
 * PACER_KTX_HEADER + `payload` bytes: Ethernet II to `a`'s MACs, IPv4
 * (DSCP `a->dscp`, identification `ip_id`, don't fragment, TTL 64, header
 * checksum), UDP between `a`'s ports (checksum 0: none, allowed on IPv4),
 * and a payload that starts with `seq` and `time_100ns` as 8-byte big
 * endian numbers, the rest zero. Returns the frame's length, or 0 when
 * `payload` is outside PACER_KTX_MIN_PAYLOAD..PACER_KTX_MAX_PAYLOAD (then
 * nothing is written). */
uint32_t pacer_ktx_frame(uint8_t *frame, const struct pacer_ktx_addr *a, uint32_t payload, uint16_t ip_id,
                         uint64_t seq, uint64_t time_100ns);

/* The frames due at `now`: one frame every `interval_100ns` from `start`
 * on (the first at `start`), minus the `sent` ones, at most `max`. 0
 * before `start`, when all are sent or when `interval_100ns` is 0. A late
 * timer fire so sends the frames it missed at once, and the sequence has
 * no gap. */
uint32_t pacer_ktx_due(uint64_t start, uint64_t now, uint64_t interval_100ns, uint64_t sent, uint32_t max);

/* Media TX (dasio#1): the dasio service's own audio frames, handed down
 * through IOCTL_DASIO_TX_SEND and sent straight to the miniport, below
 * tcpip and WFP (where Windows refuses or holds socket sends with Realtek
 * 10.79). The input packs each frame as a 2-byte little-endian length and
 * the frame: Ethernet II carrying IPv4 (no VLAN tag in the data; a tagged
 * send carries its VLAN out of band, pacer_tx_tag). */
#define PACER_TX_MIN_FRAME 42u
#define PACER_TX_MAX_FRAME 1514u

/* The next frame of the packed input `buf` (`len` bytes) at `*at`: sets
 * `*frame_off` and `*frame_len` and moves `*at` past it. Returns 1 for a
 * frame, 0 at the end of the input, -1 when the input is malformed (a
 * truncated length or frame, a length outside PACER_TX_MIN_FRAME..
 * PACER_TX_MAX_FRAME, an EtherType other than IPv4, an IP version other
 * than 4 or a header shorter than 20 bytes); `*at` then stays. */
int pacer_tx_next(const uint8_t *buf, uint32_t len, uint32_t *at, uint32_t *frame_off, uint32_t *frame_len);

/* The service's Parameters, read when the driver loads. Each value is
 * read on its own (filter.c: one registry query per value), so a value
 * that is there but unreadable (another type, e.g. a REG_SZ from `reg
 * add` without /t) keeps only its own default, never the others' (TxMaxOut:
 * 200, never unbounded)
 * (dasio#27: one bad RxRingEnable in a shared query had turned rxd off
 * and left media TX unbounded). */
enum pacer_param {
    PACER_PARAM_RXD_ENABLE = 0,
    PACER_PARAM_RXD_CPU = 1,
    PACER_PARAM_TX_MAX_OUT = 2,
    PACER_PARAM_RX_RING_ENABLE = 3,
    PACER_PARAM_NIC_THREAD_PRIORITY = 4,
    PACER_PARAM_COUNT = 5,
};

/* What a read gives: the value, nothing there (its default), or a value
 * there that could not be read (its default, and its bit in `bad`). */
#define PACER_PARAM_READ 1
#define PACER_PARAM_MISSING 0
#define PACER_PARAM_BAD (-1)

struct pacer_params {
    uint32_t rxd_enable;     /* 0 or 1, default 0 */
    int32_t rxd_cpu;         /* default -1: the receiving CPU */
    uint32_t tx_max_out;     /* 1..tx_slots - 1 when a valid value is read; otherwise min(200, tx_slots) */
    uint32_t rx_ring_enable; /* 0 or 1, default 0 */
    uint32_t nic_thread_priority; /* PACER_NIC_PRIORITY_MIN..MAX; default 0: the threads keep their own */
    uint32_t bad;            /* bit (1 << enum pacer_param) per unreadable or invalid value */
};

/* The threads that move a card's packets (dasio#24). A NetAdapterCx driver
 * brings the received packets up, and sends and completes the others, from
 * worker threads of the System process that Windows runs at priority 8, on
 * any CPU: an app's audio threads (12 and 15) push them off and they waited
 * up to 0.9 ms on a PC at work, while the card holds about 3 ms. The filter
 * runs inside those threads, so it can raise them (nothing outside may).
 * NicThreadPriority is the priority they get: above every app thread
 * outside the realtime class (15), below dasio's own threads (24 and
 * more). 0 leaves them alone. */
#define PACER_NIC_PRIORITY_MIN 16u
#define PACER_NIC_PRIORITY_MAX 23u

/* A card's thread is known by its rate: this many calls into the filter
 * (receive indications, send completions) within one window. It does
 * thousands a second; a system thread whose own multicast loops back
 * through the filter does not. */
#define PACER_NIC_THREAD_CALLS 1000u
#define PACER_NIC_THREAD_WINDOW_100NS 10000000u

/* As many threads as this are counted at once, each on its own: a card has
 * one per queue, busy side by side. */
#define PACER_NIC_THREADS 8u

/* The counts; all zero at the start. */
struct pacer_nic_threads {
    struct {
        uint64_t thread; /* 0 = free */
        uint64_t since_100ns;
        uint32_t count;
    } slot[PACER_NIC_THREADS];
};

/* Counts one call of `thread` (never 0) at `now`. Returns 1 when it is the
 * PACER_NIC_THREAD_CALLS-th of this thread within one window (its slot is
 * free again then), else 0. A call after the window starts a new count. A
 * new thread takes a free slot, or one whose window is over; with none it
 * is not counted. */
int pacer_nic_thread_due(struct pacer_nic_threads *s, uint64_t thread, uint64_t now_100ns);

/* Where a card's thread may run: on the `active` processors (a bit each)
 * without the one of the filter's own DPCs and without the `reserved` ones
 * (Windows' ReservedCpuSets: an affinity goes before that reservation, so a
 * mask that named dasio's processors would let the threads onto them). A
 * transfer out of the PC keeps
 * those DPCs running there, up to PACER_CHAIN_RUNS in a row; Windows put
 * the card's receive thread on that processor between two of them, and it
 * stood still for 1.95 ms (dasio#24). 0 = no limit: the DPCs' processor is
 * not an active one of these, or none is left. */
uint64_t pacer_nic_thread_cpus(uint64_t active, int32_t dpc_cpu, uint64_t reserved);

/* The bound on media frames out unless TxMaxOut gives a valid one: the
 * value install.ps1 writes (measured on FOH). Media TX is never unbounded:
 * with every slot out Realtek 10.79 failed frames (NDIS_STATUS_RESOURCES
 * once ~448 were out, dasio#1). Capped at `tx_slots`: only a ring of 200
 * slots or fewer (never the driver's, KTX_SLOTS 4096) gets every slot. */
#define PACER_TX_MAX_OUT_FALLBACK 200u

/* Reads every parameter through `read` (one call per value; it returns
 * one of PACER_PARAM_READ / _MISSING / _BAD and sets `*value` on READ).
 * TxMaxOut 1..`tx_slots` - 1 is the bound; missing, unreadable, 0, or
 * `tx_slots` (every slot) and above, it is PACER_TX_MAX_OUT_FALLBACK
 * (capped at `tx_slots`, see above), and flagged in `bad` unless it was
 * missing. NicThreadPriority is 0 or PACER_NIC_PRIORITY_MIN..MAX; any
 * other value is 0 and flagged. */
void pacer_params_read(int (*read)(void *ctx, enum pacer_param which, uint32_t *value), void *ctx,
                       uint32_t tx_slots, struct pacer_params *out);

/* The 802.1Q tag of a media send (dasio#151: Dante on a tagged VLAN, the
 * LAN untagged, one NIC). DASIO_TX_SEND's Tag word holds the VLAN ID in
 * bits 0-11 (1..PACER_TX_VLAN_MAX; 0 = untagged, what a dasio older than
 * the tag sends) and 0 in every other bit: the priority bits stay 0 (the
 * switches trust DSCP). The tag never goes into the frame data: the filter
 * puts it into the NBL's 802.1Q OOB and the miniport inserts it. Returns
 * the VLAN ID (0 = untagged), or -1 when the word is malformed (another
 * bit set, or VLAN 4095, which 802.1Q reserves). */
#define PACER_TX_VLAN_MAX 4094u
int32_t pacer_tx_tag(uint32_t word);

#endif
