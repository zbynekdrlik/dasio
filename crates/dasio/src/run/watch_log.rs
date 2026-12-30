//! The device loop's log of the output watch (dasio#207): the Windows glue
//! over the portable `crate::miss_watch`. Its start line, each break (the
//! zero and repeat breaks grouped over channels, each tone break on its
//! own, the program splices and the program loops grouped over channels)
//! and every 10 s each tone and program channel's figures.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use dstack::media::rx::{MAX_FLOWS, RxShared};
use tracing::{info, warn};

use crate::miss_watch::judge::{Due, Judge, Label};
use crate::miss_watch::program::{self, Tracker};
use crate::miss_watch::silence::Silence;
use crate::miss_watch::{
    self, Break, Loop, ProgramJump, Setup, ToneBreak, clip, looped, stall, tone,
};

/// The watch of the instance folder `dir` (its watch.toml) against the
/// device's RX channel names, its start logged. A config that does not read
/// leaves the watch off and the device running.
pub(super) fn start(dir: &std::path::Path, device_rx: &[String]) -> Option<Setup> {
    match miss_watch::setup(dir, device_rx) {
        Ok(Some(c)) => {
            info!(
                watch = %c.name,
                block = c.block,
                rx = %names(&c.rx),
                tone = %names(&c.tone),
                program = %names(&c.program),
                "watching received outputs for an ASIO host's missed buffers (dasio#207)"
            );
            Some(Setup::new(c))
        }
        Ok(None) => None,
        Err(e) => {
            warn!(err = %e, "the output watch is off: its config does not read (dasio#207)");
            None
        }
    }
}

