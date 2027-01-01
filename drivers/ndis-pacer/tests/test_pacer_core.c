/* Unit tests of the pacer's decisions (no kernel, any C compiler). */
#include <stdio.h>
#include <string.h>

#include "../core/pacer_core.h"

static int failed;
static int checks;

#define CHECK(cond)                                                              \
    do {                                                                         \
        checks++;                                                                \
        if (!(cond)) {                                                           \
            failed++;                                                            \
            printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond);               \
        }                                                                        \
    } while (0)

/* An Ethernet frame with `tags` VLAN tags, then an IPv4 header with
 * `dscp`, `proto`, fragment field `frag`, then UDP/TCP ports. */
static uint32_t ipv4(uint8_t *f, int tags, uint8_t dscp, uint8_t proto, uint16_t frag, uint16_t dport)
{
    uint32_t at = 12;
    int i;
    memset(f, 0, 128);
    for (i = 0; i < tags; i++) {
        f[at] = i == 0 && tags == 2 ? 0x88 : 0x81;
        f[at + 1] = i == 0 && tags == 2 ? 0xA8 : 0x00;
        at += 4;
    }
    f[at] = 0x08;
    f[at + 1] = 0x00;
    at += 2;
    f[at] = 0x45;
    f[at + 1] = (uint8_t)(dscp << 2);
    f[at + 6] = (uint8_t)(frag >> 8);
    f[at + 7] = (uint8_t)frag;
    f[at + 9] = proto;
    f[at + 20 + 2] = (uint8_t)(dport >> 8);
    f[at + 20 + 3] = (uint8_t)dport;
    return at + 20 + 8;
}

static uint32_t ipv6(uint8_t *f, uint8_t dscp, uint8_t next, uint16_t dport)
{
    uint8_t tclass = (uint8_t)(dscp << 2);
    memset(f, 0, 128);
    f[12] = 0x86;
    f[13] = 0xDD;
    f[14] = (uint8_t)(0x60 | (tclass >> 4));
    f[15] = (uint8_t)(tclass << 4);
    f[14 + 6] = next;
    f[14 + 40 + 2] = (uint8_t)(dport >> 8);
    f[14 + 40 + 3] = (uint8_t)dport;
    return 14 + 40 + 8;
}

static void classify(void)
{
    uint8_t f[128];
    uint32_t n;

    /* Dante audio (EF) and PTP/control (CS7), whatever the protocol. */
    n = ipv4(f, 0, 46, 17, 0, 14336);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv4(f, 0, 56, 17, 0, 8700);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv4(f, 0, 46, 6, 0, 80);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    /* Unmarked bulk traffic: TCP and plain UDP. */
    n = ipv4(f, 0, 0, 6, 0, 80);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    n = ipv4(f, 0, 0, 17, 0, 443);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    /* Other DSCP values are not priority. */
    n = ipv4(f, 0, 45, 17, 0, 443);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    n = ipv4(f, 0, 47, 17, 0, 443);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    n = ipv4(f, 0, 8, 17, 0, 443);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    /* PTP over UDP, unmarked: event and general ports only. */
    n = ipv4(f, 0, 0, 17, 0, 319);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv4(f, 0, 0, 17, 0, 320);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv4(f, 0, 0, 17, 0, 318);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    n = ipv4(f, 0, 0, 17, 0, 321);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    /* Port 319 over TCP is not PTP. */
    n = ipv4(f, 0, 0, 6, 0, 319);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    /* A later fragment has no UDP header: its bytes are not a port. */
    n = ipv4(f, 0, 0, 17, 0x0010, 319);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    /* The first fragment (MF set, offset 0) still has its header. */
    n = ipv4(f, 0, 0, 17, 0x2000, 319);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    /* VLAN and QinQ tags are skipped. */
    n = ipv4(f, 1, 46, 17, 0, 1);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv4(f, 2, 46, 17, 0, 1);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv4(f, 1, 0, 6, 0, 80);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    /* PTP over Ethernet. */
    memset(f, 0, sizeof f);
    f[12] = 0x88;
    f[13] = 0xF7;
    CHECK(pacer_classify(f, 60) == PACER_PRIORITY);
    /* IPv6: traffic class and PTP ports. */
    n = ipv6(f, 46, 17, 4000);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv6(f, 56, 6, 80);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv6(f, 0, 6, 80);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    n = ipv6(f, 0, 17, 319);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv6(f, 0, 17, 320);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv6(f, 0, 17, 5353);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    n = ipv6(f, 0, 6, 319);
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    /* Too short or malformed: other, never a read past `len`. */
    n = ipv4(f, 0, 46, 17, 0, 1);
    CHECK(pacer_classify(f, 13) == PACER_OTHER);
    CHECK(pacer_classify(f, 33) == PACER_OTHER);
    CHECK(pacer_classify(f, 34) == PACER_PRIORITY);
    CHECK(pacer_classify(NULL, 64) == PACER_OTHER);
    n = ipv4(f, 0, 0, 17, 0, 319);
    CHECK(pacer_classify(f, 14 + 20 + 3) == PACER_OTHER);
    CHECK(pacer_classify(f, 14 + 20 + 4) == PACER_PRIORITY);
    n = ipv4(f, 1, 46, 17, 0, 1);
    CHECK(pacer_classify(f, 17) == PACER_OTHER);
    n = ipv4(f, 0, 46, 17, 0, 1);
    f[14] = 0x65; /* version 6 in an IPv4 frame */
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    n = ipv4(f, 0, 0, 17, 0, 319);
    f[14] = 0x44; /* header length 16 bytes: invalid */
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    n = ipv4(f, 0, 0, 17, 0, 319);
    f[14] = 0x46; /* 24-byte header: the port moves 4 bytes on */
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    f[14 + 24 + 2] = 0x01;
    f[14 + 24 + 3] = 0x3F;
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);
    n = ipv6(f, 46, 17, 1);
    CHECK(pacer_classify(f, 14 + 39) == PACER_OTHER);
    n = ipv6(f, 0, 17, 319);
    CHECK(pacer_classify(f, 14 + 40 + 3) == PACER_OTHER);
    f[14] = 0x40; /* version 4 in an IPv6 frame */
    CHECK(pacer_classify(f, n) == PACER_OTHER);
    /* ARP and other EtherTypes. */
    memset(f, 0, sizeof f);
    f[12] = 0x08;
    f[13] = 0x06;
    CHECK(pacer_classify(f, 60) == PACER_OTHER);
}

/* 100 ns units. */
#define US 10u
#define MS 10000u

