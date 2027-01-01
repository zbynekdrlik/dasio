/* dasio NDIS send pacer: the decisions (see pacer_core.h). */
#include "pacer_core.h"

#define ETH_HEADER 14u
#define ETHERTYPE_IPV4 0x0800u
#define ETHERTYPE_IPV6 0x86DDu
#define ETHERTYPE_VLAN 0x8100u
#define ETHERTYPE_QINQ 0x88A8u
#define ETHERTYPE_PTP 0x88F7u
#define IPPROTO_TCP_ 6u
#define IPPROTO_UDP_ 17u
#define TICKS_PER_SECOND 10000000u
#define PTP_EVENT_PORT 319u
#define PTP_GENERAL_PORT 320u

static uint16_t be16(const uint8_t *b) { return (uint16_t)((b[0] << 8) | b[1]); }

static int is_priority_dscp(uint8_t dscp)
{
    return dscp == PACER_DSCP_EF || dscp == PACER_DSCP_CS7;
}

static int is_ptp_port(uint16_t port)
{
    return port == PTP_EVENT_PORT || port == PTP_GENERAL_PORT;
}

enum pacer_class pacer_classify(const uint8_t *frame, uint32_t len)
{
    uint32_t at = 12;
    uint16_t type;
    int tags;

    if (frame == NULL || len < ETH_HEADER) {
        return PACER_OTHER;
    }
    type = be16(frame + at);
    for (tags = 0; tags < 2 && (type == ETHERTYPE_VLAN || type == ETHERTYPE_QINQ); tags++) {
        at += 4;
        if (len < at + 2) {
            return PACER_OTHER;
        }
        type = be16(frame + at);
    }
    at += 2;

    if (type == ETHERTYPE_PTP) {
        return PACER_PRIORITY;
    }
    if (type == ETHERTYPE_IPV4) {
        uint32_t ihl;
        if (len < at + 20 || (frame[at] >> 4) != 4) {
            return PACER_OTHER;
        }
        if (is_priority_dscp((uint8_t)(frame[at + 1] >> 2))) {
            return PACER_PRIORITY;
        }
        ihl = (uint32_t)(frame[at] & 0x0F) * 4u;
        if (ihl < 20 || frame[at + 9] != IPPROTO_UDP_) {
            return PACER_OTHER;
        }
        /* A later fragment carries no UDP header. */
        if ((be16(frame + at + 6) & 0x1FFFu) != 0) {
            return PACER_OTHER;
        }
        if (len < at + ihl + 4) {
            return PACER_OTHER;
        }
        return is_ptp_port(be16(frame + at + ihl + 2)) ? PACER_PRIORITY : PACER_OTHER;
    }
    if (type == ETHERTYPE_IPV6) {
        uint8_t tclass;
        if (len < at + 40 || (frame[at] >> 4) != 6) {
            return PACER_OTHER;
        }
        tclass = (uint8_t)(((frame[at] & 0x0F) << 4) | (frame[at + 1] >> 4));
        if (is_priority_dscp((uint8_t)(tclass >> 2))) {
            return PACER_PRIORITY;
        }
        if (frame[at + 6] != IPPROTO_UDP_ || len < at + 40 + 4) {
            return PACER_OTHER;
        }
        return is_ptp_port(be16(frame + at + 40 + 2)) ? PACER_PRIORITY : PACER_OTHER;
    }
    return PACER_OTHER;
}

void pacer_rate_for(uint64_t link_bps, uint32_t percent, uint32_t burst_bytes, uint32_t tick_100ns,
                    uint32_t min_burst, uint64_t *rate, uint32_t *burst)
{
    uint64_t b;

    if (link_bps == 0 || link_bps == (uint64_t)-1 || percent == 0) {
        *rate = 0;
        *burst = 0;
        return;
    }
    if (percent > 100) {
        percent = 100;
    }
    *rate = link_bps / 8u * percent / 100u;
    b = burst_bytes != 0 ? burst_bytes : *rate * tick_100ns / TICKS_PER_SECOND;
    if (b < min_burst) {
        b = min_burst;
    }
    *burst = b > 0xFFFFFFFFu ? 0xFFFFFFFFu : (uint32_t)b;
}

void pacer_init(struct pacer *p, uint64_t rate, uint32_t burst, uint64_t now)
{
    struct pacer zero = {0};
    *p = zero;
    p->rate = rate;
    p->burst = burst;
    p->tokens = burst;
    p->last = now;
}

