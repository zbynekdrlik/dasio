use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

/// A fresh folder under the system's temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "dasio-record-{}-{}-{name}",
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

fn rec(rx: u32, tx: u32, block: u32) -> ShapeRecord {
    ShapeRecord::new(Shape::new(rx, tx, block).unwrap(), 96_000).unwrap()
}

/// A record's bytes from raw words, with the right checksum.
fn forge(words: [u32; 6]) -> [u8; LEN] {
    let mut out = [0u8; LEN];
    for (i, w) in words.iter().enumerate() {
        out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    let sum = checksum(&out[..LEN - 4]);
    out[LEN - 4..].copy_from_slice(&sum.to_le_bytes());
    out
}

const GOOD: [u32; 6] = [MAGIC, VERSION, 54, 32, 256, 96_000];

#[test]
fn the_bytes_are_pinned() {
    // 54 in, 32 out, block 256, 96 kHz (mbc's shape): the format is a
    // contract between a service and a driver DLL of different builds.
    let want: [u8; LEN] = [
        0x44, 0x53, 0x48, 0x50, 0x01, 0x00, 0x00, 0x00, 0x36, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
        0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x77, 0x01, 0x00, 0x60, 0xf6, 0x0b, 0xd5,
    ];
    assert_eq!(rec(54, 32, 256).encode(), want);
    assert_eq!(forge(GOOD), want);
    assert_eq!(MAGIC.to_le_bytes(), *b"DSHP");
    assert_eq!(LEN, 28);
}

#[test]
fn the_checksum_is_fnv1a() {
    assert_eq!(checksum(b""), 0x811c_9dc5);
    assert_eq!(checksum(b"a"), 0xe40c_292c);
    assert_eq!(checksum(b"foobar"), 0xbf9c_f968);
}

#[test]
fn a_record_survives_its_bytes() {
    for (rx, tx, block) in [
        (54, 32, 256),
        (64, 64, 256),
        (0, 8, 16),
        (8, 0, 32),
        (1, 1, 64),
    ] {
        let r = rec(rx, tx, block);
        assert_eq!(ShapeRecord::decode(&r.encode()), Ok(r));
        assert_eq!(r.shape(), Shape::new(rx, tx, block).unwrap());
        assert_eq!(r.rate(), 96_000);
    }
    for rate in APP_RATES {
        let r = ShapeRecord::new(Shape::new(2, 2, 64).unwrap(), rate).unwrap();
        assert_eq!(ShapeRecord::decode(&r.encode()), Ok(r));
        assert_eq!(r.rate(), rate);
    }
}

#[test]
fn a_record_takes_only_what_the_device_can_have() {
    let ok = Shape::new(8, 8, 32).unwrap();
    assert!(ShapeRecord::new(ok, 96_000).is_some());
    // No channel at all.
    assert!(
        ShapeRecord::new(
            Shape {
                rx: 0,
                tx: 0,
                block: 32
            },
            96_000
        )
        .is_none()
    );
    // Past the most channels, and a block the pump cannot run.
    assert!(
        ShapeRecord::new(
            Shape {
                rx: 65,
                tx: 8,
                block: 32
            },
            96_000
        )
        .is_none()
    );
    assert!(
        ShapeRecord::new(
            Shape {
                rx: 8,
                tx: 65,
                block: 32
            },
            96_000
        )
        .is_none()
    );
    assert!(
        ShapeRecord::new(
            Shape {
                rx: 8,
                tx: 8,
                block: 48
            },
            96_000
        )
        .is_none()
    );
    // An app block is longer than any device block.
    assert!(
        ShapeRecord::new(
            Shape {
                rx: 8,
                tx: 8,
                block: 512
            },
            96_000
        )
        .is_none()
    );
    // Only an app's rates.
    assert!(ShapeRecord::new(ok, 0).is_none());
    assert!(ShapeRecord::new(ok, 96_001).is_none());
    assert!(ShapeRecord::new(ok, 192_000).is_none());
}

#[test]
fn a_wrong_length_is_refused_with_its_size() {
    let good = rec(54, 32, 256).encode();
    assert_eq!(ShapeRecord::decode(&[]), Err(RecordError::Size(0)));
    assert_eq!(
        ShapeRecord::decode(&good[..LEN - 1]),
        Err(RecordError::Size(27))
    );
    let mut long = good.to_vec();
    long.push(0);
    assert_eq!(ShapeRecord::decode(&long), Err(RecordError::Size(29)));
}

#[test]
fn a_wrong_magic_or_version_is_refused() {
    let mut w = GOOD;
    w[0] = u32::from_le_bytes(*b"DASI");
    assert_eq!(
        ShapeRecord::decode(&forge(w)),
        Err(RecordError::Magic(u32::from_le_bytes(*b"DASI")))
    );
    for v in [0, 2, u32::MAX] {
        let mut w = GOOD;
        w[1] = v;
        assert_eq!(ShapeRecord::decode(&forge(w)), Err(RecordError::Version(v)));
    }
}

#[test]
fn any_changed_byte_is_refused() {
    let good = rec(54, 32, 256).encode();
    for i in 0..LEN {
        for flip in [0x01u8, 0x80, 0xff] {
            let mut bad = good;
            bad[i] ^= flip;
            assert!(
                ShapeRecord::decode(&bad).is_err(),
                "byte {i} changed by {flip:#x} still reads"
            );
        }
    }
    // The checksum's own four bytes: the checksum error.
    let mut bad = good;
    bad[LEN - 1] ^= 1;
    assert_eq!(ShapeRecord::decode(&bad), Err(RecordError::Checksum));
}

#[test]
fn a_shape_out_of_range_is_refused_even_with_a_good_checksum() {
    for (rx, tx, block) in [
        (65, 8, 256),
        (8, 65, 256),
        (u32::MAX, 8, 256),
        (0, 0, 256),
        (8, 8, 0),
        (8, 8, 48),
        (8, 8, 512),
        (8, 8, u32::MAX),
    ] {
        let mut w = GOOD;
        w[2] = rx;
        w[3] = tx;
        w[4] = block;
        assert_eq!(
            ShapeRecord::decode(&forge(w)),
            Err(RecordError::Shape { rx, tx, block })
        );
    }
}

#[test]
fn a_rate_that_is_not_an_app_rate_is_refused_even_with_a_good_checksum() {
    for rate in [0, 1, 96_001, 192_000, u32::MAX] {
        let mut w = GOOD;
        w[5] = rate;
        assert_eq!(ShapeRecord::decode(&forge(w)), Err(RecordError::Rate(rate)));
    }
}

#[test]
fn errors_say_what_is_wrong() {
    for (e, text) in [
        (RecordError::Missing, "no record"),
        (
            RecordError::Io("denied".into()),
            "the record could not be read: denied",
        ),
        (RecordError::Size(27), "the record is 27 bytes, not 28"),
        (
            RecordError::Magic(1),
            "not a shape record (magic 0x00000001)",
        ),
        (
            RecordError::Version(9),
            "record version 9, this driver reads 1",
        ),
        (RecordError::Checksum, "the record is damaged (checksum)"),
        (
            RecordError::Shape {
                rx: 65,
                tx: 1,
                block: 32,
            },
            "the record's shape 65x1 at block 32 is not valid",
        ),
        (
            RecordError::Rate(5),
            "the record's rate 5 Hz is not an app rate",
        ),
    ] {
        assert_eq!(e.to_string(), text);
    }
}

#[test]
fn the_folder_is_the_instance_s_data_folder() {
    let p = instance_dir(Path::new("PD"), 3);
    assert_eq!(
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        ["PD", "dasio", "instance-3"]
    );
    assert!(default_dir(7).ends_with(Path::new("dasio").join("instance-7")));
    assert_eq!(default_dir(7), instance_dir(&program_data(), 7));
}

#[test]
fn programdata_is_the_variable_or_the_usual_place() {
    let usual = PathBuf::from(r"C:\ProgramData");
    assert_eq!(program_data_from(None), usual);
    assert_eq!(program_data_from(Some("".into())), usual);
    assert_eq!(
        program_data_from(Some(r"D:\Data".into())),
        PathBuf::from(r"D:\Data")
    );
    assert_eq!(
        program_data(),
        program_data_from(std::env::var_os("ProgramData"))
    );
    assert_ne!(program_data(), PathBuf::new());
}

#[test]
fn a_folder_without_a_record_reads_as_missing() {
    let s = Scratch::new("missing");
    assert_eq!(read(&s.0), Err(RecordError::Missing));
    assert_eq!(read(&s.0.join("no-such-folder")), Err(RecordError::Missing));
}

#[test]
fn a_written_record_reads_back_and_a_second_write_changes_nothing() {
    let s = Scratch::new("write");
    let a = rec(54, 32, 256);
    assert_eq!(write(&s.0, &a).unwrap(), Written::Created);
    assert_eq!(read(&s.0), Ok(a));
    assert_eq!(write(&s.0, &a).unwrap(), Written::Unchanged);
    let b = rec(8, 8, 64);
    assert_eq!(write(&s.0, &b).unwrap(), Written::Replaced);
    assert_eq!(read(&s.0), Ok(b));
    // The rename left nothing but the record.
    let names: Vec<_> = std::fs::read_dir(&s.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [FILE]);
}

#[test]
fn writing_makes_the_folder() {
    let s = Scratch::new("mkdir");
    let dir = s.0.join("dasio").join("instance-4");
    assert_eq!(write(&dir, &rec(2, 2, 32)).unwrap(), Written::Created);
    assert_eq!(read(&dir), Ok(rec(2, 2, 32)));
}

#[test]
fn a_damaged_record_is_replaced_by_the_next_write() {
    let s = Scratch::new("damaged");
    std::fs::write(s.0.join(FILE), b"garbage").unwrap();
    assert_eq!(read(&s.0), Err(RecordError::Size(7)));
    assert_eq!(write(&s.0, &rec(54, 32, 256)).unwrap(), Written::Replaced);
    assert_eq!(read(&s.0), Ok(rec(54, 32, 256)));
}

#[test]
fn a_stale_temporary_file_does_not_stop_a_write() {
    let s = Scratch::new("stale-temp");
    std::fs::write(s.0.join(TEMP), vec![7u8; 500]).unwrap();
    assert_eq!(write(&s.0, &rec(54, 32, 256)).unwrap(), Written::Created);
    assert_eq!(read(&s.0), Ok(rec(54, 32, 256)));
    assert!(!s.0.join(TEMP).exists());
}

#[test]
fn a_write_that_cannot_happen_is_an_error_and_leaves_nothing() {
    let s = Scratch::new("blocked");
    // The "folder" is a file.
    let file = s.0.join("not-a-folder");
    std::fs::write(&file, b"x").unwrap();
    assert!(write(&file, &rec(54, 32, 256)).is_err());
    // The record's own name is a folder: the rename fails, the temporary
    // file is removed again, the old state stays.
    let dir = s.0.join("held");
    std::fs::create_dir_all(dir.join(FILE)).unwrap();
    assert!(write(&dir, &rec(54, 32, 256)).is_err());
    assert!(!dir.join(TEMP).exists());
    assert!(dir.join(FILE).is_dir());
}

#[test]
fn a_truncated_or_huge_file_is_a_size_error_and_a_folder_is_an_io_error() {
    let s = Scratch::new("shapes");
    let good = rec(54, 32, 256).encode();
    std::fs::write(s.0.join(FILE), &good[..10]).unwrap();
    assert_eq!(read(&s.0), Err(RecordError::Size(10)));
    std::fs::write(s.0.join(FILE), vec![0u8; 1 << 20]).unwrap();
    assert_eq!(read(&s.0), Err(RecordError::Size(LEN + 1)));
    std::fs::write(s.0.join(FILE), []).unwrap();
    assert_eq!(read(&s.0), Err(RecordError::Size(0)));
    std::fs::remove_file(s.0.join(FILE)).unwrap();
    std::fs::create_dir(s.0.join(FILE)).unwrap();
    assert!(matches!(read(&s.0), Err(RecordError::Io(_))));
}

#[test]
fn removing_takes_the_record_and_a_stale_temporary_file() {
    let s = Scratch::new("remove");
    assert!(!remove(&s.0).unwrap());
    write(&s.0, &rec(54, 32, 256)).unwrap();
    std::fs::write(s.0.join(TEMP), b"x").unwrap();
    assert!(remove(&s.0).unwrap());
    assert_eq!(read(&s.0), Err(RecordError::Missing));
    assert!(!s.0.join(TEMP).exists());
    assert!(!remove(&s.0).unwrap());
}

#[test]
fn a_record_that_cannot_be_removed_is_an_error_not_a_missing_one() {
    // The record's own name is a folder: removing it fails with something
    // other than "not found".
    let s = Scratch::new("remove-blocked");
    std::fs::create_dir(s.0.join(FILE)).unwrap();
    assert!(remove(&s.0).is_err());
    assert!(s.0.join(FILE).is_dir());
}