static void pacing(void)
{
    struct pacer p;
    /* 100 MB/s = 100 bytes per microsecond, burst 10 000 bytes. */
    const uint64_t rate = 100000000u;

    pacer_init(&p, rate, 10000, 1000);
    CHECK(p.rate == rate && p.burst == 10000 && p.tokens == 10000 && p.last == 1000);
    CHECK(p.queued == 0 && p.admitted == 0);

    /* The burst goes down at once. */
    CHECK(pacer_offer(&p, 6000, 1000) == 1);
    CHECK(pacer_offer(&p, 4000, 1000) == 1);
    CHECK(p.tokens == 0);
    /* No tokens left: the next send waits. */
    CHECK(pacer_offer(&p, 1500, 1000) == 0);
    CHECK(p.queued == 1 && p.queued_bytes == 1500 && p.deferred == 1);
    /* While something waits, a new send waits too (order), even with tokens. */
    CHECK(pacer_offer(&p, 100, 1000 + 100 * US) == 0);
    CHECK(p.queued == 2 && p.queued_bytes == 1600);
    CHECK(p.max_queued == 2);
    /* 100 us later 10 000 bytes were earned: the head goes, then the next. */
    CHECK(pacer_take(&p, 1500, 1000 + 100 * US) == 1);
    CHECK(p.tokens == 10000 - 1500);
    CHECK(pacer_take(&p, 100, 1000 + 100 * US) == 1);
    CHECK(p.queued == 0 && p.queued_bytes == 0);
    CHECK(pacer_take(&p, 100, 1000 + 100 * US) == 0); /* empty */
    CHECK(p.admitted == 4);

    /* Tokens never exceed the burst, however long the pause. */
    pacer_init(&p, rate, 10000, 0);
    CHECK(pacer_offer(&p, 1, 0) == 1);
    CHECK(pacer_offer(&p, 1, 3600u * 1000u * MS) == 1);
    CHECK(p.tokens == 10000 - 1);

    /* A send larger than the tokens left still goes; the debt is paid by
     * waiting: 60 000 bytes at 100 B/us leave tokens at -50 000. */
    pacer_init(&p, rate, 10000, 0);
    CHECK(pacer_offer(&p, 60000, 0) == 1);
    CHECK(p.tokens == -50000);
    CHECK(pacer_offer(&p, 1, 0) == 0);
    /* Until tokens reach 1 byte: 50 001 bytes = 500.01 us -> 5001 ticks. */
    CHECK(pacer_wait(&p, 0) == 5001);
    CHECK(pacer_due(&p, 5000) == 0);
    CHECK(pacer_take(&p, 1, 5000) == 0);
    CHECK(pacer_wait(&p, 5000) == 1);
    CHECK(pacer_due(&p, 5001) == 1);
    CHECK(pacer_take(&p, 1, 5001) == 1);
    CHECK(pacer_due(&p, 5001) == 0); /* nothing waits */
    CHECK(pacer_wait(&p, 5001) == 0); /* nothing waits */

    /* Waiting with tokens left: no wait. */
    pacer_init(&p, rate, 10000, 0);
    CHECK(pacer_offer(&p, 10000, 0) == 1);
    CHECK(pacer_offer(&p, 10, 0) == 0);
    CHECK(pacer_wait(&p, 0) == 1);
    CHECK(pacer_wait(&p, 1) == 0);

    /* A clock that goes back earns nothing and does not break. */
    pacer_init(&p, rate, 10000, 5000);
    CHECK(pacer_offer(&p, 10000, 5000) == 1);
    CHECK(pacer_offer(&p, 10, 4000) == 0);
    CHECK(p.tokens == 0 && p.last == 5000);

    /* Rate 0: no pacing, everything goes, tokens untouched. */
    pacer_init(&p, 0, 0, 0);
    CHECK(pacer_offer(&p, 1000000, 0) == 1);
    CHECK(pacer_offer(&p, 1000000, 0) == 1);
    CHECK(p.tokens == 0 && p.admitted == 2);
    CHECK(pacer_wait(&p, 0) == 0);

    /* Earning is proportional: 25 us at 100 B/us = 2500 bytes. */
    pacer_init(&p, rate, 10000, 0);
    CHECK(pacer_offer(&p, 10000, 0) == 1);
    CHECK(pacer_offer(&p, 2400, 25 * US) == 1);
    CHECK(p.tokens == 100);

    /* A realistic link: 2.5 Gbit/s at 85 % (265 625 000 B/s), drained by a
     * 0.5 ms timer (Windows' timer granularity). The burst must cover one
     * tick (rate x 0.5 ms = 132 812 bytes) or the rate falls with the
     * timer: a 1.5 MB answer then leaves in ~5.6 ms, and at most one tick
     * of it sits ahead of a priority frame. */
    {
        const uint64_t r = 265625000u;
        const uint32_t tick = 5000; /* 0.5 ms */
        uint64_t t = 0;
        uint32_t sent = 0;
        int i;
        pacer_init(&p, r, 132812, 0);
        for (i = 0; i < 1000; i++) {
            if (pacer_offer(&p, 1514, 0)) {
                sent++;
            }
        }
        CHECK(sent == 88); /* 132 812 / 1514 rounded up */
        while (p.queued > 0 && t < 100u * MS) {
            t += tick;
            while (pacer_take(&p, 1514, t)) {
            }
        }
        CHECK(p.queued == 0);
        CHECK(t >= 5u * MS && t <= 6u * MS);

        /* A burst below one tick throttles the rate to burst per tick:
         * 32 KiB per 0.5 ms, so the same answer takes ~23 ms. */
        pacer_init(&p, r, 32768, 0);
        for (i = 0; i < 1000; i++) {
            (void)pacer_offer(&p, 1514, 0);
        }
        t = 0;
        while (p.queued > 0 && t < 100u * MS) {
            t += tick;
            while (pacer_take(&p, 1514, t)) {
            }
        }
        CHECK(p.queued == 0);
        CHECK(t >= 20u * MS);
    }

    /* Dropping queued sends (pause, cancel). */
    pacer_init(&p, rate, 100, 0);
    CHECK(pacer_offer(&p, 100, 0) == 1);
    CHECK(pacer_offer(&p, 50, 0) == 0);
    CHECK(pacer_offer(&p, 60, 0) == 0);
    pacer_drop_queued(&p, 2, 110);
    CHECK(p.queued == 0 && p.queued_bytes == 0);
    pacer_drop_queued(&p, 3, 10);
    CHECK(p.queued == 0 && p.queued_bytes == 0);
    CHECK(pacer_offer(&p, 50, 0) == 0);
    pacer_drop_queued(&p, 1, 20);
    CHECK(p.queued == 0 && p.queued_bytes == 30);

    /* Priority sends are counted apart and use no tokens. */
    pacer_init(&p, rate, 100, 0);
    pacer_note_priority(&p);
    pacer_note_priority(&p);
    CHECK(p.priority_sent == 2 && p.tokens == 100 && p.admitted == 0);
}

/* A model of the driver around a miniport that finishes every send inside
 * the send call (rt640x64), dasio's audio frames too: the completion then
 * comes in the audio TX thread (dasio#333). */
#define TX_ITEMS 200
struct tx_item {
    struct tx_item *next;
    uint32_t id;
};

struct tx_model {
    struct tx_item items[TX_ITEMS];
    struct pacer p;
    uint32_t locked, lock_errors;
    uint32_t running;
    uint32_t audio;    /* the audio thread is inside its send call */
    uint32_t in_audio; /* sends and completions of other traffic there */
    uint32_t taken, count, due, refill;
    uint32_t sent, in_order, idles, depth, max_depth;
    struct tx_item *kept, *kept_last;
    uint32_t upped, up_in_order;
    uint32_t queued, wakes, armed;
    uint32_t second_at; /* a DPC run on another CPU inside this send */
    uint32_t stop_at;   /* the filter pauses inside this send */
};

static void t_check(struct tx_model *m, uint32_t locked)
{
    if (m->locked != locked) {
        m->lock_errors++;
    }
}

static void t_lock(void *ctx)
{
    struct tx_model *m = ctx;
    t_check(m, 0);
    m->locked = 1;
}

static void t_unlock(void *ctx)
{
    struct tx_model *m = ctx;
    t_check(m, 1);
    m->locked = 0;
}

static uint32_t t_take(void *ctx, struct pacer_taken *out, uint32_t max)
{
    struct tx_model *m = ctx;
    uint32_t n = 0;
    t_check(m, 1);
    while (m->running && n < max && m->due > 0 && m->taken < m->count) {
        out[n].flags = m->taken;
        out[n].item = &m->items[m->taken++];
        m->due--;
        n++;
    }
    m->p.queued -= n;
    return n;
}

static void t_idle(void *ctx)
{
    struct tx_model *m = ctx;
    t_check(m, 1);
    m->idles++;
    m->armed = 1;
}

static int t_running(void *ctx)
{
    struct tx_model *m = ctx;
    t_check(m, 1);
    return m->running != 0;
}

static int t_work(void *ctx)
{
    struct tx_model *m = ctx;
    t_check(m, 1);
    return m->kept != NULL || (m->due > 0 && m->taken < m->count);
}

static void t_keep(void *ctx, void *chain)
{
    struct tx_model *m = ctx;
    struct tx_item *i = chain;
    t_check(m, 1);
    if (m->kept != NULL) {
        m->kept_last->next = i;
    } else {
        m->kept = i;
    }
    while (i->next != NULL) {
        i = i->next;
    }
    m->kept_last = i;
}

static void *t_next(void *ctx, uint32_t max)
{
    struct tx_model *m = ctx;
    struct tx_item *head = m->kept;
    struct tx_item *i = head;
    t_check(m, 1);
    if (head == NULL) {
        return NULL;
    }
    while (--max > 0 && i->next != NULL) {
        i = i->next;
    }
    m->kept = i->next;
    i->next = NULL;
    return head;
}

/* Only while the filter runs: a DPC queued in a pause would outlive it. */
static void t_wake(void *ctx)
{
    struct tx_model *m = ctx;
    t_check(m, 1);
    if (!m->running) {
        m->lock_errors++;
    }
    m->queued = 1;
    m->wakes++;
}

static void t_up(void *ctx, void *chain)
{
    struct tx_model *m = ctx;
    struct tx_item *i;
    t_check(m, 0);
    for (i = chain; i != NULL; i = i->next) {
        m->up_in_order += i->id == m->upped;
        m->upped++;
        m->in_audio += m->audio;
    }
}

static void t_send(void *ctx, const struct pacer_taken *t);

static const struct pacer_tx_ops tx_ops = {t_lock, t_unlock, t_take, t_idle, t_send, t_running,
                                             t_work, t_keep,   t_next, t_wake, t_up};