void pacer_note_priority(struct pacer *p)
{
    p->priority_sent++;
}

/* Adds the tokens earned since the last refill, never above the burst.
 * The time a fraction of a byte would take is kept for the next refill,
 * so the rate holds however often this runs. A clock that went back adds
 * nothing. */
static void refill(struct pacer *p, uint64_t now)
{
    uint64_t missing;
    uint64_t full;
    uint64_t elapsed;
    uint64_t earned;

    if (now <= p->last || p->rate == 0) {
        return;
    }
    missing = (uint64_t)((int64_t)p->burst - p->tokens);
    /* Ticks until the bucket is full again. */
    full = missing * TICKS_PER_SECOND / p->rate + 1u;
    elapsed = now - p->last;
    if (elapsed >= full) {
        p->tokens = p->burst;
        p->last = now;
        return;
    }
    earned = elapsed * p->rate / TICKS_PER_SECOND;
    p->tokens += (int64_t)earned;
    p->last += earned * TICKS_PER_SECOND / p->rate;
}

static int may_go(struct pacer *p, uint64_t now)
{
    if (p->rate == 0) {
        return 1;
    }
    refill(p, now);
    return p->tokens > 0;
}

static void go_down(struct pacer *p, uint32_t bytes)
{
    if (p->rate != 0) {
        p->tokens -= bytes;
    }
    p->admitted++;
}

int pacer_offer(struct pacer *p, uint32_t bytes, uint64_t now)
{
    if (!p->sending && p->queued == 0 && may_go(p, now)) {
        go_down(p, bytes);
        return 1;
    }
    p->queued++;
    p->queued_bytes += bytes;
    p->deferred++;
    if (p->queued > p->max_queued) {
        p->max_queued = p->queued;
    }
    return 0;
}

int pacer_take(struct pacer *p, uint32_t bytes, uint64_t now)
{
    if (p->queued == 0 || !may_go(p, now)) {
        return 0;
    }
    p->queued--;
    p->queued_bytes = p->queued_bytes >= bytes ? p->queued_bytes - bytes : 0;
    go_down(p, bytes);
    return 1;
}

int pacer_due(struct pacer *p, uint64_t now)
{
    return p->queued != 0 && may_go(p, now);
}

uint64_t pacer_wait(struct pacer *p, uint64_t now)
{
    uint64_t missing;
    if (p->queued == 0 || p->rate == 0) {
        return 0;
    }
    refill(p, now);
    if (p->tokens > 0) {
        return 0;
    }
    /* Tokens must reach 1 byte. */
    missing = (uint64_t)(1 - p->tokens);
    return (missing * TICKS_PER_SECOND + p->rate - 1u) / p->rate;
}

void pacer_drop_queued(struct pacer *p, uint32_t count, uint64_t bytes)
{
    p->queued = p->queued >= count ? p->queued - count : 0;
    p->queued_bytes = p->queued_bytes >= bytes ? p->queued_bytes - bytes : 0;
}

void pacer_tx_done(const struct pacer *p, const struct pacer_tx_ops *ops, void *ctx, void *chain)
{
    ops->lock(ctx);
    if (ops->running(ctx)) {
        if (chain != 0) {
            ops->keep(ctx, chain);
            chain = 0;
        }
        /* A run that sends looks for work at its end, under this lock. */
        if (!p->sending && ops->work(ctx)) {
            ops->wake(ctx);
        }
    }
    ops->unlock(ctx);
    if (chain != 0) {
        ops->up(ctx, chain);
    }
}

/* Under the lock, at the end of a run while the filter runs. Only a queue
 * that waits is worth a rest: it has the timer, finished sends have not. */
static void next_run(struct pacer *p, const struct pacer_tx_ops *ops, void *ctx)
{
    if (ops->work(ctx) && (p->queued == 0 || p->chained + 1u < PACER_CHAIN_RUNS)) {
        p->chained++;
        ops->wake(ctx);
    } else {
        p->chained = 0;
        ops->idle(ctx);
    }
}

