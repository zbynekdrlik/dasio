use super::*;
use crate::gains::{self, Gained, Keeper, parse};
use dstack_audio_io::{Block, Process};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Outputs its level on every channel.
struct Tone(f64);

impl Process for Tone {
    fn process(&mut self, block: &mut Block<'_>) {
        for c in 0..block.outputs() {
            block.output(c).fill(self.0);
        }
    }
    fn discontinuity(&mut self) {}
}

fn names() -> Names {
    let of = |n: &[&str]| n.iter().map(|s| s.to_string()).collect();
    Names {
        rx: of(&["TO 1", "TO 2", "TO 3"]),
        tx: of(&["MAIN L", "MAIN R"]),
    }
}

/// Three RX channels, two of them patched from `player`, and two TX.
fn live(file: &str) -> Live {
    let player = Some("player".to_string());
    let keeper = Keeper::new(Ok(file.to_string()), 3, 2).unwrap();
    Live::new(keeper, vec![player.clone(), player, None])
}

/// Plays `level` through both directions of `l` once and takes the meters.
fn play(l: &mut Live, level: f64, now: Instant) {
    for (table, channels) in [(l.to_asio(), 3), (l.from_asio(), 2)] {
        let mut out = vec![0.0; channels * 8];
        Gained::new(Tone(level), table, 48_000).process(&mut Block::new(8, &[], &mut out));
    }
    l.look_at_levels(now);
}

fn asked(difference: f64, follows: bool) -> Value {
    json!({
        "version": 1, "level_difference_db": difference,
        "sources": {"player": 0.0}, "inputs": {},
        "channels": {
            "01": {"gain_db": 0.0, "follows": follows},
            "02": {"gain_db": 0.0, "follows": false},
        }
    })
}

#[test]
fn rig_toml_names_where_it_answers_and_the_machine() {
    let c = config("\u{feff}addr = \"0.0.0.0:8795\"\nmachine = \" pc-1 \"").unwrap();
    assert_eq!(c.addr, "0.0.0.0:8795".parse().unwrap());
    assert_eq!(c.machine, "pc-1");
    assert_eq!(c.token_file, None);
    let c = config("addr = \"127.0.0.1:1\"\nmachine = \"a\"\ntoken_file = \"t\"").unwrap();
    assert_eq!(c.token_file, Some(PathBuf::from("t")));
    for (t, why) in [
        ("machine = \"a\"", "`addr` is missing"),
        ("addr = \"0.0.0.0:1\"", "`machine` is missing"),
        ("addr = \"0.0.0.0\"\nmachine = \"a\"", "no address and port"),
        ("addr = 1", "`addr` must be a non-empty string"),
        (
            "addr = \"0.0.0.0:1\"\nmachine = \" \"",
            "`machine` must be a non-empty string",
        ),
        ("port = 1", "unknown key `port`"),
        ("addr", "rig.toml: "),
    ] {
        let e = config(t).unwrap_err();
        assert!(e.contains(why), "{t:?}: {e}");
    }
}