static void t_send(void *ctx, const struct pacer_taken *t)
{
    struct tx_model *m = ctx;
    struct tx_item *i = t->item;
    t_check(m, 0);
    m->in_audio += m->audio;
    m->in_order += i->id == m->sent && t->flags == m->sent;
    m->sent++;
    m->due += m->refill;
    m->depth++;
    if (m->depth > m->max_depth) {
        m->max_depth = m->depth;
    }
    i->next = NULL;
    pacer_tx_done(&m->p, &tx_ops, m, i);
    if (m->sent == m->second_at) {
        /* The DPC's target changed: a second run starts on another CPU
         * while this one sends. It may complete, it sends nothing. */
        uint32_t sent = m->sent;
        pacer_tx_dpc(&m->p, &tx_ops, m);
        CHECK(m->sent == sent && m->p.sending == 1);
    }
    if (m->sent == m->stop_at) {
        m->running = 0;
    }
    m->depth--;
}

static void tx_model_init(struct tx_model *m, uint32_t count, uint32_t due, uint32_t refill)
{
    uint32_t i;
    memset(m, 0, sizeof *m);
    for (i = 0; i < TX_ITEMS; i++) {
        m->items[i].id = i;
        m->items[i].next = i + 1 < TX_ITEMS ? &m->items[i + 1] : NULL;
    }
    m->running = 1;
    m->count = count;
    m->due = due;
    m->refill = refill;
    m->p.queued = count;
}

/* The audio TX thread sends `frames` frames; the miniport finishes each
 * inside the call and hands back `chain` with the first one: packets of
 * other traffic it had finished meanwhile. */
static void t_audio(struct tx_model *m, uint32_t frames, struct tx_item *chain)
{
    m->audio = 1;
    while (frames-- > 0) {
        pacer_tx_done(&m->p, &tx_ops, m, chain);
        chain = NULL;
    }
    m->audio = 0;
}

/* Runs the queued DPC until it is not queued again; each run is bounded. */
static uint32_t t_dpcs(struct tx_model *m)
{
    uint32_t runs = 0;
    while (m->queued && runs < 1000) {
        uint32_t sent = m->sent;
        uint32_t upped = m->upped;
        m->queued = 0;
        pacer_tx_dpc(&m->p, &tx_ops, m);
        CHECK(m->sent - sent <= PACER_PUMP_BATCH);
        CHECK(m->upped - upped <= PACER_DONE_SLICE);
        runs++;
    }
    return runs;
}

static void tx_done(void)
{
    static struct tx_model m;
    uint32_t runs;
    uint32_t rests;

    /* A TCP burst waits and each send brings the tokens of the next one:
     * the audio thread sends its frames and nothing else, however long the
     * burst is; the DPC sends all of it, in order, in bounded runs. 13 runs
     * send, the 14th completes the last ones. */
    tx_model_init(&m, TX_ITEMS, PACER_PUMP_BATCH, 1);
    t_audio(&m, 8, NULL);
    CHECK(m.in_audio == 0);
    CHECK(m.sent == 0 && m.queued == 1);
    runs = t_dpcs(&m);
    CHECK(runs == 14);
    CHECK(m.sent == TX_ITEMS && m.in_order == TX_ITEMS);
    CHECK(m.upped == TX_ITEMS && m.up_in_order == TX_ITEMS);
    CHECK(m.max_depth == 1 && m.in_audio == 0);
    CHECK(m.p.sending == 0 && m.lock_errors == 0 && m.locked == 0);

    /* The queue never runs dry: after PACER_CHAIN_RUNS runs in a row the
     * CPU gets a rest and the timer starts the next ones. */
    tx_model_init(&m, TX_ITEMS, 1, 1);
    m.queued = 1;
    rests = 0;
    for (;;) {
        m.armed = 0;
        runs = t_dpcs(&m);
        if (m.sent == TX_ITEMS) {
            break;
        }
        CHECK(runs == PACER_CHAIN_RUNS && m.queued == 0 && m.armed == 1);
        CHECK(m.p.chained == 0);
        rests++;
        m.queued = m.armed;
    }
    CHECK(rests == TX_ITEMS / PACER_CHAIN_RUNS);
    CHECK(m.in_order == TX_ITEMS && m.upped == TX_ITEMS && m.up_in_order == TX_ITEMS);

    /* Finished packets of other traffic that come back in the audio
     * thread's call go up in the DPC, in slices, not there. */
    tx_model_init(&m, 0, 0, 0);
    t_audio(&m, 2, &m.items[0]);
    CHECK(m.in_audio == 0 && m.upped == 0 && m.queued == 1);
    runs = t_dpcs(&m);
    CHECK(runs == (TX_ITEMS + PACER_DONE_SLICE - 1) / PACER_DONE_SLICE);
    CHECK(m.upped == TX_ITEMS && m.up_in_order == TX_ITEMS && m.lock_errors == 0);

    /* Tokens for a part only: the DPC leaves the rest to the timer, and a
     * completion before the tokens are back queues and arms nothing. */
    tx_model_init(&m, 10, 3, 0);
    t_audio(&m, 1, NULL);
    (void)t_dpcs(&m);
    CHECK(m.sent == 3 && m.armed == 1 && m.lock_errors == 0);
    m.wakes = 0;
    m.idles = 0;
    t_audio(&m, 1, NULL);
    CHECK(m.wakes == 0 && m.idles == 0);

    /* All tokens there: whole batches, in order. Nothing waits: no send. */
    tx_model_init(&m, 3 * PACER_PUMP_BATCH + 5, 3 * PACER_PUMP_BATCH + 5, 0);
    pacer_tx_done(&m.p, &tx_ops, &m, NULL);
    runs = t_dpcs(&m);
    CHECK(runs == 5);
    CHECK(m.sent == m.count && m.in_order == m.count && m.max_depth == 1);
    tx_model_init(&m, 0, 5, 0);
    pacer_tx_dpc(&m.p, &tx_ops, &m);
    CHECK(m.sent == 0 && m.idles == 1 && m.p.sending == 0 && m.wakes == 0);

    /* While the filter does not run nothing goes down and no DPC is queued:
     * a finished send goes up at once, in its own thread. */
    tx_model_init(&m, 10, 10, 0);
    m.running = 0;
    m.items[1].next = NULL;
    pacer_tx_done(&m.p, &tx_ops, &m, &m.items[0]);
    pacer_tx_done(&m.p, &tx_ops, &m, NULL);
    CHECK(m.upped == 2 && m.kept == NULL && m.wakes == 0 && m.sent == 0);
    pacer_tx_dpc(&m.p, &tx_ops, &m);
    CHECK(m.wakes == 0 && m.sent == 0 && m.idles == 0 && m.lock_errors == 0);

    /* The filter pauses inside a batch: the batch still goes down, nothing
     * is queued or armed after it, and each packet completes once (the
     * kept ones by the pause itself). */
    tx_model_init(&m, 40, 40, 0);
    m.stop_at = 5;
    pacer_tx_dpc(&m.p, &tx_ops, &m);
    CHECK(m.sent == PACER_PUMP_BATCH && m.in_order == m.sent && m.p.sending == 0);
    CHECK(m.wakes == 0 && m.armed == 0 && m.lock_errors == 0);
    t_lock(&m);
    CHECK(m.upped == PACER_PUMP_BATCH - 5 && m.kept == &m.items[0] && m.kept_last == &m.items[4]);
    t_unlock(&m);

    /* A second run on another CPU inside a send: only this one sends, so
     * the order holds, and nothing is lost. */
    tx_model_init(&m, 40, 40, 0);
    m.second_at = 3;
    m.queued = 1;
    (void)t_dpcs(&m);
    CHECK(m.sent == 40 && m.in_order == 40 && m.upped == 40 && m.lock_errors == 0);
}

/* A new send does not overtake entries the DPC took but has not sent. */
static void offer_behind_sending(void)
{
    struct pacer p;
    pacer_init(&p, 100000000u, 10000, 0);
    p.sending = 1;
    CHECK(pacer_offer(&p, 100, 0) == 0);
    CHECK(p.queued == 1 && p.tokens == 10000);
    p.sending = 0;
    CHECK(pacer_due(&p, 0) == 1 && pacer_take(&p, 100, 0) == 1);
    CHECK(pacer_offer(&p, 100, 0) == 1);
}

