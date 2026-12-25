use std::f64::consts::TAU;

use dstack_audio_io::Block;

use super::*;
use crate::miss_watch::{Config, Setup, Watch};

const RATE: u32 = 96_000;
const BLOCK: usize = 128;
/// One 24-bit step.
const STEP: f64 = 1.0 / 8_388_608.0;
/// The clean residuals after a splice before the tone check ends the click
/// (16), with the first broken ones before them: the splice at sample `n` is
/// seen with sample `n + SEEN`.
const SEEN: u64 = 17;

/// Sample `i` of master's pilot, 440 Hz at -70 dBFS, in 24-bit steps.
fn pilot(i: usize) -> i32 {
    let a = 10f64.powf(-70.0 / 20.0);
    (a * (TAU * 440.0 / f64::from(RATE) * i as f64 + 0.3).sin() / STEP).round() as i32
}

/// `n` samples of the pilot with `skip` samples of it left out at `at`.
fn skipped(n: usize, at: usize, skip: usize) -> Vec<i32> {
    (0..n)
        .map(|i| pilot(if i >= at { i + skip } else { i }))
        .collect()
}

fn setup() -> Setup {
    Setup::new(Config {
        name: "master".into(),
        block: BLOCK,
        rx: vec![],
        tone: vec![(0, "pilot".into())],
        program: vec![],
    })
}

/// Feeds `s`, whose first sample is at media position `from`.
fn feed(w: &mut Watch, s: &[i32], from: u64) {
    let mut out = [0.0; BLOCK];
    for (b, part) in s.chunks(BLOCK).enumerate() {
        let input: Vec<f64> = part.iter().map(|&x| f64::from(x) * STEP).collect();
        let at = from + (b * BLOCK) as u64;
        w.check_block(&Block::new(part.len(), &input, &mut out[..part.len()]).at(at));
    }
}

#[test]
fn a_skipped_host_block_leaves_its_samples() {
    let set = setup();
    let mut w = set.watch(RATE);
    let s = skipped(40_000, 20_000, BLOCK);
    let end = 20_000 + SEEN as usize + AFTER + 1;
    feed(&mut w, &s[..end - 1], 0);
    assert_eq!(set.tones.clip(0).take(), None, "it still records");
    // The last sample comes alone, at its own position.
    feed(&mut w, &s[end - 1..end], end as u64 - 1);
    let c = set.tones.clip(0).take().expect("closed");
    assert_eq!(c.splice, 20_000);
    assert_eq!(c.first, (end - LEN) as u64);
    assert_eq!(c.samples, s[end - LEN..end]);
    assert_eq!(set.tones.clip(0).take(), None, "taken once");
}

#[test]
fn a_closed_clip_stands_still_until_it_is_taken() {
    let set = setup();
    let mut w = set.watch(RATE);
    // Two splices, the second long after the first clip closed.
    let mut s = skipped(60_000, 10_000, BLOCK);
    let second = skipped(60_000, 40_000, BLOCK);
    s[40_000..].copy_from_slice(&second[40_000..]);
    s[30_000..40_000].copy_from_slice(&second[30_000..40_000]);
    feed(&mut w, &s, 0);
    let c = set.tones.clip(0).take().expect("closed");
    assert_eq!(c.splice, 10_000);
    let first = c.first as usize;
    assert_eq!(c.samples, s[first..first + LEN]);
    // After it was taken the next splice, where the next samples join, has a
    // clip of its own with only the samples since.
    let next = skipped(20_000, 0, 0);
    feed(&mut w, &next, 60_000);
    let c = set.tones.clip(0).take().expect("closed again");
    assert_eq!((c.splice, c.first), (60_000, 60_000));
    assert_eq!(c.samples, next[..SEEN as usize + AFTER + 1]);
}

#[test]
fn the_samples_before_a_jump_do_not_count() {
    // The recorder alone, so that a splice can come right after the start.
    let clip = Clip::default();
    let mut r = Recorder::default();
    for at in 0..100 {
        r.feed(0.5, at, None, &clip);
    }
    r.reset();
    let from = 1_000;
    let end = from + 1 + AFTER as u64;
    for at in from..end {
        r.feed(
            f64::from(at as u32) * STEP,
            at,
            (at == from).then_some(from),
            &clip,
        );
    }
    let c = clip.take().expect("closed");
    assert_eq!((c.splice, c.first), (from, from));
    assert_eq!(c.samples, (from as i32..end as i32).collect::<Vec<_>>());
}

#[test]
fn a_reset_drops_a_splice_half_recorded() {
    let clip = Clip::default();
    let mut r = Recorder::default();
    r.feed(0.0, 0, Some(0), &clip);
    r.reset();
    for at in 1..20_000 {
        r.feed(0.0, at, None, &clip);
    }
    assert_eq!(clip.take(), None);
}