fn names(list: &[(usize, String)]) -> String {
    list.iter()
        .map(|(_, n)| n.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The loop's side of the watch's rings: where it read to, and its buffers.
#[derive(Default)]
pub(super) struct Reader {
    /// The instance folder, for the clips of a tone's splice.
    dir: PathBuf,
    tail: u64,
    breaks: Vec<Break>,
    tone_tail: u64,
    tone_breaks: Vec<ToneBreak>,
    program_tail: u64,
    program_jumps: Vec<ProgramJump>,
    program_lines: Tracker,
    loop_tail: u64,
    loops: Vec<Loop>,
    tone_silence: Silence,
    program_silence: Silence,
    /// The RX-stall verdict on the held breaks and jumps (`miss_watch::judge`).
    judge: Judge,
    /// Each tone channel's breaks since the last summary that were the
    /// reception's.
    tone_rx: Vec<u64>,
}

/// Each RX flow slot's trouble (packets lost or too late, dstack's own
/// counters) and flow id for the output watch's verdict (dasio#207, #386).
/// Relaxed reads per slot, not one snapshot: a flow change landing between
/// them pairs the old id with the new count, which `Stall` reads as no
/// change for one tick and a change on the next (one tick's error at most).
fn rx_view(rx: &RxShared) -> ([u64; MAX_FLOWS], [u64; MAX_FLOWS]) {
    (
        std::array::from_fn(|slot| {
            let lane = rx.lane(slot);
            stall::trouble(lane.gaps, lane.late, lane.late_at_read)
        }),
        std::array::from_fn(|slot| stall::flow_id(rx.source(slot))),
    )
}

/// The flow slot the watch's tone channel `i` comes over now.
fn tone_slot(w: &Setup, rx: &RxShared, i: usize) -> Option<usize> {
    let (channel, _) = w.cfg.tone.get(i)?;
    rx.route(*channel).map(|r| r.flow)
}

/// A dB figure for the log: to a tenth.
fn tenth_db(ratio: f64) -> f64 {
    (tone::db(ratio) * 10.0).round() / 10.0
}

impl Reader {
    /// The reader of an instance whose folder is `dir`.
    pub(super) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            ..Self::default()
        }
    }

    /// The samples around each tone channel's splice, written to a file by
    /// a thread of its own: this loop is the driver's sign of life, and a
    /// slow disk must not hold it.
    fn save_clips(&self, w: &Setup, rate: u32) {
        for (i, (_, name)) in w.cfg.tone.iter().enumerate() {
            let Some(c) = w.tones.clip(i).take() else {
                continue;
            };
            let (dir, watch, name) = (self.dir.clone(), w.cfg.name.clone(), name.clone());
            let spawned = std::thread::Builder::new()
                .name("tone-clip".into())
                .spawn(move || save_clip(&dir, &watch, i, &name, rate, &c));
            if let Err(e) = spawned {
                warn!(err = %e, "the thread that saves a test tone's splice did not start (dasio#207)");
            }
        }
    }

    /// The breaks since the last tick (100 ms), logged; `now` reads the
    /// media position (samples at `rate`) for their age. `rx` is the
    /// device's reception: the zero and repeat breaks, the program jumps and
    /// the tones' breaks are held two ticks and logged as a host's miss, a
    /// jump and a break, or, with packets of several sources (a tone's
    /// break: of its own flow) lost or too late around them, as the
    /// reception's.
    pub(super) fn tick(
        &mut self,
        w: &Setup,
        now: impl Fn() -> Option<u64>,
        rate: u32,
        rx: &RxShared,
    ) {
        self.save_clips(w, rate);
        self.breaks.clear();
        let lost = w.events.drain(&mut self.tail, &mut self.breaks);
        if lost > 0 {
            warn!(
                lost,
                "the output watch lost breaks: more than its ring holds in 100 ms"
            );
        }
        self.tone_breaks.clear();
        let lost = w
            .tones
            .events
            .drain(&mut self.tone_tail, &mut self.tone_breaks);
        if lost > 0 {
            warn!(
                lost,
                "the tone check lost breaks: more than its ring holds in 100 ms (dasio#207)"
            );
        }
        self.program_jumps.clear();
        let lost = w
            .programs
            .events
            .drain(&mut self.program_tail, &mut self.program_jumps);
        if lost > 0 {
            warn!(
                lost,
                "the program check lost events: more than its ring holds in 100 ms (dasio#207)"
            );
        }
        self.loops.clear();
        let lost = w.programs.loops.drain(&mut self.loop_tail, &mut self.loops);
        if lost > 0 {
            warn!(
                lost,
                "the loop check lost events: more than its ring holds in 100 ms (dasio#207)"
            );
        }
        let (rx_trouble, rx_flows) = rx_view(rx);
        let due = self.judge.tick(
            &rx_trouble,
            &rx_flows,
            std::mem::take(&mut self.breaks),
            std::mem::take(&mut self.program_jumps),
        );
        let slot_of = |i| tone_slot(w, rx, i);
        let tones = std::mem::take(&mut self.tone_breaks);
        let tones = self.judge.tones(tones, slot_of);
        if due.is_empty() && tones.is_empty() && self.loops.is_empty() {
            return;
        }
        let now = now();
        self.log_breaks(w, &due, now, rate);
        self.log_tones(w, &tones, now, rate);
        self.log_jumps(w, &due, now, rate);
        for l in looped::lines(&self.loops) {
            warn!(
                watch = %w.cfg.name,
                channels = %miss_watch::program_names(&l.channels, &w.cfg),
                at = l.at,
                lag = l.lag,
                samples = l.len,
                ms = looped::ms(l.len, rate),
                peak_dbfs = tenth_db(l.peak),
                grid = program::grid(l.at, w.cfg.block),
                ago_ms = now.map(|n| miss_watch::age_ms(l.at, n, rate)),
                "a watched program output looped: the same samples came again `lag` samples \
                 later, over `samples` samples (a device replaying its buffer while its host \
                 does not serve it); peak_dbfs = the loudest repeated sample (dasio#207)"
            );
        }
    }

    /// The tones' breaks due now, as the watched host's or as the
    /// reception's (dasio#386); the second counts for the 10-second line.
    fn log_tones(&mut self, w: &Setup, due: &[(ToneBreak, Label)], now: Option<u64>, rate: u32) {
        for (b, label) in due {
            let channel = w.cfg.tone.get(b.channel).map_or("?", |(_, n)| n.as_str());
            let ago_ms = now.map(|n| miss_watch::age_ms(b.at, n, rate));
            if *label == Label::Stall {
                if self.tone_rx.len() <= b.channel {
                    self.tone_rx.resize(b.channel + 1, 0);
                }
                self.tone_rx[b.channel] += 1;
                warn!(
                    watch = %w.cfg.name,
                    channel,
                    kind = b.kind.name(),
                    at = b.at,
                    samples = b.len,
                    db = tenth_db(b.rel),
                    ago_ms,
                    "a watched test tone was cut while packets of its flow came too late or not at \
                     all: the reception, not the watched host's sound (dasio#386)"
                );
                continue;
            }
            warn!(
                watch = %w.cfg.name,
                channel,
                kind = b.kind.name(),
                at = b.at,
                samples = b.len,
                db = tenth_db(b.rel),
                ago_ms,
                "a watched test tone broke: click = samples off the sine (db: the worst residual \
                 against the tone), level = its level stepped (db: the step) (dasio#207)"
            );
        }
    }

    /// The zero and repeat breaks due now, as a host's miss or, in an RX
    /// stall, as its cut (a line the event trigger does not match).
    fn log_breaks(&self, w: &Setup, due: &Due, now: Option<u64>, rate: u32) {
        for g in miss_watch::group(&due.breaks, w.cfg.block) {
            if due.label == Label::Stall {
                warn!(
                    watch = %w.cfg.name,
                    kind = g.kind.name(),
                    samples = g.len,
                    ago_ms = now.map(|n| miss_watch::age_ms(g.at, n, rate)),
                    held_ms = due.break_held_ms,
                    channels = %miss_watch::channel_names(&g, &w.cfg),
                    broke = g.channels.len(),
                    of = w.cfg.rx.len(),
                    sources = due.sources,
                    "a watched output was cut while RX packets were missing or late from several \
                     sources: an RX stall, not an ASIO host's missed buffer (dasio#207)"
                );
                continue;
            }
            warn!(
                watch = %w.cfg.name,
                kind = g.kind.name(),
                samples = g.len,
                ago_ms = now.map(|n| miss_watch::age_ms(g.at, n, rate)),
                held_ms = due.break_held_ms,
                channels = %miss_watch::channel_names(&g, &w.cfg),
                broke = g.channels.len(),
                of = w.cfg.rx.len(),
                "a watched output broke like an ASIO host's missed buffer (dasio#207)"
            );
        }
    }

    /// The program jumps due now, as a jump or, in an RX stall, as its cut.
    fn log_jumps(&mut self, w: &Setup, due: &Due, now: Option<u64>, rate: u32) {
        for l in self.program_lines.lines(&due.jumps, w.cfg.block, rate) {
            if due.label == Label::Stall {
                warn!(
                    watch = %w.cfg.name,
                    channels = %miss_watch::program_names(&l.channels, &w.cfg),
                    at = l.at,
                    db = tenth_db(l.ratio),
                    peak_dbfs = program::peak_dbfs(l.steps),
                    grid = l.grid,
                    ago_ms = now.map(|n| miss_watch::age_ms(l.at, n, rate)),
                    held_ms = due.jump_held_ms,
                    sources = due.sources,
                    "a watched program audio step came while RX packets were missing or late from \
                     several sources: an RX stall's cut, not an ASIO host's missed buffer (dasio#207)"
                );
                continue;
            }
            warn!(
                watch = %w.cfg.name,
                channels = %miss_watch::program_names(&l.channels, &w.cfg),
                at = l.at,
                db = tenth_db(l.ratio),
                peak_dbfs = program::peak_dbfs(l.steps),
                grid = l.grid,
                since_prev = l.since_prev,
                rem = l.rem,
                same_grid_5s = l.cluster,
                candidate = program::candidate(l.cluster),
                ago_ms = now.map(|n| miss_watch::age_ms(l.at, n, rate)),
                held_ms = due.jump_held_ms,
                "a watched program output jumped: a step in the audio, db = its peak over the \
                 quiet around it, peak_dbfs = the peak itself (under about -50 is a step nobody \
                 hears), grid = at modulo the block (the host's misses share one value), rem = the distance to the channel's previous jump modulo the \
                 host block (0 = a whole number of blocks, like the host's misses), same_grid_5s = the \
                 jumps on this grid in the 5 s up to this one, this one included (candidate = enough \
                 of them for a run of host misses: those come in runs on one grid, music's steps \
                 do not) (dasio#207)"
            );
        }
    }

    /// What is still held, logged now (the device loop ends): one more look
    /// at the RX gaps and flows first, then judged like any other tick.
    pub(super) fn flush(
        &mut self,
        w: &Setup,
        now: impl Fn() -> Option<u64>,
        rate: u32,
        rx: &RxShared,
    ) {
        let (rx_trouble, rx_flows) = rx_view(rx);
        let due = self.judge.flush(&rx_trouble, &rx_flows);
        let slot_of = |i| tone_slot(w, rx, i);
        let tones = self.judge.flush_tones(slot_of);
        if due.is_empty() && tones.is_empty() {
            return;
        }
        let now = now();
        self.log_breaks(w, &due, now, rate);
        self.log_tones(w, &tones, now, rate);
        self.log_jumps(w, &due, now, rate);
    }
}

