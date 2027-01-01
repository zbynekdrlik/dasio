use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A fresh folder under the system's temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "dasio-publish-{}-{}-{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A DAW device with `rx` RX and `tx` TX channels at `rate` Hz, block
/// `block` (no site value).
fn device(rx: usize, tx: usize, block: u32, rate: u32) -> String {
    let names = |p: &str, n: usize| {
        (1..=n)
            .map(|k| format!("\"{p} {k}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "name = \"test-daw\"\nmanufacturer = \"iemmixer\"\nmodel = \"iem-dante\"\n\
         sample_rate = {rate}\nencoding = 24\nlatency_ns = 1000000\nblock = {block}\nwork_margin = 256\n\
         state_file = \"/var/lib/iem-dante/state.toml\"\nrx = [{}]\ntx = [{}]\n",
        names("RX", rx),
        names("TX", tx)
    )
}

fn bridge(rx: usize, tx: usize) -> String {
    let list = |n: usize| {
        (1..=n)
            .map(|k| k.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "{}\n[bridge]\ndriver = \"Test ASIO\"\nto_asio = [{}]\nfrom_asio = [{}]\n",
        device(rx, tx, 64, 96_000),
        list(rx),
        list(tx)
    )
}

fn want(rx: u32, tx: u32, block: u32) -> ShapeRecord {
    ShapeRecord::new(Shape::new(rx, tx, block).unwrap(), 96_000).unwrap()
}

#[test]
fn a_daw_device_s_record_is_its_configured_shape() {
    // mbc's shape: 54 in, 32 out, block 256 at 96 kHz.
    let p = plan(&device(54, 32, 256, 96_000));
    assert_eq!(p, Plan::Record(want(54, 32, 256)));
    // The channels and the block come from the config, not a default.
    assert_eq!(
        plan(&device(2, 3, 64, 96_000)),
        Plan::Record(want(2, 3, 64))
    );
    assert_eq!(
        plan(&device(8, 8, 32, 48_000)),
        Plan::Record(ShapeRecord::new(Shape::new(8, 8, 32).unwrap(), 48_000).unwrap())
    );
}

#[test]
fn a_device_the_driver_cannot_carry_has_no_record() {
    // A rate no app may open the instance at.
    match plan(&device(2, 2, 64, 88_200)) {
        Plan::NoRecord(why) => assert!(why.contains("88200 Hz"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_bridge_has_no_driver_and_keeps_the_boot_wait() {
    let p = plan(&bridge(2, 2));
    assert_eq!(p, Plan::NoDriver);
    assert!(p.waits_for_calm());
}

#[test]
fn an_instance_for_the_pc_only_has_no_device_and_no_boot_wait() {
    let text = format!("pc_only = true\n{}", device(54, 32, 256, 96_000));
    let p = plan(&text);
    assert_eq!(p, Plan::NoDevice);
    assert!(!p.waits_for_calm(), "nothing of it needs a calm Windows");
    // The record of the device it was before goes.
    let s = Scratch::new("pc-only");
    publish(&s.0, &plan(&device(54, 32, 256, 96_000)));
    let done = publish(&s.0, &p);
    assert_eq!(done, Done::Removed);
    assert!(record::read(&s.0).is_err());
    let said = line(1, &s.0, &p, &done).unwrap();
    assert!(!said.warn, "{}", said.text);
    assert!(said.text.contains("keeps the PC only"), "{}", said.text);
    let bridge = line(1, &s.0, &plan(&bridge(2, 2)), &done).unwrap();
    assert!(bridge.text.contains("a bridge instance"), "{}", bridge.text);
}

#[test]
fn only_the_bridge_waits_for_a_calm_windows() {
    assert!(!plan(&device(54, 32, 256, 96_000)).waits_for_calm());
    assert!(!plan(&device(2, 2, 64, 88_200)).waits_for_calm());
    assert!(plan(&bridge(2, 2)).waits_for_calm());
    // A config that does not read starts at once and fails with its own
    // error.
    for text in ["not toml at all = =", "", "[bridge]\ndriver = 3\n"] {
        let p = plan(text);
        assert!(matches!(p, Plan::Unreadable(_)), "{text:?}: {p:?}");
        assert!(!p.waits_for_calm(), "{text:?}");
    }
}

#[test]
fn publishing_a_record_writes_it_once_and_replaces_it_when_it_changes() {
    let s = Scratch::new("record");
    let p = plan(&device(54, 32, 256, 96_000));
    assert_eq!(publish(&s.0, &p), Done::Wrote(Written::Created));
    assert_eq!(record::read(&s.0), Ok(want(54, 32, 256)));
    assert_eq!(publish(&s.0, &p), Done::Wrote(Written::Unchanged));
    let q = plan(&device(8, 8, 64, 96_000));
    assert_eq!(publish(&s.0, &q), Done::Wrote(Written::Replaced));
    assert_eq!(record::read(&s.0), Ok(want(8, 8, 64)));
}

#[test]
fn a_reused_instance_number_never_keeps_the_last_one_s_record() {
    let s = Scratch::new("reuse");
    publish(&s.0, &plan(&device(54, 32, 256, 96_000)));
    // The number comes back as a bridge: the DAW record goes.
    assert_eq!(publish(&s.0, &plan(&bridge(2, 2))), Done::Removed);
    assert_eq!(record::read(&s.0), Err(record::RecordError::Missing));
    assert_eq!(publish(&s.0, &plan(&bridge(2, 2))), Done::Left);
    // ... or as a device the driver cannot carry.
    publish(&s.0, &plan(&device(54, 32, 256, 96_000)));
    assert_eq!(
        publish(&s.0, &plan(&device(2, 2, 64, 88_200))),
        Done::Removed
    );
    assert_eq!(record::read(&s.0), Err(record::RecordError::Missing));
}

#[test]
fn a_config_that_does_not_read_leaves_the_last_real_shape() {
    let s = Scratch::new("unreadable");
    publish(&s.0, &plan(&device(54, 32, 256, 96_000)));
    assert_eq!(publish(&s.0, &plan("= broken")), Done::Left);
    assert_eq!(record::read(&s.0), Ok(want(54, 32, 256)));
}

#[test]
fn a_write_that_fails_is_reported_and_stops_nothing() {
    let s = Scratch::new("blocked");
    // The data "folder" is a file: the record cannot be made there.
    let file = s.0.join("instance-1");
    std::fs::write(&file, b"x").unwrap();
    let done = publish(&file, &plan(&device(54, 32, 256, 96_000)));
    assert!(matches!(done, Done::WriteFailed(_)), "{done:?}");
    // The caller still gets its answer: the DAW kind starts at once.
    let published = at(1, &file, Ok(device(54, 32, 256, 96_000)));
    assert!(!published.waits_for_calm());
}

#[test]
fn the_record_is_written_before_at_returns() {
    let s = Scratch::new("at");
    let dir = s.0.join("dasio").join("instance-5");
    let published = at(5, &dir, Ok(device(54, 32, 256, 96_000)));
    assert_eq!(record::read(&dir), Ok(want(54, 32, 256)));
    assert!(!published.waits_for_calm());
    // A bridge keeps the wait and has no record.
    let other = s.0.join("instance-6");
    let published = at(6, &other, Ok(bridge(2, 2)));
    assert!(published.waits_for_calm());
    assert_eq!(record::read(&other), Err(record::RecordError::Missing));
    // A config file that could not be read starts at once.
    let unread = at(7, &s.0.join("instance-7"), Err("gone".into()));
    assert!(!unread.waits_for_calm());
}

#[test]
fn the_log_says_what_happened_and_how_loudly() {
    let dir = Path::new("D");
    let rec = plan(&device(54, 32, 256, 96_000));
    let l = line(3, dir, &rec, &Done::Wrote(Written::Created)).unwrap();
    assert!(!l.warn);
    assert_eq!(
        l.text,
        "instance 3: the shape record for the ASIO driver is in place (Created, 54 in, 32 out, block 256, 96000 Hz, in D): a DAW that opens the driver before the device is up sees this shape"
    );
    let l = line(3, dir, &rec, &Done::WriteFailed("denied".into())).unwrap();
    assert!(l.warn, "a failed write is a WARN: audio goes on");
    assert_eq!(
        l.text,
        "instance 3: the shape record (54 in, 32 out, block 256) could not be written in D: denied; a DAW that opens the driver before the device is up gets the fallback 8 x 8 and may lose its channels above 8 (the device starts as usual)"
    );

    let no = Plan::NoRecord("88200 Hz".into());
    for done in [Done::Left, Done::Removed] {
        let l = line(3, dir, &no, &done).unwrap();
        assert!(l.warn);
        assert_eq!(
            l.text,
            "instance 3: no shape record for the ASIO driver (88200 Hz): its fallback 8 x 8 shows before the device is up"
        );
    }
    // The old record could not go: the driver still shows it.
    let l = line(3, dir, &no, &Done::RemoveFailed("busy".into())).unwrap();
    assert!(l.warn);
    assert_eq!(
        l.text,
        "instance 3: no shape record for the ASIO driver (88200 Hz), and the old one could not be removed from D: busy; a DAW that opens the driver before the device is up still sees the old shape"
    );

    let l = line(3, dir, &Plan::NoDriver, &Done::Removed).unwrap();
    assert!(!l.warn);
    assert_eq!(
        l.text,
        "instance 3: a bridge instance: an old shape record of this instance number was removed from D"
    );
    let l = line(3, dir, &Plan::NoDriver, &Done::RemoveFailed("busy".into())).unwrap();
    assert!(l.warn);
    assert_eq!(
        l.text,
        "instance 3: a bridge instance: an old shape record of this instance number could not be removed from D: busy"
    );
    assert_eq!(line(3, dir, &Plan::NoDriver, &Done::Left), None);

    let l = line(3, dir, &Plan::Unreadable("bad".into()), &Done::Left).unwrap();
    assert!(l.warn);
    assert_eq!(
        l.text,
        "instance 3: the device config does not read (bad): the shape record stays as it was; the device refuses to start with this config"
    );
}

#[test]
fn only_the_service_writes_the_record() {
    // The service is the one writer of an instance's record (dasio#269): a
    // `dasio run` for a test or a probe must not leave a shape another
    // device's DAW would then see, and `run::run` serves the service too.
    // Text guards: the glue is Windows-only. A Windows checkout has CRLF.
    let text = |s: &str| s.replace("\r\n", "\n");
    assert!(!text(include_str!("../main.rs")).contains("shape_publish"));
    assert!(!text(include_str!("../run.rs")).contains("shape_publish"));
    assert!(!text(include_str!("../start.rs")).contains("shape_publish"));
    let service = text(include_str!("../service/windows.rs"));
    assert_eq!(service.matches("shape_publish::at_start(").count(), 1);
}