#[test]
fn a_jump_of_the_media_position_drops_a_clip_half_recorded() {
    let set = setup();
    let mut w = set.watch(RATE);
    let s = skipped(12_000, 5_000, BLOCK);
    // The splice is seen, its clip not full yet.
    feed(&mut w, &s[..8_192], 1_000_000);
    // Back to a small position: neither the old splice nor its samples count.
    feed(&mut w, &skipped(12_000, 0, 0), 128);
    assert_eq!(set.tones.clip(0).take(), None);
    // The next splice's clip is of the samples after the jump alone.
    feed(&mut w, &s, 200_000);
    let c = set.tones.clip(0).take().expect("closed");
    let end = 5_000 + SEEN as usize + AFTER + 1;
    assert_eq!((c.splice, c.first), (205_000, (200_000 + end - LEN) as u64));
    assert_eq!(c.samples, s[end - LEN..end]);
}

#[test]
fn a_discontinuity_drops_a_clip_half_recorded() {
    let set = setup();
    let mut w = set.watch(RATE);
    let s = skipped(20_000, 5_000, BLOCK);
    feed(&mut w, &s[..8_192], 0);
    w.forget();
    // The tone goes on at the next position: no jump, only the forget.
    feed(&mut w, &s[8_192..], 8_192);
    assert_eq!(set.tones.clip(0).take(), None);
}

#[test]
fn a_second_splice_within_the_clip_is_part_of_it() {
    let clip = Clip::default();
    let mut r = Recorder::default();
    for at in 0..20_000u64 {
        let splice = (at == 9_000 || at == 12_000).then(|| at - 17);
        r.feed(0.0, at, splice, &clip);
    }
    let c = clip.take().expect("closed");
    assert_eq!(c.splice, 8_983);
    assert_eq!(c.first + LEN as u64, 9_000 + AFTER as u64 + 1);
}

#[test]
fn lost_packets_leave_no_clip() {
    let set = setup();
    let mut w = set.watch(RATE);
    // Two packets of 16 samples lost: zeros, the tone's phase kept.
    let mut s = skipped(40_000, 0, 0);
    s[20_000..20_032].fill(0);
    feed(&mut w, &s, 0);
    let (mut tail, mut breaks) = (0, Vec::new());
    set.tones.events.drain(&mut tail, &mut breaks);
    assert_eq!(breaks.len(), 1, "the tone broke: {breaks:?}");
    assert_eq!(set.tones.clip(0).take(), None);
}

#[test]
fn the_file_says_what_it_is() {
    let clip = Taken {
        splice: 12,
        first: 10,
        samples: vec![-3, 0, 2_652],
    };
    assert_eq!(
        text(&clip, "master", "PILOT L", 96_000),
        "# watch=master channel=PILOT L rate=96000 splice=12 first=10 (24-bit steps, one sample \
         a line)\n-3\n0\n2652\n"
    );
}

/// An empty instance folder of the test `name`, and the names in its clips'
/// folder.
fn folder(name: &str) -> (PathBuf, impl Fn() -> Vec<String>) {
    let dir = std::env::temp_dir().join(format!("dasio-clip-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let clips = dir.join(DIR);
    let names = move || {
        let mut n: Vec<String> = std::fs::read_dir(&clips)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        n.sort();
        n
    };
    (dir, names)
}

#[test]
fn a_full_folder_gives_up_its_oldest_file() {
    let (dir, names) = folder("oldest");
    // Written newest first: the name says the age, not the order.
    let first = 1_798_000_000_000;
    for i in (0..MAX_FILES as u128).rev() {
        let path = save(&dir, first + i, 1, "x\n").unwrap().expect("room");
        assert_eq!(path, dir.join(DIR).join(format!("{}-1.txt", first + i)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x\n");
    }
    // What the watch did not write neither counts nor goes.
    std::fs::write(dir.join(DIR).join("17-notes.txt"), "").unwrap();
    std::fs::write(dir.join(DIR).join("17-1.csv"), "").unwrap();
    let now = first + KEEP_MS;
    let path = save(&dir, now, 0, "new\n")
        .unwrap()
        .expect("the oldest went");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "new\n");
    let left = names();
    assert_eq!(left.len(), MAX_FILES + 2);
    assert!(!left.contains(&format!("{first}-1.txt")));
    for kept in [
        format!("{}-1.txt", first + 1),
        "17-notes.txt".into(),
        "17-1.csv".into(),
    ] {
        assert!(left.contains(&kept), "{kept} is gone");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_storm_of_breaks_fills_the_folder_once_an_hour() {
    let (dir, names) = folder("storm");
    let first = 1_798_000_000_000;
    for i in 0..MAX_FILES as u128 {
        save(&dir, first + i, 0, "x\n").unwrap().expect("room");
    }
    let before = names();
    // The oldest is a millisecond short of an hour.
    assert_eq!(save(&dir, first + KEEP_MS - 1, 0, "x\n").unwrap(), None);
    // A clock set back does not make it old.
    assert_eq!(save(&dir, first - 1, 0, "x\n").unwrap(), None);
    assert_eq!(names(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}