static void rates(void)
{
    uint64_t rate = 1;
    uint32_t burst = 1;

    /* 85 % of 2.5 Gbit/s, one 0.5 ms tick of it. */
    pacer_rate_for(2500000000u, 85, 0, 5000, 16384, &rate, &burst);
    CHECK(rate == 265625000u && burst == 132812u);
    /* A set burst wins over the tick; never below the minimum. */
    pacer_rate_for(2500000000u, 50, 32768, 5000, 16384, &rate, &burst);
    CHECK(rate == 156250000u && burst == 32768u);
    pacer_rate_for(2500000000u, 50, 1000, 5000, 16384, &rate, &burst);
    CHECK(burst == 16384u);
    pacer_rate_for(100000000u, 85, 0, 5000, 16384, &rate, &burst);
    CHECK(rate == 10625000u && burst == 16384u);
    /* Above 100 % is the link. */
    pacer_rate_for(1000000000u, 250, 0, 5000, 0, &rate, &burst);
    CHECK(rate == 125000000u && burst == 62500u);
    /* No pacing: 0 %, a zero or unknown link speed. */
    pacer_rate_for(2500000000u, 0, 32768, 5000, 16384, &rate, &burst);
    CHECK(rate == 0 && burst == 0);
    rate = burst = 1;
    pacer_rate_for(0, 85, 0, 5000, 16384, &rate, &burst);
    CHECK(rate == 0 && burst == 0);
    rate = burst = 1;
    pacer_rate_for(UINT64_MAX, 85, 0, 5000, 16384, &rate, &burst);
    CHECK(rate == 0 && burst == 0);
    /* A burst beyond 32 bits is capped. */
    pacer_rate_for(UINT64_MAX - 1, 100, 0, 10000000, 0, &rate, &burst);
    CHECK(burst == UINT32_MAX);
}

static void split(void)
{
    struct pacer_split s;

    /* All children succeed: the parent completes once, with success. */
    pacer_split_init(&s, 3);
    CHECK(pacer_split_done(&s, 0) == 0);
    CHECK(pacer_split_done(&s, 0) == 0);
    CHECK(pacer_split_done(&s, 0) == 1);
    CHECK(s.status == 0);

    /* The first failure is the parent's status; later ones do not replace it. */
    pacer_split_init(&s, 3);
    CHECK(pacer_split_done(&s, 0) == 0);
    CHECK(pacer_split_done(&s, -5) == 0);
    CHECK(pacer_split_done(&s, -7) == 1);
    CHECK(s.status == -5);

    /* One child. */
    pacer_split_init(&s, 1);
    CHECK(pacer_split_done(&s, -9) == 1 && s.status == -9);

    /* A completion past the last does not wrap the count. */
    CHECK(pacer_split_done(&s, 0) == 1 && s.pending == 0);
}

static uint64_t be64(const uint8_t *p)
{
    uint64_t v = 0;
    int i;
    for (i = 0; i < 8; i++) {
        v = (v << 8) | p[i];
    }
    return v;
}

static void ktx(void)
{
    uint8_t f[PACER_KTX_HEADER + PACER_KTX_MAX_PAYLOAD + 8];
    struct pacer_ktx_addr a = {
        {0x01, 0x02, 0x03, 0x04, 0x05, 0x06},
        {0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f},
        {192, 168, 0, 199},
        {192, 168, 0, 1},
        0x1234,
        0x5678,
        0,
    };
    uint32_t n, i, sum;
    /* RFC 1071's classic example header: checksum 0xb861. */
    static const uint8_t hdr[20] = {0x45, 0x00, 0x00, 0x73, 0x00, 0x00, 0x40, 0x00, 0x40, 0x11,
                                    0x00, 0x00, 0xc0, 0xa8, 0x00, 0x01, 0xc0, 0xa8, 0x00, 0xc7};

    CHECK(pacer_ipv4_checksum(hdr, 20) == 0xb861);

    /* A frame whose IPv4 header is that example (total length 0x73 = 115:
     * 20 + 8 + 87 payload, identification 0, DF, TTL 64, UDP). */
    memset(f, 0xEE, sizeof f);
    n = pacer_ktx_frame(f, &a, 87, 0, 0x0102030405060708ull, 0x1112131415161718ull);
    CHECK(n == PACER_KTX_HEADER + 87);
    CHECK(memcmp(f, a.dst_mac, 6) == 0 && memcmp(f + 6, a.src_mac, 6) == 0);
    CHECK(f[12] == 0x08 && f[13] == 0x00);
    CHECK(memcmp(f + 14, hdr, 10) == 0);
    CHECK(f[24] == 0xb8 && f[25] == 0x61);
    CHECK(memcmp(f + 26, hdr + 12, 8) == 0);
    /* UDP: ports, length 8 + 87, checksum 0. */
    CHECK(f[34] == 0x56 && f[35] == 0x78 && f[36] == 0x12 && f[37] == 0x34);
    CHECK(f[38] == 0 && f[39] == 95);
    CHECK(f[40] == 0 && f[41] == 0);
    /* Payload: sequence, time, then zeros; nothing written past the frame. */
    CHECK(be64(f + 42) == 0x0102030405060708ull);
    CHECK(be64(f + 50) == 0x1112131415161718ull);
    sum = 0;
    for (i = 58; i < n; i++) {
        sum += f[i];
    }
    CHECK(sum == 0);
    CHECK(f[n] == 0xEE);
    /* The whole header sums to 0xffff (its checksum checks). */
    CHECK(pacer_ipv4_checksum(f + 14, 20) == 0);

    /* DSCP and identification land in the header, and the frame is then
     * priority to the pacer. */
    a.dscp = PACER_DSCP_EF;
    n = pacer_ktx_frame(f, &a, 200, 0xBEEF, 7, 9);
    CHECK(n == PACER_KTX_HEADER + 200);
    CHECK(f[15] == (uint8_t)(PACER_DSCP_EF << 2));
    CHECK(f[18] == 0xBE && f[19] == 0xEF);
    CHECK(f[16] == 0 && f[17] == 228);
    CHECK(pacer_ipv4_checksum(f + 14, 20) == 0);
    CHECK(pacer_classify(f, n) == PACER_PRIORITY);

    /* Payload bounds. */
    memset(f, 0xEE, sizeof f);
    CHECK(pacer_ktx_frame(f, &a, PACER_KTX_MIN_PAYLOAD - 1, 0, 0, 0) == 0);
    CHECK(pacer_ktx_frame(f, &a, PACER_KTX_MAX_PAYLOAD + 1, 0, 0, 0) == 0);
    CHECK(f[0] == 0xEE);
    CHECK(pacer_ktx_frame(f, &a, PACER_KTX_MIN_PAYLOAD, 0, 0, 0) == PACER_KTX_HEADER + PACER_KTX_MIN_PAYLOAD);
    CHECK(pacer_ktx_frame(f, &a, PACER_KTX_MAX_PAYLOAD, 0, 0, 0) == 1514);

    /* An odd header length sums its last byte as the high half. */
    {
        static const uint8_t odd[3] = {0x01, 0x02, 0x03};
        CHECK(pacer_ipv4_checksum(odd, 3) == (uint16_t)~(0x0102 + 0x0300));
    }
    /* The carry folds back in. */
    {
        static const uint8_t ff[4] = {0xff, 0xff, 0x00, 0x02};
        CHECK(pacer_ipv4_checksum(ff, 4) == (uint16_t)~0x0002);
    }

    /* Due frames: 250 us apart from start 1000. */
    CHECK(pacer_ktx_due(1000, 999, 2500, 0, 100) == 0);
    CHECK(pacer_ktx_due(1000, 1000, 2500, 0, 100) == 1);
    CHECK(pacer_ktx_due(1000, 1000, 2500, 1, 100) == 0);
    CHECK(pacer_ktx_due(1000, 3499, 2500, 1, 100) == 0);
    CHECK(pacer_ktx_due(1000, 3500, 2500, 1, 100) == 1);
    CHECK(pacer_ktx_due(1000, 11000, 2500, 0, 100) == 5);
    CHECK(pacer_ktx_due(1000, 11000, 2500, 2, 100) == 3);
    /* A late fire (30 ms) catches up, capped. */
    CHECK(pacer_ktx_due(1000, 1000 + 300000, 2500, 1, 1000) == 120);
    CHECK(pacer_ktx_due(1000, 1000 + 300000, 2500, 1, 16) == 16);
    /* More sent than due, or no interval: nothing. */
    CHECK(pacer_ktx_due(1000, 11000, 2500, 9, 100) == 0);
    CHECK(pacer_ktx_due(1000, 11000, 0, 0, 100) == 0);
}