#[test]
fn without_rig_toml_there_is_no_api_and_a_broken_one_is_an_error() {
    let dir = tempdir("setup");
    assert_eq!(setup(&dir), Ok(None));
    std::fs::write(dir.join(FILE), "addr = \"0.0.0.0:1\"\nmachine = \"a\"").unwrap();
    assert_eq!(setup(&dir).unwrap().unwrap().machine, "a");
    std::fs::write(dir.join(FILE), "x").unwrap();
    assert!(setup(&dir).is_err());
    std::fs::remove_file(dir.join(FILE)).unwrap();
    // A folder in its place does not read.
    std::fs::create_dir(dir.join(FILE)).unwrap();
    assert!(setup(&dir).unwrap_err().starts_with("rig.toml: "));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_settings_list_every_patched_device_and_every_output() {
    let l = live(
        "[to_asio.devices]\nPlayer = -11\ngone = 2\n[to_asio.channels]\n3 = -1\n\
         [level_difference]\ndb = 4\ntx = [2]\n[from_asio.channels]\n1 = -6",
    );
    let want = json!({
        "version": 1, "level_difference_db": 4.0,
        "sources": {"Player": -11.0, "gone": 2.0}, "inputs": {"03": -1.0},
        "channels": {
            "01": {"gain_db": -6.0, "follows": false},
            "02": {"gain_db": 0.0, "follows": true},
        }
    });
    assert_eq!(settings(&l), want);
    // What it shows is what it takes.
    assert_eq!(gains_of(&want, 3, 2).unwrap(), *l.gains());
    assert_eq!(settings(&live(""))["sources"], json!({"player": 0.0}));
}

#[test]
fn the_sources_stand_by_name_whatever_the_patch_s_order() {
    let keeper = Keeper::new(Ok("[to_asio.devices]\nmid = -3".into()), 3, 2).unwrap();
    let patch = |n: &str| Some(n.to_string());
    let l = Live::new(keeper, vec![patch("zeta"), patch("alpha"), patch("mid")]);
    let c = settings(&l);
    let names: Vec<_> = c["sources"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["alpha", "mid", "zeta"]);
}

#[test]
fn a_config_is_whole_and_names_the_field_that_is_wrong() {
    let ok = asked(3.0, true);
    let g = gains_of(&ok, 3, 2).unwrap();
    assert_eq!(g.from_asio(2), [3.0, 0.0]);
    assert!(g.to_asio_devices.is_empty(), "0 dB is no gain");
    let with = |at: &str, v: Value| {
        let mut c = ok.clone();
        *c.pointer_mut(at).unwrap() = v;
        c
    };
    let add = |at: &str, k: &str, v: Value| {
        let mut c = ok.clone();
        c.pointer_mut(at).unwrap()[k] = v;
        c
    };
    let without = |at: &str, k: &str| {
        let mut c = ok.clone();
        let o = c.pointer_mut(at).unwrap().as_object_mut().unwrap();
        o.remove(k).unwrap();
        c
    };
    let channel = json!({"gain_db": 0.0, "follows": false});
    for (c, why) in [
        (json!([]), "config is no object"),
        (without("", "version"), "version is missing"),
        (
            without("", "level_difference_db"),
            "level_difference_db is missing",
        ),
        (without("", "sources"), "sources is missing"),
        (without("", "inputs"), "inputs is missing"),
        (without("", "channels"), "channels is missing"),
        (without("/channels", "02"), "channels.02 is missing"),
        (
            without("/channels/01", "follows"),
            "channels.01.follows is missing",
        ),
        (
            without("/channels/01", "gain_db"),
            "channels.01.gain_db is missing",
        ),
        (with("/version", json!(2)), "version 2 is not 1"),
        (
            with("/level_difference_db", json!(24.5)),
            "level_difference_db must be a number of dB, -24 to 24, not 24.5",
        ),
        (
            with("/level_difference_db", json!("1")),
            "level_difference_db must be",
        ),
        (
            with("/sources/player", json!(12.5)),
            "sources.player must be a number of dB, -60 to 12",
        ),
        (with("/sources", json!(1)), "sources is no object"),
        (add("/sources", "PLAYER", json!(1)), "is given twice"),
        (add("/sources", " ", json!(1)), "without a name"),
        (
            add("/inputs", "4", json!(1)),
            "inputs.4 is not one of the 3 channels",
        ),
        (add("/inputs", "0", json!(1)), "inputs.0 is not one of"),
        (add("/inputs", "1", json!(-61)), "inputs.1 must be"),
        (with("/inputs", json!({"1": 1, "01": 1})), "is given twice"),
        (
            add("/channels", "03", channel.clone()),
            "channels.03 is not one of the 2 channels",
        ),
        (add("/channels", "1", channel), "is given twice"),
        (with("/channels/01", json!(1)), "channels.01 is no object"),
        (
            with("/channels/01/follows", json!(1)),
            "channels.01.follows must be true or false",
        ),
        (
            with("/channels/01/gain_db", json!(13)),
            "channels.01.gain_db must be",
        ),
        (
            add("/channels/01", "x", json!(1)),
            "channels.01.x is not known",
        ),
        (add("", "x", json!(1)), "x is not known"),
    ] {
        let e = gains_of(&c, 3, 2).unwrap_err();
        assert!(e.contains(why), "{c}: {e}");
    }
}

#[test]
fn a_sum_on_the_way_back_over_the_range_is_refused_when_it_is_raised() {
    let t = Instant::now();
    let l = live("");
    let new = |one: f64, two: f64| {
        let mut c = asked(3.0, true);
        c["channels"]["01"]["gain_db"] = json!(one);
        c["channels"]["02"]["gain_db"] = json!(two);
        gains_of(&c, 3, 2).unwrap()
    };
    assert_eq!(
        refusal(&l, &new(9.5, 0.0), &names(), t).unwrap(),
        "channels.01.gain_db and the level difference make +12.5 dB: at most +12.0"
    );
    // Exactly the range's top; a channel that does not follow is not summed.
    assert_eq!(refusal(&l, &new(9.0, 12.0), &names(), t), None);
    // Such a sum that runs already (by hand) blocks no other change.
    let l = live("[from_asio.channels]\n1 = 10\n[level_difference]\ndb = 5\ntx = [1]");
    let mut c = settings(&l);
    c["sources"]["player"] = json!(-3.0);
    assert_eq!(refusal(&l, &gains_of(&c, 3, 2).unwrap(), &names(), t), None);
    c["channels"]["01"]["gain_db"] = json!(10.5);
    assert!(refusal(&l, &gains_of(&c, 3, 2).unwrap(), &names(), t).is_some());
}

#[test]
fn a_louder_channel_is_refused_by_its_level_of_the_last_hour() {
    let (mut l, t) = (live(""), Instant::now());
    let new = |db: f64, follows: bool| gains_of(&asked(db, follows), 3, 2).unwrap();
    // Nothing played: no level to judge by.
    assert_eq!(refusal(&l, &new(11.0, true), &names(), t), None);
    play(&mut l, 0.5, t); // -6.02 dBFS
    assert_eq!(
        refusal(&l, &new(11.0, true), &names(), t).unwrap(),
        "channel 01 MAIN L reached -6.0 dBFS in the last hour: a gain of +11.0 dB would cut it by 5.0 dB"
    );
    assert_eq!(refusal(&l, &new(6.0, true), &names(), t), None, "it fits");
    assert_eq!(
        refusal(&l, &new(11.0, false), &names(), t),
        None,
        "a channel that does not follow stays as it is"
    );
    // The other way: a negative difference raises what goes into ASIO, the
    // unpatched input too.
    let why = refusal(&l, &new(-7.0, false), &names(), t).unwrap();
    assert!(why.starts_with("input 01 TO 1 reached -6.0 dBFS"), "{why}");
    assert_eq!(why.matches("input ").count(), 3, "{why}");
    // Forgotten after an hour.
    let later = t + Duration::from_secs(3700);
    l.look_at_levels(later);
    assert_eq!(refusal(&l, &new(11.0, true), &names(), later), None);
}

#[test]
fn a_channel_that_is_cut_already_may_always_be_lowered() {
    let mut l = live("[from_asio.channels]\n1 = 12\n2 = 12");
    let t = Instant::now();
    play(&mut l, 1.0, t);
    let mut c = asked(0.0, false);
    c["channels"]["01"]["gain_db"] = json!(6.0);
    c["channels"]["02"]["gain_db"] = json!(12.0);
    let new = gains_of(&c, 3, 2).unwrap();
    assert_eq!(refusal(&l, &new, &names(), t), None);
}

fn tempdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dasio-rig-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir); // left by a killed run
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The run loop's part: reads the gains file and refreshes until `stop`.
fn run_loop(live: Arc<Mutex<Live>>, path: PathBuf, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        {
            let mut l = live.lock().unwrap();
            let sources = l.patched().to_vec();
            l.file_read(std::fs::read_to_string(&path));
            l.refresh(&sources, Instant::now());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `apply` with a guard of its own.
fn put(l: &Mutex<Live>, path: &Path, c: &Value, within: Duration) -> Result<Value, String> {
    apply(l, &Mutex::new(()), path, c, &names(), within)
}

const LONG: Duration = Duration::from_secs(10);

#[test]
fn a_write_answers_with_what_the_running_bridge_took() {
    let dir = tempdir("apply");
    let path = dir.join(gains::FILE);
    let l = Arc::new(Mutex::new(live("")));
    let table = l.lock().unwrap().from_asio();
    let stop = Arc::new(AtomicBool::new(false));
    let t = {
        let (l, path, stop) = (Arc::clone(&l), path.clone(), Arc::clone(&stop));
        std::thread::spawn(move || run_loop(l, path, stop))
    };
    let got = put(&l, &path, &asked(-2.5, true), LONG).unwrap();
    assert_eq!(got["level_difference_db"], json!(-2.5));
    assert_eq!(got["channels"]["01"]["follows"], json!(true));
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(parse(&text, 3, 2).unwrap(), *l.lock().unwrap().gains());
    assert_eq!(l.lock().unwrap().shown().from_asio, [-2.5, 0.0]);
    let mut out = vec![0.0; 2];
    Gained::new(Tone(1.0), table, 48_000).process(&mut Block::new(1, &[], &mut out));
    assert!((out[0] - gains::factor(-2.5)).abs() < 1e-12, "{out:?}");
    // Refused: the file and the gains stay.
    play(&mut l.lock().unwrap(), 1.0, Instant::now());
    let e = put(&l, &path, &asked(3.0, true), LONG).unwrap_err();
    assert!(e.contains("MAIN L reached 0.0 dBFS"), "{e}");
    assert_eq!(
        put(&l, &path, &json!({}), LONG).unwrap_err(),
        "version is missing"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    stop.store(true, Ordering::Relaxed);
    t.join().unwrap();
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
    assert_eq!(left.len(), 1, "no new file is left: {left:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_write_the_bridge_does_not_take_is_taken_back() {
    let dir = tempdir("back");
    let path = dir.join(gains::FILE);
    // No file before: none after.
    let l = Mutex::new(live(""));
    let e = put(&l, &path, &asked(3.0, true), Duration::ZERO).unwrap_err();
    assert_eq!(
        e,
        "config: the bridge did not take it within 0 s, nothing changed"
    );
    assert!(!path.exists());
    // The file of before, byte by byte.
    let old = "# by hand\n[to_asio.devices]\nplayer = -11\n";
    std::fs::write(&path, old).unwrap();
    let l = Mutex::new(live(old));
    let mut c = asked(3.0, true);
    c["sources"]["player"] = json!(-10.0);
    let e = put(&l, &path, &c, Duration::ZERO).unwrap_err();
    assert!(e.ends_with("nothing changed"), "{e}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
    // Somebody else's change in the meantime stays, also a deleted file.
    take_back(&path, "ours", Some(b"before")).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
    take_back(&dir.join("gone"), "ours", Some(b"before")).unwrap();
    assert!(!dir.join("gone").exists());
    // A file no text editor of ours wrote comes back byte by byte too.
    let wide = [0xff, 0xfe, b'#', 0];
    std::fs::write(&path, wide).unwrap();
    let l = Mutex::new(live(""));
    for _ in 0..2 {
        let read = std::fs::read_to_string(&path);
        l.lock().unwrap().file_read(read);
    }
    l.lock()
        .unwrap()
        .refresh(&[None, None, None], Instant::now());
    put(&l, &path, &asked(3.0, true), Duration::ZERO).unwrap_err();
    assert_eq!(std::fs::read(&path).unwrap(), wide);
    // One that does not read is no missing file: said, and left alone.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let e = put(&l, &path, &asked(3.0, true), Duration::ZERO).unwrap_err();
    assert!(e.starts_with("gains.toml could not be read: "), "{e}");
    assert!(take_back(&path, "ours", None).is_err());
    assert!(path.is_dir());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_write_at_the_stop_never_plays_at_the_next_start() {
    let dir = tempdir("stop");
    let path = dir.join(gains::FILE);
    let l = Arc::new(Mutex::new(live("")));
    // The run loop ends while the write waits.
    let ends = {
        let (l, path) = (Arc::clone(&l), path.clone());
        std::thread::spawn(move || {
            let end = Instant::now() + LONG;
            while !path.exists() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(1));
            }
            l.lock().unwrap().close();
        })
    };
    let t = Instant::now();
    let e = put(&l, &path, &asked(3.0, true), LONG).unwrap_err();
    assert_eq!(e, "config: dasio is stopping, nothing changed");
    assert!(t.elapsed() < LONG / 2, "at once");
    assert!(!path.exists());
    ends.join().unwrap();
    // One that comes after it writes nothing.
    let e = put(&l, &path, &asked(3.0, true), LONG).unwrap_err();
    assert_eq!(e, "config: dasio is stopping, nothing changed");
    assert!(!path.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_config_that_runs_already_is_not_written() {
    let dir = tempdir("same");
    let path = dir.join(gains::FILE);
    let hand = "# why: the desk is hot\n[to_asio.devices]\nplayer = -11\n";
    std::fs::write(&path, hand).unwrap();
    let l = Mutex::new(live(hand));
    let c = settings(&l.lock().unwrap());
    assert_eq!(put(&l, &path, &c, Duration::ZERO), Ok(c));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), hand);
    // So the next change comes through at once (here nobody takes it).
    let e = put(&l, &path, &json!({}), LONG).unwrap_err();
    assert_eq!(e, "version is missing");
    // Over a file that is broken the same config is written.
    std::fs::write(&path, "x").unwrap();
    for _ in 0..2 {
        l.lock().unwrap().file_read(Ok("x".into()));
    }
    let sources = l.lock().unwrap().patched().to_vec();
    l.lock().unwrap().refresh(&sources, Instant::now());
    let c = settings(&l.lock().unwrap());
    let e = put(&l, &path, &c, Duration::ZERO).unwrap_err();
    assert!(e.contains("did not take it within 0 s"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_write_waits_for_no_other_and_overwrites_no_fresh_hand_edit() {
    let dir = tempdir("one");
    let path = dir.join(gains::FILE);
    let l = Mutex::new(live(""));
    let one = Mutex::new(());
    let c = asked(3.0, true);
    let held = one.lock().unwrap();
    let e = apply(&l, &one, &path, &c, &names(), LONG).unwrap_err();
    assert!(e.contains("another change is just being taken"), "{e}");
    drop(held);
    // By hand, not taken by the bridge yet.
    let hand = "[to_asio.devices]\nplayer = -20\n";
    std::fs::write(&path, hand).unwrap();
    let e = apply(&l, &one, &path, &c, &names(), LONG).unwrap_err();
    assert!(e.contains("was just changed"), "{e}");
    l.lock().unwrap().file_read(Ok(hand.into()));
    let e = apply(&l, &one, &path, &c, &names(), LONG).unwrap_err();
    assert!(e.contains("was just changed"), "one read only: {e}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), hand);
    // The write's own error, with nothing left behind.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(path.with_extension("toml.new")).unwrap();
    let l = Mutex::new(live(""));
    let e = put(&l, &path, &c, LONG).unwrap_err();
    assert!(e.starts_with("gains.toml could not be written: "), "{e}");
    assert!(!path.exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_gain_that_runs_never_ends_by_being_left_out() {
    let g = parse(
        "[to_asio.devices]\nPlayer = -11\nold = 0\n[to_asio.channels]\n2 = 0\n3 = -1",
        3,
        2,
    )
    .unwrap();
    let with = |sources: Value, inputs: Value| {
        let mut c = asked(0.0, false);
        (c["sources"], c["inputs"]) = (sources, inputs);
        left_out(&g, &c)
    };
    assert_eq!(
        with(json!({}), json!({"3": 0})).unwrap(),
        "sources.Player is missing, its gain of -11.0 dB runs: 0 ends it, leaving it out does not"
    );
    assert_eq!(
        with(json!({"player": 0}), json!({"02": 1})).unwrap(),
        "inputs.03 is missing, its gain of -1.0 dB runs: 0 ends it, leaving it out does not"
    );
    assert_eq!(with(json!({"PLAYER": 0}), json!({"03": 0})), None);
    // And the write asks it, before anything is written.
    let dir = tempdir("left-out");
    let path = dir.join(gains::FILE);
    let text = "[to_asio.devices]\nplayer = -11";
    std::fs::write(&path, text).unwrap();
    let mut c = asked(0.0, false);
    c["sources"] = json!({});
    let e = put(&Mutex::new(live(text)), &path, &c, LONG).unwrap_err();
    assert!(e.starts_with("sources.player is missing"), "{e}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_input_is_judged_by_its_last_source_while_it_has_none() {
    let mut l = live("[to_asio.devices]\nplayer = -20\n[level_difference]\ndb = -6");
    let t = Instant::now();
    play(&mut l, 1.0, t);
    l.refresh(&[None, None, None], t);
    // The config as it runs is no change.
    let as_it_runs = gains_of(&settings(&l), 3, 2).unwrap();
    assert_eq!(refusal(&l, &as_it_runs, &names(), t), None);
    // A gain that counts again once the device is patched back is refused now.
    let mut c = settings(&l);
    c["sources"]["player"] = json!(5.0);
    let why = refusal(&l, &gains_of(&c, 3, 2).unwrap(), &names(), t).unwrap();
    assert!(
        why.starts_with("input 01 TO 1 reached 0.0 dBFS") && why.contains("+11.0 dB"),
        "{why}"
    );
}

#[test]
fn a_sum_into_asio_over_the_range_is_refused_when_it_is_raised() {
    let t = Instant::now();
    let l = live("");
    let new = |difference: f64, player: f64| {
        let mut c = asked(difference, false);
        c["sources"]["player"] = json!(player);
        gains_of(&c, 3, 2).unwrap()
    };
    assert_eq!(
        refusal(&l, &new(-24.0, 6.0), &names(), t).unwrap(),
        "input 01 TO 1: its gains and the level difference make +30.0 dB: at most +12.0"
    );
    // Exactly the top; and an input nobody ever fed does not count.
    assert_eq!(refusal(&l, &new(-6.0, 6.0), &names(), t), None);
    assert_eq!(refusal(&l, &new(-24.0, -20.0), &names(), t), None);
    // Such a sum that runs already (by hand) may stay and may go down.
    let l = live("[to_asio.devices]\nplayer = 10\n[to_asio.channels]\n1 = 10");
    let mut c = settings(&l);
    assert_eq!(refusal(&l, &gains_of(&c, 3, 2).unwrap(), &names(), t), None);
    c["inputs"]["01"] = json!(11.0);
    assert!(refusal(&l, &gains_of(&c, 3, 2).unwrap(), &names(), t).is_some());
}

#[test]
fn full_scale_itself_is_no_cut_for_the_refusal_either() {
    let mut l = live("[from_asio.channels]\n1 = -6");
    let t = Instant::now();
    // The most negative integer sample is a hair above full scale.
    play(&mut l, 1.0 + 1.0 / 8_388_607.0, t);
    let new = |db: f64| {
        let mut c = asked(0.0, false);
        c["channels"]["01"]["gain_db"] = json!(db);
        gains_of(&c, 3, 2).unwrap()
    };
    assert_eq!(refusal(&l, &new(0.0), &names(), t), None);
    assert!(refusal(&l, &new(0.5), &names(), t).is_some());
}

#[test]
fn the_schema_has_a_field_for_everything_the_settings_have() {
    let l = live("[to_asio.channels]\n3 = -1");
    let (s, c) = (schema(&l, &names()), settings(&l));
    let keys = |v: &Value| -> Vec<String> { v.as_object().unwrap().keys().cloned().collect() };
    assert_eq!(keys(&s["properties"]), keys(&c));
    assert_eq!(
        keys(&s["properties"]["channels"]["properties"]),
        keys(&c["channels"])
    );
    let one = &s["properties"]["channels"]["properties"]["01"];
    assert_eq!(one["title"], "01 MAIN L");
    assert_eq!(keys(&one["properties"]), keys(&c["channels"]["01"]));
    assert_eq!(s["properties"]["level_difference_db"]["unit"], "dB");
    assert_eq!(
        s["properties"]["sources"]["additionalProperties"]["maximum"],
        MAX_DB
    );
    // A form draws the fields in this order (dcontroller): the one number
    // for both directions before the sources and the 16 channels.
    let order = [
        "level_difference_db",
        "sources",
        "inputs",
        "channels",
        "version",
    ];
    assert_eq!(keys(&s["properties"]), order);
    assert_eq!(keys(&one["properties"]), ["gain_db", "follows"]);
    let text = s["properties"].to_string();
    let at = |field: &str| text.find(&format!("\"{field}\":{{")).unwrap();
    assert!(order.windows(2).all(|w| at(w[0]) < at(w[1])), "{text}");
    // Without the names the numbers stand alone.
    let s = schema(&l, &Names::default());
    assert_eq!(
        s["properties"]["channels"]["properties"]["02"]["title"],
        "02"
    );
}

#[test]
fn the_status_has_each_channel_s_gain_and_level_and_judges_itself() {
    let mut l = live("[to_asio.devices]\nplayer = -20");
    let t = Instant::now();
    let s = Value::Object(status(&l, &names(), "Desk ASIO", None, t));
    assert_eq!(s["health"], "ok");
    assert_eq!(s["problems"], json!([]));
    assert_eq!(
        (&s["state"], &s["driver"]),
        (&json!("on"), &json!("Desk ASIO"))
    );
    assert_eq!(
        s["outputs"][1],
        json!({"channel": 2, "label": "MAIN R", "gain_db": 0.0, "level_dbfs": null, "peak_dbfs": null, "cut": false})
    );
    play(&mut l, 0.5, t);
    let s = Value::Object(status(&l, &names(), "Desk ASIO", None, t));
    // Only the inputs somebody feeds, at the level behind the gain.
    assert_eq!(s["inputs"].as_array().unwrap().len(), 2);
    assert_eq!(
        s["inputs"][0],
        json!({"channel": 1, "label": "TO 1", "source": "player", "gain_db": -20.0, "level_dbfs": -26.0, "peak_dbfs": -26.0, "cut": false})
    );
    assert_eq!(s["outputs"][0]["level_dbfs"], json!(-6.0));
    play(&mut l, 1.5, t);
    let s = Value::Object(status(&l, &names(), "Desk ASIO", None, t));
    assert_eq!(s["health"], "warn");
    assert_eq!(
        s["problems"][0],
        "channel 01 MAIN L is cut at full scale (gain +0.0 dB)"
    );
    assert_eq!(s["outputs"][0]["cut"], json!(true));
    let s = Value::Object(status(&l, &names(), "Desk ASIO", Some("reset"), t));
    assert_eq!(s["health"], "bad");
    assert_eq!(
        s["problems"][0],
        "the ASIO driver Desk ASIO does not run: reset"
    );
}

#[test]
fn a_file_that_is_not_used_and_an_unpatched_device_are_problems() {
    let mut l = live("[to_asio.devices]\ngone = -3");
    let t = Instant::now();
    for _ in 0..2 {
        l.file_read(Ok("x = 1".into()));
    }
    l.refresh(&[None, None, None], t);
    let s = Value::Object(status(&l, &names(), "d", None, t));
    assert_eq!(s["health"], "warn");
    let p = s["problems"].to_string();
    assert!(
        p.contains("the gains file is not used: gains.toml: "),
        "{p}"
    );
    assert!(p.contains("patched to no channel (gone -3.0 dB"), "{p}");
    assert_eq!(s["inputs"], json!([]));
}