void pacer_tx_dpc(struct pacer *p, const struct pacer_tx_ops *ops, void *ctx)
{
    struct pacer_taken taken[PACER_PUMP_BATCH];
    void *chain;
    uint32_t count;
    uint32_t i;

    ops->lock(ctx);
    chain = ops->next(ctx, PACER_DONE_SLICE);
    ops->unlock(ctx);
    if (chain != 0) {
        ops->up(ctx, chain);
    }
    ops->lock(ctx);
    if (p->sending) {
        /* A run on another CPU: sending beside it would mix the order. It
         * looks for work at its end. */
        ops->unlock(ctx);
        return;
    }
    count = ops->take(ctx, taken, PACER_PUMP_BATCH);
    if (count != 0) {
        p->sending = 1;
        ops->unlock(ctx);
        for (i = 0; i < count; i++) {
            ops->send(ctx, &taken[i]);
        }
        ops->lock(ctx);
        p->sending = 0;
    }
    if (ops->running(ctx)) {
        next_run(p, ops, ctx);
    }
    ops->unlock(ctx);
}

void pacer_split_init(struct pacer_split *s, uint32_t children)
{
    s->pending = children;
    s->status = 0;
}

int pacer_split_done(struct pacer_split *s, int32_t status)
{
    if (s->status == 0) {
        s->status = status;
    }
    if (s->pending > 0) {
        s->pending--;
    }
    return s->pending == 0;
}

uint16_t pacer_ipv4_checksum(const uint8_t *hdr, uint32_t len)
{
    uint32_t sum = 0;
    uint32_t i;
    for (i = 0; i + 1 < len; i += 2) {
        sum += ((uint32_t)hdr[i] << 8) | hdr[i + 1];
    }
    if (len & 1u) {
        sum += (uint32_t)hdr[len - 1] << 8;
    }
    while (sum >> 16) {
        sum = (sum & 0xffffu) + (sum >> 16);
    }
    return (uint16_t)~sum;
}

static void put16(uint8_t *p, uint32_t v)
{
    p[0] = (uint8_t)(v >> 8);
    p[1] = (uint8_t)v;
}

static void put64(uint8_t *p, uint64_t v)
{
    int i;
    for (i = 7; i >= 0; i--) {
        p[i] = (uint8_t)v;
        v >>= 8;
    }
}

uint32_t pacer_ktx_frame(uint8_t *frame, const struct pacer_ktx_addr *a, uint32_t payload, uint16_t ip_id,
                         uint64_t seq, uint64_t time_100ns)
{
    uint8_t *ip = frame + 14;
    uint8_t *udp = frame + 34;
    uint32_t i;
    if (payload < PACER_KTX_MIN_PAYLOAD || payload > PACER_KTX_MAX_PAYLOAD) {
        return 0;
    }
    for (i = 0; i < 6; i++) {
        frame[i] = a->dst_mac[i];
        frame[6 + i] = a->src_mac[i];
    }
    put16(frame + 12, 0x0800u);
    ip[0] = 0x45;
    ip[1] = (uint8_t)(a->dscp << 2);
    put16(ip + 2, 20u + 8u + payload);
    put16(ip + 4, ip_id);
    put16(ip + 6, 0x4000u);
    ip[8] = 64;
    ip[9] = 17;
    put16(ip + 10, 0);
    for (i = 0; i < 4; i++) {
        ip[12 + i] = a->src_ip[i];
        ip[16 + i] = a->dst_ip[i];
    }
    put16(ip + 10, pacer_ipv4_checksum(ip, 20));
    put16(udp, a->src_port);
    put16(udp + 2, a->dst_port);
    put16(udp + 4, 8u + payload);
    put16(udp + 6, 0);
    put64(frame + PACER_KTX_HEADER, seq);
    put64(frame + PACER_KTX_HEADER + 8, time_100ns);
    for (i = PACER_KTX_MIN_PAYLOAD; i < payload; i++) {
        frame[PACER_KTX_HEADER + i] = 0;
    }
    return PACER_KTX_HEADER + payload;
}

uint32_t pacer_ktx_due(uint64_t start, uint64_t now, uint64_t interval_100ns, uint64_t sent, uint32_t max)
{
    uint64_t total;
    uint64_t due;
    if (interval_100ns == 0 || now < start) {
        return 0;
    }
    total = (now - start) / interval_100ns + 1;
    if (total <= sent) {
        return 0;
    }
    due = total - sent;
    return due > max ? max : (uint32_t)due;
}

static int is_chatter_port(uint16_t port)
{
    return port == 5353u || port == 5355u || port == 137u || port == 138u || port == 1900u;
}

