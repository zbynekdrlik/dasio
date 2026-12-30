use super::*;

const FILE_TEXT: &str = r#"
[to_asio.devices]
songplayer-pp = -20.0
"Console A" = 3
[to_asio.channels]
3 = -2.5
[from_asio.channels]
1 = -6.0
"#;

fn from(names: &[&str]) -> Vec<Option<String>> {
    names
        .iter()
        .map(|n| (!n.is_empty()).then(|| n.to_string()))
        .collect()
}

fn missing() -> io::Result<String> {
    Err(io::ErrorKind::NotFound.into())
}

fn text(t: &str) -> io::Result<String> {
    Ok(t.to_string())
}

#[test]
fn a_device_gain_follows_its_channels_and_a_channel_gain_adds_up() {
    let g = parse(FILE_TEXT, 4, 2).unwrap();
    // Dante's names do not tell case apart.
    let sources = from(&["SongPlayer-PP", "", "songplayer-pp", "console a"]);
    assert_eq!(g.to_asio(&sources), [-20.0, 0.0, -22.5, 3.0]);
    assert_eq!(g.from_asio(2), [-6.0, 0.0]);
    assert!(g.unused(&sources).is_empty());
    assert_eq!(
        g.describe(&sources),
        "Console A +3.0 dB, songplayer-pp -20.0 dB, RX 3 -2.5 dB, TX 1 -6.0 dB"
    );
    let moved = from(&["console a", "", "", ""]);
    assert_eq!(g.to_asio(&moved), [3.0, 0.0, -2.5, 0.0]);
    assert_eq!(g.unused(&moved), ["songplayer-pp"]);
    assert_eq!(
        g.describe(&moved),
        "Console A +3.0 dB, songplayer-pp -20.0 dB (patched to no channel), RX 3 -2.5 dB, TX 1 -6.0 dB"
    );
}

#[test]
fn a_sum_of_gains_stays_within_the_range_s_top() {
    let g = parse(
        "[to_asio.devices]\na = 10\n[to_asio.channels]\n1 = 10",
        1,
        0,
    )
    .unwrap();
    assert_eq!(g.to_asio(&from(&["a"])), [MAX_DB]);
}

#[test]
fn an_empty_file_and_a_byte_order_mark_read() {
    assert_eq!(parse("", 1, 1).unwrap(), Gains::default());
    let g = parse("\u{feff}[from_asio.channels]\n1 = -1", 1, 1).unwrap();
    assert_eq!(g.from_asio(1), [-1.0]);
    assert_eq!(Gains::default().describe(&[]), "");
}

#[test]
fn a_wrong_file_names_what_is_wrong() {
    for (t, why) in [
        ("to_asio = 1", "`to_asio` must be a table"),
        ("[to_asio]\ndevices = 1", "`to_asio.devices` must be"),
        (
            "[from_asio.devices]\na = 1",
            "unknown table `from_asio.devices`",
        ),
        (
            "[to_asio.channels]\n0 = 1",
            "0 is not one of the device's 4 RX",
        ),
        (
            "[to_asio.channels]\n5 = 1",
            "5 is not one of the device's 4 RX",
        ),
        (
            "[from_asio.channels]\n3 = 1",
            "3 is not one of the device's 2 TX",
        ),
        ("[to_asio.channels]\na = 1", "a is not one of"),
        ("[to_asio.channels]\n1 = 1\n01 = 2", "1 is given twice"),
        ("[to_asio.devices]\na = 1\nA = 2", "given twice"),
        (
            "[to_asio.devices]\na = \"1\"",
            "the gain of a must be a number",
        ),
        (
            "[to_asio.devices]\na = 12.1",
            "the gain of a is 12.1 dB: -60 to 12",
        ),
        ("[to_asio.devices]\na = -60.1", "-60.1 dB"),
        ("[to_asio.devices]\na = nan", "NaN dB"),
        ("[to_asio", "gains.toml:"),
    ] {
        let e = parse(t, 4, 2).unwrap_err();
        assert!(e.contains(why), "{t:?}: {e}");
    }
    assert!(
        parse(
            "[to_asio.devices]\na = 12\nb = -60\n[to_asio.channels]\n4 = 0",
            4,
            2
        )
        .is_ok()
    );
}

#[test]
fn the_start_takes_no_file_as_no_gain_and_refuses_a_broken_one() {
    let k = Keeper::new(missing(), 4, 2).unwrap();
    assert_eq!(*k.gains(), Gains::default());
    assert!(Keeper::new(text("[x]"), 4, 2).is_ok());
    assert!(Keeper::new(text("x = 1"), 4, 2).is_err());
    let e = Keeper::new(Err(io::ErrorKind::PermissionDenied.into()), 4, 2).unwrap_err();
    assert!(e.starts_with("gains.toml: "), "{e}");
}