static void rx_defer(void)
{
    uint8_t f[128];
    uint32_t n;

    /* Dante audio without any DSCP (a sender without a QoS policy): at once. */
    n = ipv4(f, 0, 0, 17, 0, 14336);
    CHECK(pacer_rx_defer(f, n) == 0);
    /* With EF, and PTP, and a Dante control port: at once. */
    n = ipv4(f, 0, PACER_DSCP_EF, 17, 0, 14336);
    CHECK(pacer_rx_defer(f, n) == 0);
    n = ipv4(f, 0, 0, 17, 0, 319);
    CHECK(pacer_rx_defer(f, n) == 0);
    n = ipv4(f, 0, 0, 17, 0, 4440);
    CHECK(pacer_rx_defer(f, n) == 0);
    /* TCP: deferred, also tagged and over IPv6. */
    n = ipv4(f, 0, 0, 6, 0, 80);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_BULK);
    n = ipv4(f, 1, 0, 6, 0, 443);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_BULK);
    n = ipv4(f, 2, 0, 6, 0, 443);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_BULK);
    n = ipv6(f, 0, 6, 80);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_BULK);
    /* Discovery chatter: deferred. */
    n = ipv4(f, 0, 0, 17, 0, 5353);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_DISCOVERY);
    n = ipv4(f, 0, 0, 17, 0, 5355);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_DISCOVERY);
    n = ipv4(f, 0, 0, 17, 0, 137);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_DISCOVERY);
    n = ipv4(f, 0, 0, 17, 0, 138);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_DISCOVERY);
    n = ipv4(f, 0, 0, 17, 0, 1900);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_DISCOVERY);
    n = ipv6(f, 0, 17, 5353);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_DISCOVERY);
    n = ipv6(f, 0, 17, 14336);
    CHECK(pacer_rx_defer(f, n) == 0);
    /* Ethernet broadcast: deferred, whatever it carries. */
    n = ipv4(f, 0, 0, 17, 0, 14336);
    memset(f, 0xff, 6);
    CHECK(pacer_rx_defer(f, n) == PACER_RX_DISCOVERY);
    /* ARP, a later fragment, a short or empty frame: at once. */
    memset(f, 0, sizeof f);
    f[12] = 0x08;
    f[13] = 0x06;
    CHECK(pacer_rx_defer(f, 60) == 0);
    n = ipv4(f, 0, 0, 17, 0x0010, 5353);
    CHECK(pacer_rx_defer(f, n) == 0);
    n = ipv4(f, 0, 0, 6, 0, 80);
    CHECK(pacer_rx_defer(f, 20) == 0);
    CHECK(pacer_rx_defer(NULL, 0) == 0);
    /* TCP needs only the IPv4 header; a UDP port needs its 4 bytes. */
    CHECK(pacer_rx_defer(f, 34) == PACER_RX_BULK);
    n = ipv4(f, 0, 0, 17, 0, 5353);
    CHECK(pacer_rx_defer(f, 34 + 3) == 0);
    /* A broken IPv4 version or header length: at once. */
    n = ipv4(f, 0, 0, 6, 0, 80);
    f[14] = 0x65;
    CHECK(pacer_rx_defer(f, n) == 0);
    f[14] = 0x41;
    CHECK(pacer_rx_defer(f, n) == 0);
    /* A truncated VLAN tag or IPv6 header: at once. */
    n = ipv4(f, 1, 0, 6, 0, 80);
    CHECK(pacer_rx_defer(f, 15) == 0);
    n = ipv6(f, 0, 58, 0);
    CHECK(pacer_rx_defer(f, n) == 0);
    n = ipv6(f, 0, 6, 80);
    CHECK(pacer_rx_defer(f, 40) == 0);
    f[14] = 0x40;
    CHECK(pacer_rx_defer(f, n) == 0);
}

/* The deferred receive around the core: packets 0..n-1 in one queue, TCP
 * or, by `discovery`, every n-th one a discovery packet; a TCP one costs
 * `cost` clock units going up, a discovery one 2000. */
#define RXD_ITEMS 200u

struct rxd_model {
    struct pacer_rxd r;
    uint32_t ids[RXD_ITEMS];
    uint32_t waiting; /* the queue's end */
    uint32_t head;    /* the next packet of the queue */
    uint32_t up;      /* packets handed up */
    uint32_t in_order;
    uint32_t second_at; /* a run on another CPU inside this one's `up` */
    uint32_t stop_at;   /* the filter pauses: the queue is dropped */
    uint64_t clock;
    uint64_t cost;
    uint64_t started; /* the clock when this run began */
    uint64_t worst;   /* the longest run */
    uint32_t discovery; /* 0 = none, n = every n-th packet */
    uint32_t mixed;     /* pieces with a discovery packet beside another */
    uint32_t largest;   /* the largest piece */
    int armed;          /* the timer queues the DPC */
    int arrivals;       /* something arrives inside each `up` */
    uint32_t since;     /* packets handed up since the last rest */
    uint32_t stretch;   /* the most of them */
    uint32_t rests;     /* the timer's turns */
    int running;
    int locked;
    int lock_errors;
    int queued;
};

static void r_lock(void *ctx)
{
    struct rxd_model *m = ctx;
    m->lock_errors += m->locked != 0;
    m->locked = 1;
}

static void r_unlock(void *ctx)
{
    struct rxd_model *m = ctx;
    m->lock_errors += m->locked != 1;
    m->locked = 0;
}

static int r_kind(void *ctx, uint32_t at)
{
    struct rxd_model *m = ctx;
    uint32_t id = m->head + at;
    m->lock_errors += m->locked != 1;
    if (id >= m->waiting) {
        return PACER_RX_NOW;
    }
    return m->discovery != 0 && id % m->discovery == 0 ? PACER_RX_DISCOVERY : PACER_RX_BULK;
}

static void *r_take(void *ctx, uint32_t count)
{
    struct rxd_model *m = ctx;
    void *chain = &m->ids[m->head];
    m->lock_errors += m->locked != 1;
    if (m->head == m->waiting) {
        return NULL;
    }
    CHECK(count != 0 && count <= m->waiting - m->head);
    m->head += count;
    return chain;
}

static int r_more(void *ctx)
{
    struct rxd_model *m = ctx;
    m->lock_errors += m->locked != 1;
    return m->running && m->head < m->waiting;
}

static void r_wake(void *ctx)
{
    struct rxd_model *m = ctx;
    m->lock_errors += m->locked != 1;
    m->queued = 1;
}

static void r_rest(void *ctx)
{
    struct rxd_model *m = ctx;
    m->lock_errors += m->locked != 1;
    m->armed = 1;
}

static uint64_t r_now(void *ctx)
{
    return ((struct rxd_model *)ctx)->clock;
}

static void r_up(void *ctx, void *chain, uint32_t count);

static const struct pacer_rxd_ops rxd_ops = {r_lock, r_unlock, r_kind, r_take, r_up,
                                              r_now,  r_more,   r_wake, r_rest};

static void r_arrive(struct rxd_model *m);

static void r_up(void *ctx, void *chain, uint32_t count)
{
    struct rxd_model *m = ctx;
    const uint32_t *id = chain;
    uint32_t i;
    m->lock_errors += m->locked != 0;
    m->largest = count > m->largest ? count : m->largest;
    for (i = 0; i < count; i++) {
        int dear = m->discovery != 0 && id[i] % m->discovery == 0;
        m->mixed += dear && count != 1;
        m->in_order += id[i] == m->up;
        m->up++;
        m->clock += dear ? 2000 : m->cost;
    }
    m->since += count;
    m->stretch = m->since > m->stretch ? m->since : m->stretch;
    if (m->arrivals) {
        r_arrive(m);
    }
    if (m->second_at != 0 && m->up >= m->second_at) {
        /* Another CPU runs the DPC too: it hands nothing up. */
        uint32_t up = m->up;
        m->second_at = 0;
        pacer_rxd_dpc(&m->r, &rxd_ops, m);
        CHECK(m->up == up && m->r.running == 1);
    }
    if (m->stop_at != 0 && m->up >= m->stop_at) {
        m->running = 0;
    }
}

static void rxd_model_init(struct rxd_model *m, uint32_t count, uint64_t cost)
{
    uint32_t i;
    memset(m, 0, sizeof *m);
    for (i = 0; i < RXD_ITEMS; i++) {
        m->ids[i] = i;
    }
    m->waiting = count;
    m->running = 1;
    m->cost = cost;
}

static void r_arrive(struct rxd_model *m)
{
    r_lock(m);
    pacer_rxd_arrived(&m->r, &rxd_ops, m);
    r_unlock(m);
}

static void r_timer(struct rxd_model *m)
{
    m->armed = 0;
    m->rests++;
    m->since = 0;
    pacer_rxd_rested(&m->r, &rxd_ops, m);
}

/* Runs the queued DPC, and the timer when only it waits, until neither
 * does. */