int pacer_rx_defer(const uint8_t *frame, uint32_t len)
{
    uint32_t at = 12;
    uint16_t type;
    int tags;
    uint32_t i;
    int broadcast = 1;

    if (frame == NULL || len < ETH_HEADER) {
        return PACER_RX_NOW;
    }
    for (i = 0; i < 6; i++) {
        if (frame[i] != 0xFFu) {
            broadcast = 0;
        }
    }
    if (broadcast) {
        return PACER_RX_DISCOVERY;
    }
    type = be16(frame + at);
    for (tags = 0; tags < 2 && (type == ETHERTYPE_VLAN || type == ETHERTYPE_QINQ); tags++) {
        at += 4;
        if (len < at + 2) {
            return PACER_RX_NOW;
        }
        type = be16(frame + at);
    }
    at += 2;

    if (type == ETHERTYPE_IPV4) {
        uint32_t ihl;
        uint8_t proto;
        if (len < at + 20 || (frame[at] >> 4) != 4) {
            return PACER_RX_NOW;
        }
        ihl = (uint32_t)(frame[at] & 0x0F) * 4u;
        if (ihl < 20) {
            return PACER_RX_NOW;
        }
        proto = frame[at + 9];
        if (proto == IPPROTO_TCP_) {
            return PACER_RX_BULK;
        }
        /* A later fragment carries no UDP header. */
        if (proto != IPPROTO_UDP_ || (be16(frame + at + 6) & 0x1FFFu) != 0 || len < at + ihl + 4) {
            return PACER_RX_NOW;
        }
        return is_chatter_port(be16(frame + at + ihl + 2)) ? PACER_RX_DISCOVERY : PACER_RX_NOW;
    }
    if (type == ETHERTYPE_IPV6) {
        uint8_t next;
        if (len < at + 40 || (frame[at] >> 4) != 6) {
            return PACER_RX_NOW;
        }
        next = frame[at + 6];
        if (next == IPPROTO_TCP_) {
            return PACER_RX_BULK;
        }
        if (next != IPPROTO_UDP_ || len < at + 40 + 4) {
            return PACER_RX_NOW;
        }
        return is_chatter_port(be16(frame + at + 40 + 2)) ? PACER_RX_DISCOVERY : PACER_RX_NOW;
    }
    return PACER_RX_NOW;
}

/* Under the lock: the next piece of the queue, 0 when nothing waits. */
static void *rxd_piece(const struct pacer_rxd_ops *ops, void *ctx, uint32_t *count)
{
    uint32_t n = 0;

    while (n < PACER_RXD_BULK && ops->kind(ctx, n) == PACER_RX_BULK) {
        n++;
    }
    *count = n != 0 ? n : 1;
    return ops->take(ctx, *count);
}

void pacer_rxd_dpc(struct pacer_rxd *r, const struct pacer_rxd_ops *ops, void *ctx)
{
    void *chain;
    uint32_t count;
    uint64_t packets = 0;
    uint64_t start;
    uint64_t lasted;

    ops->lock(ctx);
    if (r->running || r->resting) {
        /* A run on another CPU looks for what waits at its end; a rest ends
         * with the timer, also for a DPC that an arrival queued before it. */
        ops->unlock(ctx);
        return;
    }
    chain = rxd_piece(ops, ctx, &count);
    if (chain == 0) {
        ops->unlock(ctx);
        return;
    }
    r->running = 1;
    start = ops->now(ctx);
    do {
        ops->unlock(ctx);
        ops->up(ctx, chain, count);
        packets += count;
        lasted = ops->now(ctx) - start;
        ops->lock(ctx);
        chain = lasted < PACER_RXD_LIMIT ? rxd_piece(ops, ctx, &count) : 0;
    } while (chain != 0);
    r->running = 0;
    r->runs++;
    if (packets > r->most) {
        r->most = packets;
    }
    if (lasted > r->longest) {
        r->longest = lasted;
    }
    if (!ops->more(ctx)) {
        r->chained = 0;
    } else if (++r->chained < PACER_CHAIN_RUNS) {
        ops->wake(ctx);
    } else {
        r->chained = 0;
        r->resting = 1;
        ops->rest(ctx);
    }
    ops->unlock(ctx);
}

void pacer_rxd_arrived(const struct pacer_rxd *r, const struct pacer_rxd_ops *ops, void *ctx)
{
    if (!r->resting) {
        ops->wake(ctx);
    }
}

void pacer_rxd_rested(struct pacer_rxd *r, const struct pacer_rxd_ops *ops, void *ctx)
{
    ops->lock(ctx);
    r->resting = 0;
    if (ops->more(ctx)) {
        ops->wake(ctx);
    }
    ops->unlock(ctx);
}

