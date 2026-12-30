//! The start-up window in the status (dasio#28, owner 23.11.2026): the
//! counts shown are the start-up's while it is on, the running ones after
//! it, with the start-up window's own beside them. Its keys come last in
//! the JSON object, so no older key run is split.

use super::*;

fn in_window<const N: usize>() -> Part<N> {
    Part {
        in_window: true,
        startup: [0; N],
    }
}

#[test]
fn a_daw_instance_in_its_start_up_window_says_so() {
    let f = Facts {
        startup: in_window(),
        ..master()
    };
    assert_eq!(
        line(&f),
        "DAW attached · 64 @ 96 kHz · in 1.67 / out 5.67 ms · late 0/min (95 total) · start-up (first 5 min) · kernel TX"
    );
    let j = json(&f);
    assert!(
        j.ends_with("\"ktx_failed\":0,\"phase\":\"start-up\"}"),
        "{j}"
    );
    assert!(
        !j.contains("startup_"),
        "no start-up keys in the window: {j}"
    );
}

#[test]
fn a_daw_instance_after_its_window_shows_the_start_up_counts_beside_the_running_ones() {
    let f = Facts {
        startup: Part {
            in_window: false,
            startup: [12, 0, 2, 0],
        },
        ..master()
    };
    assert_eq!(
        line(&f),
        "DAW attached · 64 @ 96 kHz · in 1.67 / out 5.67 ms · late 0/min (95 total) · at start-up: late 12, stale 2 · kernel TX"
    );
    let j = json(&f);
    assert!(
        j.ends_with(concat!(
            "\"ktx_failed\":0,\"phase\":\"running\",\"startup_late_blocks\":12,",
            "\"startup_driver_missed\":0,\"startup_stale\":2,\"startup_waited\":0}"
        )),
        "{j}"
    );
    assert!(dstack::ctl::app_object(&j).is_some(), "{j}");
    let all = Facts {
        startup: Part {
            in_window: false,
            startup: [1, 2, 3, 4],
        },
        ..master()
    };
    assert!(
        line(&all).contains(" · at start-up: late 1, driver missed 2, stale 3, waited 4 · "),
        "{}",
        line(&all)
    );
}

#[test]
fn a_start_up_window_with_nothing_counted_leaves_the_line_as_it_was() {
    // master() has the default part: after the window, all 0.
    assert!(!line(&master()).contains("start-up"), "{}", line(&master()));
    assert!(
        json(&master()).ends_with(concat!(
            ",\"phase\":\"running\",\"startup_late_blocks\":0,\"startup_driver_missed\":0,",
            "\"startup_stale\":0,\"startup_waited\":0}"
        )),
        "{}",
        json(&master())
    );
}

#[test]
fn a_bridge_in_its_start_up_window_says_so() {
    let f = BridgeFacts {
        startup: in_window(),
        ..bridge_running()
    };
    assert_eq!(
        bridge_line(&f),
        "bridge to \"Test \"ASIO\"\": running 96000 Hz / 256 · underruns to ASIO 2 / from ASIO 5 · resets 1 · start-up (first 5 min) · kernel TX"
    );
    let j = bridge_json(&f);
    assert!(
        j.ends_with("\"ktx_failed\":0,\"phase\":\"start-up\"}"),
        "{j}"
    );
    assert!(!j.contains("startup_"), "{j}");
}

#[test]
fn a_bridge_after_its_window_shows_the_boot_s_underruns_apart() {
    // dsg 23.11.2026: the boot's 67 / 37 underruns, a quiet run since.
    let f = BridgeFacts {
        to_asio_underruns: 0,
        from_asio_underruns: 0,
        resets: 0,
        startup: Part {
            in_window: false,
            startup: [67, 37, 0],
        },
        ..bridge_running()
    };
    assert_eq!(
        bridge_line(&f),
        "bridge to \"Test \"ASIO\"\": running 96000 Hz / 256 · underruns to ASIO 0 / from ASIO 0 · resets 0 · at start-up: underruns to ASIO 67, underruns from ASIO 37 · kernel TX"
    );
    let j = bridge_json(&f);
    assert!(
        j.ends_with(concat!(
            "\"ktx_failed\":0,\"phase\":\"running\",\"startup_to_asio_underruns\":67,",
            "\"startup_from_asio_underruns\":37,\"startup_resets\":0}"
        )),
        "{j}"
    );
    assert!(dstack::ctl::app_object(&j).is_some(), "{j}");
    assert_eq!(bridge_state(&f), "ok", "start-up counts never warn");
}