/// Each tone and program channel's figures since the last summary (every
/// 10 s), logged.
pub(super) fn summary(r: &mut Reader, w: &Setup, rate: u32) {
    program_summary(&mut r.program_silence, w);
    for (i, (_, name)) in w.cfg.tone.iter().enumerate() {
        let s = w.tones.take(i);
        let silent = r.tone_silence.note(i, s.checked > 0);
        if s.checked == 0 {
            // Logged at the first silent window and then every 10 min.
            if let Some(silent_s) = silent {
                info!(
                    watch = %w.cfg.name,
                    channel = %name,
                    silent_s,
                    "a watched test tone: nothing checked in the last 10 s (no tone, at or under \
                     -80 dBFS, outside 40 Hz to 0.45 of the rate, or not clean enough to fit) \
                     (dasio#207)"
                );
            }
            continue;
        }
        // No level window ended (breaks faster than one): no amplitude.
        let levels = s.amp_max > 0.0;
        let hz = (tone::hz(s.c, rate) * 10.0).round() / 10.0;
        // Held two ticks, so a break near a window's end counts in the next.
        let by_rx = r.tone_rx.get_mut(i).map_or(0, std::mem::take);
        info!(
            watch = %w.cfg.name,
            channel = %name,
            checked = s.checked,
            breaks = s.breaks,
            by_rx,
            worst_db = tenth_db(s.worst),
            amp_min_dbfs = levels.then(|| tenth_db(s.amp_min)),
            amp_max_dbfs = levels.then(|| tenth_db(s.amp_max)),
            hz,
            "a watched test tone over the last 10 s (dasio#207)"
        );
        let jump = tone::block_jump(s.c, w.cfg.block);
        if tone::blind(jump) {
            warn!(
                watch = %w.cfg.name,
                channel = %name,
                hz,
                block = w.cfg.block,
                jump_db = tenth_db(jump),
                "a watched test tone is blind to a repeated or skipped host block: the block is \
                 a whole number of its periods; give the tone another frequency, e.g. 440 Hz \
                 (dasio#207)"
            );
        }
    }
}

