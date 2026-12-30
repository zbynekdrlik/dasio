use super::*;

const S: Duration = Duration::from_secs(1);

fn near(got: Option<f64>, want: f64) -> bool {
    got.is_some_and(|g| (g - want).abs() < 1e-6)
}

#[test]
fn a_peak_is_the_largest_magnitude_and_silence_has_no_level() {
    assert_eq!(peak(&[0.1, -0.5, 0.3]), 0.5);
    assert_eq!(peak(&[f64::NAN, 0.25]), 0.25);
    assert_eq!(peak(&[]), 0.0);
    assert!(near(dbfs(1.0), 0.0) && near(dbfs(0.1), -20.0));
    assert_eq!(dbfs(0.0), None);
    assert_eq!(dbfs(1e-6), None);
    assert!(near(dbfs(1e-5), -100.0));
}

#[test]
fn the_meter_keeps_the_highest_block_until_it_is_taken() {
    let m = Meter::new(2);
    m.note(0, 0.5, 0.25);
    m.note(0, 0.2, 0.9);
    // A channel it does not hold is left alone.
    m.note(2, 1.0, 1.0);
    assert_eq!(m.take(0), (0.5, 0.9));
    assert_eq!(m.take(0), (0.0, 0.0), "taken");
    assert_eq!(m.take(1), (0.0, 0.0));
    assert_eq!(m.take(2), (0.0, 0.0));
}

#[test]
fn the_level_now_falls_after_a_second_and_the_top_stays() {
    let (m, t) = (Meter::new(1), Instant::now());
    let mut l = Levels::new(1, t);
    assert_eq!(l.view(0, t), View::default());
    m.note(0, 1.0, 0.1);
    l.look(&m, t);
    m.note(0, 0.1, 0.01);
    l.look(&m, t + S / 2);
    assert!(near(l.view(0, t).now, -20.0), "the same second");
    l.look(&m, t + S);
    assert!(near(l.view(0, t + S).now, -20.0), "the second before");
    m.note(0, 0.1, 0.01);
    l.look(&m, t + 2 * S);
    assert!(near(l.view(0, t + 2 * S).now, -40.0));
    l.look(&m, t + 9 * S);
    let v = l.view(0, t + 9 * S);
    assert_eq!(v.now, None);
    assert!(near(v.top, -20.0) && near(v.hour_before, 0.0), "{v:?}");
    assert_eq!(l.view(1, t), View::default(), "no such channel");
}

#[test]
fn the_level_before_the_gain_is_forgotten_after_an_hour() {
    let (m, t) = (Meter::new(1), Instant::now());
    let mut l = Levels::new(1, t);
    m.note(0, 0.1, 0.1);
    l.look(&m, t);
    let before = |l: &Levels| l.view(0, t).hour_before;
    // A quieter minute later: the louder one counts for its hour.
    m.note(0, 0.01, 0.01);
    l.look(&m, t + 60 * S);
    l.look(&m, t + (3600 - 1) * S);
    assert!(near(before(&l), -20.0));
    l.look(&m, t + 3600 * S);
    assert!(near(before(&l), -40.0));
    l.look(&m, t + 3660 * S);
    assert_eq!(before(&l), None);
    // A long gap between two looks clears every minute, once.
    m.note(0, 0.1, 0.1);
    l.look(&m, t + 3700 * S);
    l.look(&m, t + 90_000 * S);
    assert_eq!(before(&l), None);
}

#[test]
fn only_a_sample_over_full_scale_is_a_cut_and_it_shows_for_a_while() {
    assert!(!is_cut(FULL) && is_cut(FULL + 1e-9));
    let (m, t) = (Meter::new(1), Instant::now());
    let mut l = Levels::new(1, t);
    // The most negative integer sample.
    m.note(0, 1.0, 1.0 + 1.0 / 8_388_607.0);
    l.look(&m, t);
    assert!(!l.view(0, t).cut);
    m.note(0, 1.0, 1.001);
    l.look(&m, t);
    assert!(l.view(0, t).cut);
    assert!(l.view(0, t + CUT_SHOWN - S).cut);
    assert!(!l.view(0, t + CUT_SHOWN).cut);
}