static uint32_t r_dpcs(struct rxd_model *m)
{
    uint32_t runs = 0;
    m->queued = 1;
    while ((m->queued || m->armed) && runs < 1000) {
        uint32_t up = m->up;
        int resting = m->armed;
        if (!m->queued) {
            r_timer(m);
            continue;
        }
        m->queued = 0;
        m->started = m->clock;
        pacer_rxd_dpc(&m->r, &rxd_ops, m);
        CHECK(!resting || m->up == up);
        if (m->clock - m->started > m->worst) {
            m->worst = m->clock - m->started;
        }
        runs++;
    }
    return runs;
}

static void rxd_dpc(void)
{
    static struct rxd_model m;
    uint32_t runs;

    /* A burst that costs little goes up whole and in order, in one run. */
    rxd_model_init(&m, RXD_ITEMS, 1);
    runs = r_dpcs(&m);
    CHECK(m.up == RXD_ITEMS && m.in_order == RXD_ITEMS);
    CHECK(m.r.runs == runs && m.r.most == RXD_ITEMS);
    CHECK(m.r.running == 0 && m.locked == 0 && m.lock_errors == 0);

    /* Discovery packets of 0.2 ms each: a run ends by time, with the packet
     * it is at, so the CPU's other DPCs wait no longer than that. */
    rxd_model_init(&m, 64, 0);
    m.discovery = 1;
    runs = r_dpcs(&m);
    CHECK(m.up == 64 && m.in_order == 64 && runs == 64);
    CHECK(m.worst <= PACER_RXD_LIMIT + 2000);
    CHECK(m.r.longest == m.worst);

    /* Among TCP too: never in one piece with another packet. */
    rxd_model_init(&m, RXD_ITEMS, 30);
    m.discovery = 20;
    (void)r_dpcs(&m);
    CHECK(m.up == RXD_ITEMS && m.in_order == RXD_ITEMS && m.mixed == 0);
    CHECK(m.largest == PACER_RXD_BULK && m.worst <= PACER_RXD_LIMIT + 2000);

    /* Cheap ones: as many as the time allows, not one a run. */
    rxd_model_init(&m, RXD_ITEMS, 30);
    runs = r_dpcs(&m);
    CHECK(m.up == RXD_ITEMS && m.in_order == RXD_ITEMS);
    CHECK(m.worst <= PACER_RXD_LIMIT + PACER_RXD_BULK * 30 && m.r.longest == m.worst);
    CHECK(runs <= 7 && m.r.most >= PACER_RXD_LIMIT / 30);

    /* Nothing waits: no run is counted, nothing is queued. */
    rxd_model_init(&m, 0, 1);
    CHECK(r_dpcs(&m) == 1 && m.up == 0 && m.r.runs == 0 && m.r.most == 0 && m.lock_errors == 0);

    /* A second run on another CPU inside this one: the order holds. */
    rxd_model_init(&m, 100, 1);
    m.second_at = 3;
    (void)r_dpcs(&m);
    CHECK(m.up == 100 && m.in_order == 100 && m.second_at == 0 && m.lock_errors == 0);

    /* A queue that never runs dry: after PACER_CHAIN_RUNS runs in a row the
     * timer starts the next one, so the CPU leaves DISPATCH_LEVEL (bugcheck
     * 0x133 after 120 s without). */
    rxd_model_init(&m, RXD_ITEMS, 0);
    m.discovery = 1;
    CHECK(r_dpcs(&m) == RXD_ITEMS);
    CHECK(m.rests == (RXD_ITEMS - 1) / PACER_CHAIN_RUNS && m.up == RXD_ITEMS);
    CHECK(m.stretch == PACER_CHAIN_RUNS);
    /* Also when packets arrive all the time: the DPC that one of them queued
     * inside the last run finds the rest and does nothing. */
    rxd_model_init(&m, RXD_ITEMS, 0);
    m.discovery = 1;
    m.arrivals = 1;
    (void)r_dpcs(&m);
    CHECK(m.stretch == PACER_CHAIN_RUNS && m.up == RXD_ITEMS && m.in_order == RXD_ITEMS);
    CHECK(m.rests == (RXD_ITEMS - 1) / PACER_CHAIN_RUNS);
    /* What arrives meanwhile does not end the rest, and after it does wake
     * the DPC again. */
    rxd_model_init(&m, RXD_ITEMS, 0);
    m.discovery = 1;
    m.queued = 1;
    while (m.queued) {
        m.queued = 0;
        pacer_rxd_dpc(&m.r, &rxd_ops, &m);
    }
    CHECK(m.armed && m.up == PACER_CHAIN_RUNS);
    r_arrive(&m);
    CHECK(m.queued == 0);
    r_timer(&m);
    CHECK(m.queued == 1 && m.r.resting == 0);
    (void)r_dpcs(&m);
    CHECK(m.up == RXD_ITEMS && m.queued == 0);
    r_arrive(&m);
    CHECK(m.queued == 1);
    /* Only runs in a row count: a queue that ran dry starts anew. */
    rxd_model_init(&m, PACER_CHAIN_RUNS - 1, 0);
    m.discovery = 1;
    (void)r_dpcs(&m);
    m.waiting += PACER_CHAIN_RUNS - 1;
    (void)r_dpcs(&m);
    CHECK(m.rests == 0 && m.up == 2 * (PACER_CHAIN_RUNS - 1) && m.r.chained == 0);

    /* The filter pauses inside a run: no DPC is queued and no timer armed
     * behind the pause's flush, although packets wait. */
    rxd_model_init(&m, RXD_ITEMS, 0);
    m.discovery = 1;
    m.stop_at = 5;
    (void)r_dpcs(&m);
    CHECK(m.up == 5 && m.queued == 0 && m.armed == 0 && m.r.running == 0);
    /* Nor by a timer that comes late. */
    r_timer(&m);
    CHECK(m.queued == 0);
    CHECK(m.lock_errors == 0 && m.locked == 0);
}

/* Appends one packed frame of `n` bytes (IPv4 over Ethernet II, the
 * first payload byte `tag`) at `at`; returns the new end. */
static uint32_t tx_put(uint8_t *buf, uint32_t at, uint32_t n, uint8_t tag)
{
    buf[at] = (uint8_t)n;
    buf[at + 1] = (uint8_t)(n >> 8);
    memset(buf + at + 2, 0, n);
    buf[at + 2 + 12] = 0x08;
    buf[at + 2 + 13] = 0x00;
    buf[at + 2 + 14] = 0x45;
    buf[at + 2 + 41] = tag;
    return at + 2 + n;
}

static void tx_next(void)
{
    static uint8_t buf[4096];
    uint32_t len, at, off, n;
    /* Two frames, the smallest and the largest, then the end. */
    len = tx_put(buf, 0, PACER_TX_MIN_FRAME, 1);
    len = tx_put(buf, len, PACER_TX_MAX_FRAME, 2);
    at = 0;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == 1);
    CHECK(off == 2 && n == PACER_TX_MIN_FRAME && buf[off + 41] == 1);
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == 1);
    CHECK(off == 2 + PACER_TX_MIN_FRAME + 2 && n == PACER_TX_MAX_FRAME && buf[off + 41] == 2);
    CHECK(at == len);
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == 0);
    /* An empty input: the end at once. */
    at = 0;
    CHECK(pacer_tx_next(buf, 0, &at, &off, &n) == 0);
    /* Half a length, a frame cut short: malformed, `at` stays. */
    at = 0;
    CHECK(pacer_tx_next(buf, 1, &at, &off, &n) == -1 && at == 0);
    CHECK(pacer_tx_next(buf, 2 + PACER_TX_MIN_FRAME - 1, &at, &off, &n) == -1 && at == 0);
    /* Lengths just outside the range. */
    len = tx_put(buf, 0, PACER_TX_MIN_FRAME, 0);
    buf[0] = PACER_TX_MIN_FRAME - 1;
    at = 0;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == -1);
    len = tx_put(buf, 0, PACER_TX_MAX_FRAME + 1, 0);
    at = 0;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == -1);
    /* Not IPv4 over Ethernet II: ARP, a VLAN tag, IPv6, a short header. */
    len = tx_put(buf, 0, 60, 0);
    buf[2 + 13] = 0x06;
    at = 0;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == -1);
    buf[2 + 12] = 0x81;
    buf[2 + 13] = 0x00;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == -1);
    buf[2 + 12] = 0x08;
    buf[2 + 13] = 0x00;
    buf[2 + 14] = 0x65;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == -1);
    buf[2 + 14] = 0x44;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == -1);
    buf[2 + 14] = 0x45;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == 1);
    /* A good frame, then a broken one: the first is read, then -1. */
    len = tx_put(buf, 0, 60, 7);
    len = tx_put(buf, len, 60, 8);
    buf[len - 60 + 12] = 0x86;
    at = 0;
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == 1 && buf[off + 41] == 7);
    CHECK(pacer_tx_next(buf, len, &at, &off, &n) == -1 && at == 62);
}

