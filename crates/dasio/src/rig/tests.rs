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
        (
            with("/channels/01/gain_db", json!(9.5)),
            "channels.01.gain_db and the level difference make +12.5 dB: at most +12.0",
        ),
    ] {
        let e = gains_of(&c, 3, 2).unwrap_err();
        assert!(e.contains(why), "{c}: {e}");
    }
    // Exactly the range's top; and a channel that does not follow is not summed.
    assert!(gains_of(&with("/channels/01/gain_db", json!(9)), 3, 2).is_ok());
    assert!(gains_of(&with("/channels/02/gain_db", json!(12)), 3, 2).is_ok());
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

#[test]
fn a_write_answers_with_what_the_running_bridge_took() {
    let dir = tempdir("apply");
    let path = dir.join(gains::FILE);
    let l = Arc::new(Mutex::new(live("")));
    let table = l.lock().unwrap().from_asio();
    // Nobody reads the file: said, never answered as if it ran.
    let e = apply(&l, &path, &asked(3.0, true), &names(), Duration::ZERO).unwrap_err();
    assert!(e.contains("did not take it within 0 s"), "{e}");
    let stop = Arc::new(AtomicBool::new(false));
    let t = {
        let (l, path, stop) = (Arc::clone(&l), path.clone(), Arc::clone(&stop));
        std::thread::spawn(move || run_loop(l, path, stop))
    };
    let within = Duration::from_secs(20);
    let got = apply(&l, &path, &asked(-2.5, true), &names(), within).unwrap();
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
    let e = apply(&l, &path, &asked(3.0, true), &names(), within).unwrap_err();
    assert!(e.contains("MAIN L reached 0.0 dBFS"), "{e}");
    let e = apply(&l, &path, &json!({}), &names(), within).unwrap_err();
    assert_eq!(e, "version is missing");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    stop.store(true, Ordering::Relaxed);
    t.join().unwrap();
    // A folder that is gone: the write's own error.
    std::fs::remove_dir_all(&dir).unwrap();
    let e = apply(&l, &path, &asked(-2.5, false), &names(), within).unwrap_err();
    assert!(e.starts_with("gains.toml could not be written: "), "{e}");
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