int pacer_tx_next(const uint8_t *buf, uint32_t len, uint32_t *at, uint32_t *frame_off, uint32_t *frame_len)
{
    uint32_t pos = *at;
    uint32_t n;
    const uint8_t *f;
    if (pos >= len) {
        return 0;
    }
    if (len - pos < 2u) {
        return -1;
    }
    n = (uint32_t)buf[pos] | ((uint32_t)buf[pos + 1] << 8);
    pos += 2u;
    if (n < PACER_TX_MIN_FRAME || n > PACER_TX_MAX_FRAME || len - pos < n) {
        return -1;
    }
    f = buf + pos;
    if (f[12] != 0x08 || f[13] != 0x00 || (f[14] >> 4) != 4u || (f[14] & 0x0Fu) < 5u) {
        return -1;
    }
    *frame_off = pos;
    *frame_len = n;
    *at = pos + n;
    return 1;
}

void pacer_params_read(int (*read)(void *ctx, enum pacer_param which, uint32_t *value), void *ctx,
                       uint32_t tx_slots, struct pacer_params *out)
{
    int which;
    uint32_t fallback = PACER_TX_MAX_OUT_FALLBACK <= tx_slots ? PACER_TX_MAX_OUT_FALLBACK : tx_slots;

    out->rxd_enable = 0;
    out->rxd_cpu = -1;
    out->tx_max_out = fallback;
    out->rx_ring_enable = 0;
    out->nic_thread_priority = 0;
    out->bad = 0;
    for (which = 0; which < PACER_PARAM_COUNT; which++) {
        uint32_t v = 0;
        int r = read(ctx, (enum pacer_param)which, &v);
        if (r == PACER_PARAM_BAD) {
            out->bad |= 1u << which;
        }
        if (r != PACER_PARAM_READ) {
            continue;
        }
        switch (which) {
        case PACER_PARAM_RXD_ENABLE:
            out->rxd_enable = v != 0;
            break;
        case PACER_PARAM_RXD_CPU:
            out->rxd_cpu = (int32_t)v;
            break;
        case PACER_PARAM_TX_MAX_OUT:
            /* 0 once meant every slot: never again. */
            if (v == 0 || v >= tx_slots) {
                out->bad |= 1u << which;
            } else {
                out->tx_max_out = v;
            }
            break;
        case PACER_PARAM_RX_RING_ENABLE:
            out->rx_ring_enable = v != 0;
            break;
        default:
            if (v == 0 || (v >= PACER_NIC_PRIORITY_MIN && v <= PACER_NIC_PRIORITY_MAX)) {
                out->nic_thread_priority = v;
            } else {
                out->bad |= 1u << which;
            }
            break;
        }
    }
}

int pacer_nic_thread_due(struct pacer_nic_threads *s, uint64_t thread, uint64_t now_100ns)
{
    uint32_t i;
    uint32_t at = PACER_NIC_THREADS;

    /* Its own slot; else the first one that is free or whose window is
     * over. */
    for (i = 0; i < PACER_NIC_THREADS; i++) {
        if (s->slot[i].thread == thread) {
            at = i;
            break;
        }
        if (at == PACER_NIC_THREADS &&
            (s->slot[i].thread == 0 || now_100ns - s->slot[i].since_100ns > PACER_NIC_THREAD_WINDOW_100NS)) {
            at = i;
        }
    }
    if (at == PACER_NIC_THREADS) {
        return 0;
    }
    if (s->slot[at].thread != thread || now_100ns - s->slot[at].since_100ns > PACER_NIC_THREAD_WINDOW_100NS) {
        s->slot[at].thread = thread;
        s->slot[at].since_100ns = now_100ns;
        s->slot[at].count = 0;
    }
    if (++s->slot[at].count < PACER_NIC_THREAD_CALLS) {
        return 0;
    }
    s->slot[at].thread = 0;
    return 1;
}

uint64_t pacer_nic_thread_cpus(uint64_t active, int32_t dpc_cpu, uint64_t reserved)
{
    uint64_t dpc = dpc_cpu >= 0 && dpc_cpu < 64 ? (uint64_t)1 << dpc_cpu : 0;

    return (active & dpc) != 0 ? active & ~dpc & ~reserved : 0;
}

int32_t pacer_tx_tag(uint32_t word)
{
    if ((word & ~0x0FFFu) != 0 || word > PACER_TX_VLAN_MAX) {
        return -1;
    }
    return (int32_t)word;
}