/* A fake registry: per value, what a read gives and the value. */
struct fake_params {
    int result[PACER_PARAM_COUNT];
    uint32_t value[PACER_PARAM_COUNT];
    int calls[PACER_PARAM_COUNT];
};

static int fake_read(void *ctx, enum pacer_param which, uint32_t *value)
{
    struct fake_params *f = ctx;
    f->calls[which]++;
    if (f->result[which] == PACER_PARAM_READ) {
        *value = f->value[which];
    }
    return f->result[which];
}

static void params(void)
{
    struct fake_params f;
    struct pacer_params p;
    int i;

    /* Nothing there: every default, nothing bad, each value read once;
     * media TX bounded all the same. */
    memset(&f, 0, sizeof f);
    memset(&p, 0x5A, sizeof p);
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.rxd_enable == 0 && p.rxd_cpu == -1 && p.tx_max_out == 200 && p.rx_ring_enable == 0 && p.bad == 0);
    CHECK(p.nic_thread_priority == 0);
    for (i = 0; i < PACER_PARAM_COUNT; i++) {
        CHECK(f.calls[i] == 1);
    }

    /* Everything there. */
    for (i = 0; i < PACER_PARAM_COUNT; i++) {
        f.result[i] = PACER_PARAM_READ;
    }
    f.value[PACER_PARAM_RXD_ENABLE] = 7;
    f.value[PACER_PARAM_RXD_CPU] = 3;
    f.value[PACER_PARAM_TX_MAX_OUT] = 200;
    f.value[PACER_PARAM_RX_RING_ENABLE] = 1;
    f.value[PACER_PARAM_NIC_THREAD_PRIORITY] = 16;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.rxd_enable == 1 && p.rxd_cpu == 3 && p.tx_max_out == 200 && p.rx_ring_enable == 1 && p.bad == 0);
    CHECK(p.nic_thread_priority == 16);

    /* A REG_SZ RxRingEnable: only kernel RX stays off; rxd, its CPU and
     * the TX bound are read as ever (dasio#27). */
    f.result[PACER_PARAM_RX_RING_ENABLE] = PACER_PARAM_BAD;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.rxd_enable == 1 && p.rxd_cpu == 3 && p.tx_max_out == 200 && p.rx_ring_enable == 0);
    CHECK(p.bad == 1u << PACER_PARAM_RX_RING_ENABLE);
    /* Each bad value has its own bit and keeps its own default. */
    f.result[PACER_PARAM_RX_RING_ENABLE] = PACER_PARAM_READ;
    f.result[PACER_PARAM_RXD_ENABLE] = PACER_PARAM_BAD;
    f.result[PACER_PARAM_TX_MAX_OUT] = PACER_PARAM_BAD;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.rxd_enable == 0 && p.rxd_cpu == 3 && p.rx_ring_enable == 1);
    CHECK(p.bad == ((1u << PACER_PARAM_RXD_ENABLE) | (1u << PACER_PARAM_TX_MAX_OUT)));
    /* An unreadable TxMaxOut is the measured bound, never every slot of
     * the driver's 4096 (unbounded media TX); a ring of 200 slots or fewer
     * caps it at its slots. */
    CHECK(p.tx_max_out == PACER_TX_MAX_OUT_FALLBACK && PACER_TX_MAX_OUT_FALLBACK == 200u);
    pacer_params_read(fake_read, &f, 150, &p);
    CHECK(p.tx_max_out == 150);
    pacer_params_read(fake_read, &f, 200, &p);
    CHECK(p.tx_max_out == 200);
    f.result[PACER_PARAM_RXD_ENABLE] = PACER_PARAM_READ;
    f.result[PACER_PARAM_TX_MAX_OUT] = PACER_PARAM_READ;
    f.result[PACER_PARAM_RXD_CPU] = PACER_PARAM_BAD;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.rxd_enable == 1 && p.rxd_cpu == -1 && p.tx_max_out == 200 && p.bad == 1u << PACER_PARAM_RXD_CPU);
    f.result[PACER_PARAM_RXD_CPU] = PACER_PARAM_READ;

    /* RxdCpu 0xFFFFFFFF is -1; TxMaxOut 1 and one below the slot count are
     * kept; 0 (once "every slot"), the slot count itself (every slot) and
     * above are the bound 200, flagged; a zero switch is off. */
    f.value[PACER_PARAM_RXD_CPU] = 0xFFFFFFFFu;
    f.value[PACER_PARAM_TX_MAX_OUT] = 4095;
    f.value[PACER_PARAM_RXD_ENABLE] = 0;
    f.value[PACER_PARAM_RX_RING_ENABLE] = 0;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.rxd_cpu == -1 && p.tx_max_out == 4095 && p.rxd_enable == 0 && p.rx_ring_enable == 0 && p.bad == 0);
    f.value[PACER_PARAM_TX_MAX_OUT] = 4096;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.tx_max_out == 200 && p.bad == 1u << PACER_PARAM_TX_MAX_OUT);
    f.value[PACER_PARAM_TX_MAX_OUT] = 1;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.tx_max_out == 1 && p.bad == 0);
    f.value[PACER_PARAM_TX_MAX_OUT] = 4097;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.tx_max_out == 200 && p.bad == 1u << PACER_PARAM_TX_MAX_OUT);
    f.value[PACER_PARAM_TX_MAX_OUT] = 0;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.tx_max_out == 200 && p.bad == 1u << PACER_PARAM_TX_MAX_OUT);
    /* Missing: the bound, not flagged; fewer slots than 200: all of them. */
    f.result[PACER_PARAM_TX_MAX_OUT] = PACER_PARAM_MISSING;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.tx_max_out == 200 && p.bad == 0);
    pacer_params_read(fake_read, &f, 64, &p);
    CHECK(p.tx_max_out == 64 && p.bad == 0);
    f.result[PACER_PARAM_TX_MAX_OUT] = PACER_PARAM_READ;
    /* A value missing among read ones: its default only. */
    f.value[PACER_PARAM_TX_MAX_OUT] = 200;
    f.result[PACER_PARAM_RXD_ENABLE] = PACER_PARAM_MISSING;
    f.value[PACER_PARAM_RXD_ENABLE] = 1;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.rxd_enable == 0 && p.tx_max_out == 200 && p.bad == 0);
}

/* NicThreadPriority (dasio#24): 0 and 16..23 as they are, anything else is
 * 0 and flagged; an unreadable one keeps 0 and touches no other value. */
static void param_nic_thread(void)
{
    static const struct {
        uint32_t value;
        uint32_t want;
        int bad;
    } t[] = {
        { 0, 0, 0 },   { 1, 0, 1 },   { 8, 0, 1 },   { 15, 0, 1 }, { 16, 16, 0 },
        { 23, 23, 0 }, { 24, 0, 1 },  { 31, 0, 1 },  { 0xFFFFFFFFu, 0, 1 },
    };
    struct fake_params f;
    struct pacer_params p;
    size_t i;

    memset(&f, 0, sizeof f);
    f.result[PACER_PARAM_NIC_THREAD_PRIORITY] = PACER_PARAM_READ;
    for (i = 0; i < sizeof t / sizeof t[0]; i++) {
        f.value[PACER_PARAM_NIC_THREAD_PRIORITY] = t[i].value;
        memset(&p, 0x5A, sizeof p);
        pacer_params_read(fake_read, &f, 4096, &p);
        CHECK(p.nic_thread_priority == t[i].want);
        CHECK(p.bad == (t[i].bad ? 1u << PACER_PARAM_NIC_THREAD_PRIORITY : 0u));
        CHECK(p.rx_ring_enable == 0 && p.tx_max_out == 200);
    }
    f.result[PACER_PARAM_NIC_THREAD_PRIORITY] = PACER_PARAM_BAD;
    f.result[PACER_PARAM_RX_RING_ENABLE] = PACER_PARAM_READ;
    f.value[PACER_PARAM_RX_RING_ENABLE] = 1;
    pacer_params_read(fake_read, &f, 4096, &p);
    CHECK(p.nic_thread_priority == 0 && p.rx_ring_enable == 1);
    CHECK(p.bad == 1u << PACER_PARAM_NIC_THREAD_PRIORITY);
}

/* Where a card's thread may run (dasio#24): on every active processor but
 * the one of the filter's own DPCs and the ones Windows reserves. */