/// Writes one clip of tone channel `i` (`name`) into the instance folder
/// `dir` and logs where it is.
fn save_clip(dir: &Path, watch: &str, i: usize, name: &str, rate: u32, c: &clip::Taken) {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    match clip::save(dir, ms, i, &clip::text(c, watch, name, rate)) {
        Ok(Some(clip::Saved { file, gone })) => info!(
            watch = %watch,
            channel = %name,
            splice = c.splice,
            samples = c.samples.len(),
            file = %file.display(),
            gone = %gone.join(", "),
            "the samples around a watched test tone's splice are saved (dasio#207)"
        ),
        Ok(None) => warn!(
            channel = %name,
            splice = c.splice,
            files = clip::MAX_FILES,
            "the samples around a watched test tone's splice are not saved: the folder is full \
             and no file in it that can go is an hour old by its name (dasio#207)"
        ),
        Err(e) => warn!(
            err = %e,
            channel = %name,
            splice = c.splice,
            "the samples around a watched test tone's splice are not saved (dasio#207)"
        ),
    }
}

/// Each program channel's figures since the last summary (every 10 s).
fn program_summary(silence: &mut Silence, w: &Setup) {
    for (i, (_, name)) in w.cfg.program.iter().enumerate() {
        let s = w.programs.take(i);
        let silent = silence.note(i, s.checked > 0);
        if s.checked == 0 {
            if let Some(silent_s) = silent {
                info!(
                    watch = %w.cfg.name,
                    channel = %name,
                    silent_s,
                    "a watched program output: nothing checked in the last 10 s (digital \
                     silence) (dasio#207)"
                );
            }
            continue;
        }
        info!(
            watch = %w.cfg.name,
            channel = %name,
            checked = s.checked,
            jumps = s.jumps,
            worst_db = (s.worst > 0.0).then(|| tenth_db(s.worst)),
            floor_dbfs = (program::floor_dbfs(&s) * 10.0).round() / 10.0,
            "a watched program output over the last 10 s (dasio#207)"
        );
    }
}