#[test]
fn a_change_counts_after_two_equal_reads() {
    let mut k = Keeper::new(missing(), 4, 2).unwrap();
    let half = "[from_asio.channels]\n1 = -";
    // Half written: never judged, the next read differs.
    assert_eq!(k.look(text(half)), None);
    assert_eq!(k.look(text(FILE_TEXT)), None);
    assert_eq!(*k.gains(), Gains::default());
    assert_eq!(k.look(text(FILE_TEXT)), None);
    assert_eq!(*k.gains(), parse(FILE_TEXT, 4, 2).unwrap());
}

#[test]
fn a_broken_or_missing_file_keeps_the_gains_and_says_so_once() {
    let mut k = Keeper::new(text(FILE_TEXT), 4, 2).unwrap();
    let running = k.gains().clone();
    for read in [|| text("x = 1"), missing] {
        assert_eq!(k.look(read()), None);
        let why = k.look(read()).expect("said");
        assert!(why.starts_with("gains.toml: "), "{why}");
        assert_eq!(k.look(read()), None, "once");
        assert_eq!(k.problem, Some(why));
        assert_eq!(*k.gains(), running);
    }
    // The old text again: the problem is over.
    k.look(text(FILE_TEXT));
    k.look(text(FILE_TEXT));
    assert_eq!(k.problem, None);
    // An emptied file ends the gains; its removal then says nothing.
    k.look(text(""));
    k.look(text(""));
    assert_eq!(*k.gains(), Gains::default());
    assert_eq!(k.look(missing()), None);
    assert_eq!(k.look(missing()), None);
    assert_eq!(k.problem, None);
}

/// Outputs all ones, and counts the discontinuities it hears.
struct Ones(Arc<AtomicU64>);