static void nic_thread_cpus(void)
{
    /* mbc: 12 processors, the DPCs on 1, 2-3 reserved for dasio. An
     * affinity goes before the reservation, so it must not name them. */
    CHECK(pacer_nic_thread_cpus(0xFFF, 1, 0xC) == 0xFF1);
    /* Nothing reserved; without RxdCpu the DPCs are on 0. */
    CHECK(pacer_nic_thread_cpus(0xFFF, 1, 0) == 0xFFD);
    CHECK(pacer_nic_thread_cpus(0xFFF, 0, 0) == 0xFFE);
    CHECK(pacer_nic_thread_cpus(0xFFF, 11, 0) == 0x7FF);
    CHECK(pacer_nic_thread_cpus(~0ull, 63, 0) == ~0ull >> 1);
    /* The DPCs' processor is reserved too: the threads are off it already,
     * the mask says the same. */
    CHECK(pacer_nic_thread_cpus(0xFFF, 2, 0xC) == 0xFF3);
    /* The DPCs' processor is not among them: nothing to keep off. */
    CHECK(pacer_nic_thread_cpus(0xFFF, 12, 0) == 0);
    CHECK(pacer_nic_thread_cpus(0xFFF, 64, 0) == 0);
    CHECK(pacer_nic_thread_cpus(0xFFF, -1, 0) == 0);
    CHECK(pacer_nic_thread_cpus(0xFD, 1, 0) == 0);
    /* None left: the thread stays where it can run. */
    CHECK(pacer_nic_thread_cpus(0x1, 0, 0) == 0);
    CHECK(pacer_nic_thread_cpus(0xFFF, 1, 0xFFD) == 0);
    CHECK(pacer_nic_thread_cpus(0xFFF, 1, ~0ull) == 0);
    CHECK(pacer_nic_thread_cpus(0, 0, 0) == 0);
}

/* How many of `n` calls of `thread`, `step` apart from `*now` on, are due. */
static uint32_t nic_thread_run(struct pacer_nic_threads *s, uint64_t thread, uint64_t *now, uint64_t step, uint32_t n)
{
    uint32_t due = 0;
    while (n--) {
        due += (uint32_t)pacer_nic_thread_due(s, thread, *now);
        *now += step;
    }
    return due;
}

/* The threads that move a card's packets (dasio#24): each known by 1000
 * calls of its own within one second. */
static void nic_threads(void)
{
    const uint32_t n = PACER_NIC_THREAD_CALLS;
    const uint64_t second = PACER_NIC_THREAD_WINDOW_100NS;
    struct pacer_nic_threads s;
    uint64_t now = 5;
    uint32_t due[PACER_NIC_THREADS + 1];
    uint32_t i, k;

    CHECK(PACER_NIC_PRIORITY_MIN == 16u && PACER_NIC_PRIORITY_MAX == 23u);
    CHECK(n == 1000u && second == 10000000u && PACER_NIC_THREADS == 8u);

    /* The card's receive thread, every 53 us as measured: due at the
     * 1000th call, not before, and again after 1000 more. */
    memset(&s, 0, sizeof s);
    CHECK(nic_thread_run(&s, 0xA0, &now, 530, n - 1) == 0);
    CHECK(pacer_nic_thread_due(&s, 0xA0, now) == 1);
    now += 530;
    CHECK(nic_thread_run(&s, 0xA0, &now, 530, n - 1) == 0);
    CHECK(nic_thread_run(&s, 0xA0, &now, 530, 1) == 1);

    /* The 1000th exactly one window after the first counts, one unit
     * later it starts a new count. */
    memset(&s, 0, sizeof s);
    now = 77;
    CHECK(nic_thread_run(&s, 0xA0, &now, 0, n - 1) == 0);
    CHECK(pacer_nic_thread_due(&s, 0xA0, 77 + second) == 1);
    memset(&s, 0, sizeof s);
    now = 77;
    CHECK(nic_thread_run(&s, 0xA0, &now, 0, n - 1) == 0);
    CHECK(pacer_nic_thread_due(&s, 0xA0, 77 + second + 1) == 0);
    now = 77 + second + 1;
    CHECK(nic_thread_run(&s, 0xA0, &now, 0, n - 2) == 0);
    CHECK(pacer_nic_thread_due(&s, 0xA0, now) == 1);

    /* A slow one (999 a second, for a minute) never. */
    memset(&s, 0, sizeof s);
    now = 0;
    CHECK(nic_thread_run(&s, 0xB0, &now, second / 998, 60000) == 0);

    /* The receive and the send thread in turn, and a slow third one: each
     * busy one is due after 1000 calls of its own, the slow one never. */
    memset(&s, 0, sizeof s);
    memset(due, 0, sizeof due);
    for (i = 0; i < n; i++) {
        due[0] += (uint32_t)pacer_nic_thread_due(&s, 0xA0, 530u * i);
        due[1] += (uint32_t)pacer_nic_thread_due(&s, 0xB0, 530u * i + 1);
        CHECK(i == n - 1 ? due[0] == 1 && due[1] == 1 : due[0] == 0 && due[1] == 0);
        if (i % 20 == 0) {
            due[2] += (uint32_t)pacer_nic_thread_due(&s, 0xC0, 530u * i + 2);
        }
    }
    CHECK(due[2] == 0);

    /* Eight busy ones at once are all found; a ninth beside them is not
     * counted and disturbs none. */
    memset(&s, 0, sizeof s);
    memset(due, 0, sizeof due);
    for (i = 0; i < n; i++) {
        for (k = 0; k <= PACER_NIC_THREADS; k++) {
            due[k] += (uint32_t)pacer_nic_thread_due(&s, 0x100 + k, 100u * i + k);
        }
    }
    for (k = 0; k < PACER_NIC_THREADS; k++) {
        CHECK(due[k] == 1);
    }
    CHECK(due[PACER_NIC_THREADS] == 0);
    /* A due one leaves its slot at once: the ninth's last call above was
     * its first counted one, within the same window. */
    now = 100u * n;
    CHECK(nic_thread_run(&s, 0x100 + PACER_NIC_THREADS, &now, 0, n - 2) == 0);
    CHECK(pacer_nic_thread_due(&s, 0x100 + PACER_NIC_THREADS, now) == 1);

    /* All slots taken by threads that stopped: exactly one window after
     * their first call a new one still finds none, later it takes one. */
    memset(&s, 0, sizeof s);
    for (k = 0; k < PACER_NIC_THREADS; k++) {
        CHECK(pacer_nic_thread_due(&s, 0x100 + k, 1000) == 0);
    }
    CHECK(pacer_nic_thread_due(&s, 0xD0, 1000 + second) == 0);
    now = 1000 + second + 1;
    CHECK(nic_thread_run(&s, 0xD0, &now, 0, n - 1) == 0);
    CHECK(pacer_nic_thread_due(&s, 0xD0, now) == 1);

    /* A thread goes on in its own slot when an earlier one comes free: no
     * second count beside it. */
    memset(&s, 0, sizeof s);
    now = 10;
    CHECK(nic_thread_run(&s, 0xA0, &now, 0, n - 1) == 0);
    CHECK(nic_thread_run(&s, 0xB0, &now, 0, n - 1) == 0);
    CHECK(pacer_nic_thread_due(&s, 0xA0, now) == 1);
    CHECK(pacer_nic_thread_due(&s, 0xB0, now) == 1);
}

/* The 802.1Q tag word of a media send (dasio#151): VLAN 1..4094 tagged,
 * 0 untagged, anything else refused. */
static void tx_tag(void)
{
    CHECK(pacer_tx_tag(0) == 0);
    CHECK(pacer_tx_tag(1) == 1);
    CHECK(pacer_tx_tag(70) == 70);
    CHECK(pacer_tx_tag(PACER_TX_VLAN_MAX) == 4094);
    /* 4095 is reserved by 802.1Q. */
    CHECK(pacer_tx_tag(0x0FFFu) == -1);
    /* Priority bits (12-15) and anything above stay 0. */
    CHECK(pacer_tx_tag(0x1000u | 70u) == -1);
    CHECK(pacer_tx_tag(0x8000u) == -1);
    CHECK(pacer_tx_tag(0x10000u | 70u) == -1);
    CHECK(pacer_tx_tag(0x80000000u) == -1);
    CHECK(pacer_tx_tag(0xFFFFFFFFu) == -1);
}

int main(void)
{
    params();
    param_nic_thread();
    nic_thread_cpus();
    nic_threads();
    classify();
    pacing();
    rates();
    split();
    tx_done();
    offer_behind_sending();
    ktx();
    rx_defer();
    rxd_dpc();
    tx_next();
    tx_tag();
    printf("%d checks, %d failed\n", checks, failed);
    return failed == 0 ? 0 : 1;
}