#[test]
fn a_bridge_shows_its_gains_and_a_gains_file_it_cannot_use() {
    // dasio#294: nothing without a gain.
    assert!(!bridge_line(&bridge_running()).contains("gain"));
    assert!(!bridge_json(&bridge_running()).contains("gains_db"));
    let mut f = BridgeFacts {
        gains: crate::gains::Shown {
            text: "player -20.0 dB, TX 1 -6.0 dB".into(),
            to_asio: vec![-20.0, 0.0],
            from_asio: vec![-6.0],
            problem: None,
            unpatched: false,
        },
        ..bridge_running()
    };
    assert!(
        bridge_line(&f).contains(" · gain player -20.0 dB, TX 1 -6.0 dB · "),
        "{}",
        bridge_line(&f)
    );
    let j = bridge_json(&f);
    assert!(
        j.contains("\"to_asio_gains_db\":[-20.0,0.0],\"from_asio_gains_db\":[-6.0],"),
        "{j}"
    );
    assert_eq!(bridge_state(&f), "ok");
    f.gains.problem = Some("gains.toml: broken".into());
    assert!(bridge_line(&f).contains(" · gains file not used (gains.toml: broken)"));
    assert_eq!(bridge_state(&f), "warn");
    f.gains.problem = None;
    f.gains.unpatched = true;
    assert_eq!(bridge_state(&f), "warn");
    f.gains.text = "g".repeat(200);
    assert!(bridge_line(&f).contains(&format!(" · gain {} · ", "g".repeat(200))));
    // One short line each, whatever the file holds.
    f.gains.text = "g".repeat(500);
    f.gains.problem = Some(format!("{}\nthe second line", "p".repeat(300)));
    let l = bridge_line(&f);
    assert!(
        l.contains(&format!(" · gain {}… · gains file", "g".repeat(200))),
        "{l}"
    );
    assert!(l.contains(&format!("({}…)", "p".repeat(200))), "{l}");
}

#[test]
fn the_bridge_instance_plays_both_directions_at_their_gains() {
    // dasio#294: without these the bridge would run at unity, every other
    // test green.
    let src = include_str!("../../run_bridge.rs").replace("\r\n", "\n");
    let at = |what: &str| {
        assert_eq!(src.matches(what).count(), 1, "{what}: once");
        src.find(what).unwrap()
    };
    let start = at("Mutex::new(start_gains(");
    let tx = at("let from_gain = lock(&levels).from_asio();");
    let pull = at("engine_tx, timing, &cfg, from_gain)");
    let rx = at("        lock(&levels).to_asio(),\n        Arc::clone(&runner_stop),");
    assert!(start < tx && tx < pull && pull < rx, "before both users");
    at("Box::new(Gained::new(from, gain, cfg.sample_rate)),");
    at("let side = Gained::new(side, Arc::clone(&gain), opened.rate as u32);");
    let pass = at("        follow_gains(&levels, read, &sources(&media), now);");
    assert!(at("let why = loop {") < pass && pass < at("runner_stop.store(true"));
    // dasio#392: without the look no channel has a level, and the rig
    // service would refuse nothing; without the start there is none.
    let look = at(
        "        follow_gains(&levels, read, &sources(&media), now);\n        lock(&levels).look_at_levels(now);\n",
    );
    assert_eq!(look, pass);
    assert!(at("match rig::windows::start(at.dir, api) {") < at("let why = loop {"));
    // A write that waits at the stop is taken back before the process ends.
    let close = at("    lock(&levels).close();\n    drop(lock(&one_write));\n");
    assert!(pass < close && close < at("runner_stop.store(true"));
}