impl Process for Ones {
    fn process(&mut self, block: &mut Block<'_>) {
        for c in 0..block.outputs() {
            block.output(c).fill(1.0);
        }
    }
    fn discontinuity(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

fn ones() -> Ones {
    Ones(Arc::default())
}

fn block<P: Process>(p: &mut Gained<P>, outputs: usize, frames: usize) -> Vec<f64> {
    let mut out = vec![0.0; outputs * frames];
    p.process(&mut Block::new(frames, &[], &mut out));
    out
}

#[test]
fn a_channel_starts_at_its_gain_and_zero_db_is_untouched() {
    let table = Arc::new(Table::new(&[-20.0, 0.0]));
    let mut p = Gained::new(ones(), table, 48_000);
    // A third output the table does not hold stays as it is.
    let out = block(&mut p, 3, 4);
    assert!(out[..4].iter().all(|s| (s - 0.1).abs() < 1e-12), "{out:?}");
    assert_eq!(out[4..], [1.0; 8]);
}

#[test]
fn a_new_gain_is_a_ramp_of_20_ms_that_ends_on_it() {
    let table = Arc::new(Table::new(&[0.0]));
    let mut p = Gained::new(ones(), Arc::clone(&table), 48_000);
    table.set(&[-20.0]);
    let out: Vec<f64> = (0..20).flat_map(|_| block(&mut p, 1, 64)).collect();
    let step = 0.9 / 960.0;
    assert!((out[0] - (1.0 - step)).abs() < 1e-9, "{}", out[0]);
    assert!((out[479] - 0.55).abs() < 1e-9, "{}", out[479]);
    assert!(out[958] > factor(-20.0));
    assert!(out[959..].iter().all(|&s| s == factor(-20.0)));
    for w in out.windows(2) {
        assert!(w[0] - w[1] < step * 1.001, "a step: {w:?}");
    }
    // Back up on the way down: from where it is.
    table.set(&[-60.0]);
    let low = block(&mut p, 1, 64)[63];
    table.set(&[0.0]);
    let up = block(&mut p, 1, 64);
    assert!(up[0] > low && up[0] - low < 2e-3, "{low} then {}", up[0]);
}

#[test]
fn a_discontinuity_reaches_the_wrapped_processor() {
    let inner = ones();
    let heard = Arc::clone(&inner.0);
    Gained::new(inner, Arc::new(Table::new(&[])), 48_000).discontinuity();
    assert_eq!(heard.load(Ordering::Relaxed), 1);
}

#[test]
fn the_running_gains_follow_the_file_and_the_subscriptions() {
    let k = Keeper::new(text(FILE_TEXT), 4, 2).unwrap();
    let a = from(&["songplayer-pp", "console a", "", ""]);
    let mut l = Live::new(k, a.clone());
    let (rx, tx) = (l.to_asio(), l.from_asio());
    let t = Instant::now();
    assert_eq!(rx.get(0), factor(-20.0));
    assert_eq!(tx.get(0), factor(-6.0));
    assert_eq!(l.shown().to_asio, [-20.0, 3.0, -2.5, 0.0]);
    assert!(!l.state().warn);
    assert_eq!(l.refresh(&a, t), None);
    // Unpatched: the gain stays for what the buffers still hold, and the
    // device with no channel is told.
    let c = l.refresh(&from(&["", "console a", "", ""]), t).unwrap();
    assert!(c.warn && c.text.contains("patched to no channel"), "{c:?}");
    assert!(l.shown().unpatched);
    assert_eq!(rx.get(0), factor(-20.0));
    // Other sources: the lower gain of the old and the new one at once, the
    // new one's own after the hold.
    let moved = from(&["console a", "", "", "songplayer-pp"]);
    let c = l.refresh(&moved, t).unwrap();
    assert!(!c.warn, "{c:?}");
    assert_eq!(rx.get(0), factor(-20.0), "the old source may still play");
    assert_eq!(rx.get(3), factor(-20.0));
    let end = t + HOLD;
    assert_eq!(l.refresh(&moved, end - Duration::from_millis(1)), None);
    assert!(l.refresh(&moved, end).is_some());
    assert_eq!(rx.get(0), factor(3.0));
    assert_eq!(rx.get(3), factor(-20.0));
    // A broken file shows; the gains stay.
    l.file_read(text("x = 1"));
    assert!(l.file_read(text("x = 1")).is_some());
    l.refresh(&moved, end).unwrap();
    assert!(l.shown().problem.is_some());
    assert_eq!(rx.get(3), factor(-20.0));
    // Emptied: every channel at 0 dB.
    l.file_read(text(""));
    l.file_read(text(""));
    let c = l.refresh(&moved, end).unwrap();
    assert_eq!(c.text, "none: every channel at 0 dB");
    assert_eq!((rx.get(3), tx.get(0)), (1.0, 1.0));
    assert_eq!(l.shown().problem, None);
}

const BOTH_WAYS: &str = r#"
[level_difference]
db = 11.0
tx = [2]
[to_asio.devices]
a = -3.0
[to_asio.channels]
2 = 1.5
[from_asio.channels]
1 = -6.0
2 = -2.0
"#;

#[test]
fn a_level_difference_acts_both_ways_beside_the_own_gains() {
    let g = parse(BOTH_WAYS, 3, 3).unwrap();
    // Into ASIO every channel, patched or not.
    assert_eq!(g.to_asio(&from(&["a", "", "b"])), [-14.0, -9.5, -11.0]);
    // Back only the channel that follows it.
    assert_eq!(g.from_asio(3), [-6.0, 9.0, 0.0]);
    assert_eq!(
        g.describe(&from(&["a"])),
        "level difference +11.0 dB (back on TX 2), a -3.0 dB, RX 2 +1.5 dB, TX 1 -6.0 dB, TX 2 -2.0 dB"
    );
    let g = parse("[level_difference]\ndb = -2", 1, 1).unwrap();
    assert_eq!(g.to_asio(&from(&[""])), [2.0]);
    assert_eq!(g.from_asio(1), [0.0], "no channel follows by itself");
    assert_eq!(
        g.describe(&[]),
        "level difference -2.0 dB (back on no TX channel)"
    );
    // No difference: nothing to say.
    let g = parse("[level_difference]\ndb = 0\ntx = [1]", 1, 1).unwrap();
    assert_eq!(g.describe(&[]), "");
    // The sum on the way back has the range's top too.
    let g = parse("[level_difference]\ndb = 24\ntx = [1]", 1, 1).unwrap();
    assert_eq!(g.from_asio(1), [MAX_DB]);
}

#[test]
fn a_wrong_level_difference_names_what_is_wrong() {
    for (t, why) in [
        ("level_difference = 1", "`level_difference` must be a table"),
        (
            "[level_difference]",
            "`level_difference.db` must be a number",
        ),
        ("[level_difference]\ndb = \"1\"", "must be a number"),
        ("[level_difference]\ndb = 24.5", "24.5 dB: -24 to 24"),
        ("[level_difference]\ndb = -24.5", "-24.5 dB"),
        ("[level_difference]\ndb = nan", "NaN dB"),
        (
            "[level_difference]\ndb = 1\nrx = [1]",
            "unknown key `level_difference.rx`",
        ),
        ("[level_difference]\ndb = 1\ntx = 1", "must be a list"),
        (
            "[level_difference]\ndb = 1\ntx = [0]",
            "0 is not one of the device's 2 TX",
        ),
        ("[level_difference]\ndb = 1\ntx = [3]", "3 is not one of"),
        ("[level_difference]\ndb = 1\ntx = [\"1\"]", "is not one of"),
        (
            "[level_difference]\ndb = 1\ntx = [1, 1]",
            "1 is given twice",
        ),
        ("[levels.a]\nb = 1", "from_asio.channels, level_difference"),
    ] {
        let e = parse(t, 4, 2).unwrap_err();
        assert!(e.contains(why), "{t:?}: {e}");
    }
    let edges = "[level_difference]\ndb = -24\ntx = [1, 2]";
    assert_eq!(parse(edges, 1, 2).unwrap().difference.db, MIN_DIFFERENCE_DB);
    assert!(parse("[level_difference]\ndb = 24", 1, 1).is_ok());
}

#[test]
fn a_written_file_reads_back_as_the_same_gains() {
    for t in [
        "",
        FILE_TEXT,
        BOTH_WAYS,
        "[level_difference]\ndb = -0.5",
        "[level_difference]\ndb = 0\ntx = [1, 3]",
        "[to_asio.devices]\n\"odd \\\"name\\\" = 1\" = -0.1",
    ] {
        let g = parse(t, 4, 4).unwrap();
        let text = g.to_toml();
        assert_eq!(parse(&text, 4, 4).unwrap(), g, "{text}");
        assert!(text.starts_with("# The bridge's gains"), "{text}");
    }
    // 0 dB is no gain: not written.
    let g = parse(
        "[to_asio.devices]\na = 0\n[from_asio.channels]\n1 = 0",
        1,
        1,
    )
    .unwrap();
    assert_eq!(parse(&g.to_toml(), 1, 1).unwrap(), Gains::default());
}

#[test]
fn the_meters_show_each_channel_before_and_after_its_gain() {
    let mut l = Live::new(
        Keeper::new(text("[from_asio.channels]\n1 = -20"), 2, 1).unwrap(),
        from(&["a", ""]),
    );
    let t = Instant::now();
    assert_eq!(l.from_asio_level(0, t), View::default());
    let mut back = Gained::new(ones(), l.from_asio(), 48_000);
    block(&mut back, 1, 64);
    l.look_at_levels(t);
    let v = l.from_asio_level(0, t);
    assert!((v.now.unwrap() + 20.0).abs() < 1e-9, "{v:?}");
    assert!(v.hour_before.unwrap().abs() < 1e-9, "{v:?}");
    assert_eq!(l.to_asio_level(0, t), View::default(), "the other way");
    let mut into = Gained::new(ones(), l.to_asio(), 48_000);
    block(&mut into, 2, 64);
    l.look_at_levels(t);
    assert!(l.to_asio_level(1, t).now.unwrap().abs() < 1e-9);
    // On a ramp the louder end counts: up from -20 dB to over full scale.
    l.from_asio().set(&[6.0]);
    for _ in 0..16 {
        block(&mut back, 1, 64);
    }
    l.look_at_levels(t);
    let v = l.from_asio_level(0, t);
    assert!((v.now.unwrap() - 6.0).abs() < 1e-9 && v.cut, "{v:?}");
}

#[test]
fn the_patched_sources_are_the_ones_now() {
    let a = from(&["a", "b"]);
    let mut l = Live::new(Keeper::new(missing(), 2, 1).unwrap(), a.clone());
    assert_eq!(l.patched(), a);
    let one = from(&["", "b"]);
    l.refresh(&one, Instant::now());
    assert_eq!(l.patched(), one);
}

#[test]
fn the_keeper_knows_whether_the_file_is_still_the_one_it_took() {
    let mut k = Keeper::new(missing(), 1, 1).unwrap();
    assert!(k.decided_on(missing()), "no file and no gain");
    let a = "[from_asio.channels]\n1 = -6";
    assert!(!k.decided_on(text(a)));
    k.look(text(a));
    assert!(!k.decided_on(text(a)), "read once, not taken yet");
    k.look(text(a));
    assert!(k.decided_on(text(a)));
    assert!(!k.decided_on(missing()), "deleted since");
    // A broken file that was looked at twice may be replaced.
    k.look(text("x"));
    k.look(text("x"));
    assert!(k.decided_on(text("x")));
}

#[test]
fn the_sums_into_asio_are_not_clamped() {
    let g = parse(
        "[to_asio.devices]\na = 6\n[level_difference]\ndb = -24",
        2,
        1,
    )
    .unwrap();
    let from = from(&["a", ""]);
    assert_eq!(g.to_asio_sums(&from), [30.0, 24.0]);
    assert_eq!(g.to_asio(&from), [MAX_DB, MAX_DB]);
}
