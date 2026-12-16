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
