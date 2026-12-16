use super::*;

fn frame(len: usize, tag: u8) -> Vec<u8> {
    let mut f = vec![0u8; len];
    f[12] = 0x08;
    f[13] = 0x00;
    f[14] = 0x45;
    f[len - 1] = tag;
    f
}

#[test]
fn the_ioctl_code_is_filteruser_h_s() {
    // CTL_CODE(FILE_DEVICE_PHYSICAL_NETCARD, 21, METHOD_BUFFERED, FILE_WRITE_ACCESS)
    assert_eq!(IOCTL_DASIO_TX_SEND, 0x0017_8054);
    // The sample's own codes use FILE_ANY_ACCESS: function 14 is 0x170038.
    assert_eq!(ctl_code(0x17, 14, 0, 0), 0x0017_0038);
    // Every field in its place: FILE_DEVICE_UNKNOWN, 0x801, METHOD_NEITHER,
    // FILE_READ_ACCESS (winioctl.h's arithmetic).
    assert_eq!(ctl_code(0x22, 0x801, 3, 1), 0x0022_6007);
}

#[test]
fn a_batch_packs_header_then_length_and_bytes_per_frame() {
    let a = frame(MIN_FRAME, 1);
    let b = frame(MAX_FRAME, 2);
    let mut buf = Vec::with_capacity(4096);
    pack(&[&a, &b], 7, 0, &mut buf).unwrap();
    assert_eq!(&buf[..8], &[7, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(&buf[8..10], &(MIN_FRAME as u16).to_le_bytes());
    assert_eq!(&buf[10..10 + MIN_FRAME], &a[..]);
    let at = 10 + MIN_FRAME;
    assert_eq!(&buf[at..at + 2], &(MAX_FRAME as u16).to_le_bytes());
    assert_eq!(&buf[at + 2..], &b[..]);
    // A second batch replaces the first.
    pack(&[&a], 9, 0, &mut buf).unwrap();
    assert_eq!(buf.len(), HEADER + 2 + MIN_FRAME);
    assert_eq!(buf[0], 9);
}

#[test]
fn packing_never_grows_the_buffer() {
    let a = frame(1000, 0);
    let mut buf = Vec::with_capacity(HEADER + 2 + 1000);
    pack(&[&a], 1, 0, &mut buf).unwrap();
    let cap = buf.capacity();
    assert_eq!(pack(&[&a, &a], 1, 0, &mut buf), Err(PackError::Full));
    assert_eq!(buf.capacity(), cap);
}

#[test]
fn a_frame_the_filter_would_refuse_refuses_the_batch() {
    let good = frame(60, 0);
    let mut buf = Vec::with_capacity(8192);
    let short = frame(MIN_FRAME, 0);
    assert_eq!(
        pack(&[&good, &short[..MIN_FRAME - 1]], 1, 0, &mut buf),
        Err(PackError::Frame(1))
    );
    let long = vec![0u8; MAX_FRAME + 1];
    assert_eq!(pack(&[&long], 1, 0, &mut buf), Err(PackError::Frame(0)));
    let mut arp = frame(60, 0);
    arp[13] = 0x06;
    assert_eq!(pack(&[&arp], 1, 0, &mut buf), Err(PackError::Frame(0)));
    let mut v6 = frame(60, 0);
    v6[14] = 0x60;
    assert_eq!(pack(&[&v6], 1, 0, &mut buf), Err(PackError::Frame(0)));
    let mut ihl = frame(60, 0);
    ihl[14] = 0x44;
    assert_eq!(pack(&[&ihl], 1, 0, &mut buf), Err(PackError::Frame(0)));
}

#[test]
fn the_accepted_count_marks_the_first_frames_only() {
    let mut sent = [false, true, false, true];
    mark(2, &mut sent);
    assert_eq!(sent, [true, true, false, false]);
    mark(0, &mut sent);
    assert_eq!(sent, [false; 4]);
    mark(9, &mut sent);
    assert_eq!(sent, [true; 4]);
}

// A re-enumerated NIC gets a new IfIndex: the filter answers every batch
// with "not found" and all audio falls back to the sockets (PR #4 review).
// The sender then looks the adapter up again, at most once a second.
#[test]
fn a_lost_adapter_is_looked_up_again_at_most_once_a_second() {
    let mut gate = Relookup::default();
    assert!(gate.due(10_000), "the first miss looks it up");
    assert!(!gate.due(10_500), "not again within a second");
    assert!(!gate.due(10_999));
    assert!(gate.due(11_000), "a second later again");
    assert!(!gate.due(11_001));
}

/// A v3 record as the filter writes it: 25 little-endian u64s.
fn record(if_index: u64, set: &[(usize, u64)]) -> Vec<u8> {
    let mut w = [0u64; 25];
    w[0] = 3;
    w[1] = if_index;
    for &(i, v) in set {
        w[i] = v;
    }
    w.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn the_status_ioctl_code_is_filteruser_h_s() {
    // _NDIS_CONTROL_CODE(18, METHOD_BUFFERED): FILE_DEVICE_PHYSICAL_NETCARD, FILE_ANY_ACCESS.
    assert_eq!(IOCTL_DASIO_KTX_STATUS, 0x0017_0048);
}

#[test]
fn a_status_reply_reads_each_adapter_s_record_in_order() {
    let mut reply = record(
        7,
        &[
            (10, 5),
            (11, 2),
            (17, 1000),
            (18, 3),
            (20, 200),
            (21, 150),
            (22, 1),
            (23, 0xC000_009A),
        ],
    );
    reply.extend(record(12, &[(17, 9)]));
    let s = parse_status(&reply);
    assert_eq!(s.len(), 2);
    assert_eq!(
        s[0],
        KtxStatus {
            version: 3,
            if_index: 7,
            failed: 5,
            out: 2,
            tx_frames: 1000,
            tx_no_slot: 3,
            tx_max_out: 200,
            max_out: 150,
            fail_events: 1,
            last_fail_status: 0xC000_009A,
            ..KtxStatus::default()
        }
    );
    assert_eq!(s[1].if_index, 12);
    assert_eq!(s[1].tx_frames, 9);
}

#[test]
fn an_older_record_reads_its_own_size_and_zero_for_the_newer_fields() {
    // Version 2: 20 fields, no TxMaxOut / MaxOut / FailEvents.
    let mut w = [0u64; 20];
    w[0] = 2;
    w[1] = 4;
    w[10] = 6;
    w[18] = 8;
    let mut reply: Vec<u8> = w.iter().flat_map(|v| v.to_le_bytes()).collect();
    reply.extend(record(5, &[(22, 2)]));
    let s = parse_status(&reply);
    assert_eq!(s.len(), 2);
    assert_eq!(
        (s[0].version, s[0].if_index, s[0].failed, s[0].tx_no_slot),
        (2, 4, 6, 8)
    );
    // TxMaxOut (field 20) is past a v2 record: 0, not the next record's Version.
    assert_eq!((s[0].fail_events, s[0].max_out, s[0].tx_max_out), (0, 0, 0));
    assert_eq!((s[1].if_index, s[1].fail_events), (5, 2));
}

#[test]
fn an_unknown_version_or_a_short_record_ends_the_walk() {
    let mut reply = record(1, &[]);
    let mut odd = record(2, &[]);
    odd[0] = 9;
    reply.extend(odd);
    assert_eq!(parse_status(&reply).len(), 1);
    let cut = record(3, &[]);
    assert!(parse_status(&cut[..cut.len() - 1]).is_empty());
    assert!(parse_status(&[]).is_empty());
}

fn status(if_index: u32, frames: u64, no_slot: u64, failed: u64, events: u64) -> KtxStatus {
    KtxStatus {
        version: 3,
        if_index,
        tx_frames: frames,
        tx_no_slot: no_slot,
        failed,
        fail_events: events,
        max_out: 40,
        tx_max_out: 200,
        out: 1,
        last_fail_status: 0,
        ..KtxStatus::default()
    }
}

#[test]
fn the_watch_reports_the_window_between_two_readings_of_its_adapter() {
    let mut w = StatusWatch::default();
    let other = status(9, 1, 1, 1, 1);
    assert_eq!(w.step(&[other, status(7, 100, 2, 1, 1)], 7), None);
    let r = w.step(&[status(7, 1600, 5, 4, 2), other], 7).unwrap();
    assert_eq!(
        (r.frames, r.no_slot, r.failed, r.fail_events),
        (1500, 3, 3, 1)
    );
    assert_eq!((r.max_out, r.tx_max_out, r.out), (40, 200, 1));
    assert!(r.bad());
    let r = w.step(&[status(7, 2600, 5, 4, 2)], 7).unwrap();
    assert_eq!((r.frames, r.no_slot, r.failed), (1000, 0, 0));
    assert!(!r.bad());
}

#[test]
fn a_lost_adapter_or_a_restarted_filter_starts_a_new_baseline() {
    let mut w = StatusWatch::default();
    w.step(&[status(7, 100, 0, 0, 0)], 7);
    // Our adapter missing: no report, and no window across the gap.
    assert_eq!(w.step(&[status(9, 5, 0, 0, 0)], 7), None);
    assert_eq!(w.step(&[status(7, 500, 0, 0, 0)], 7), None);
    // Counters back to small values: the filter restarted.
    assert_eq!(w.step(&[status(7, 10, 0, 0, 0)], 7), None);
    let r = w.step(&[status(7, 30, 1, 0, 0)], 7).unwrap();
    assert_eq!((r.frames, r.no_slot), (20, 1));
    assert!(r.bad());
}

#[test]
fn a_version_1_record_is_16_fields_with_no_media_tx() {
    // Version 1: the test stream only (16 fields); a v3 record follows.
    let mut w = [0u64; 16];
    w[0] = 1;
    w[1] = 3;
    w[10] = 7;
    let mut reply: Vec<u8> = w.iter().flat_map(|v| v.to_le_bytes()).collect();
    reply.extend(record(8, &[(17, 4)]));
    let s = parse_status(&reply);
    assert_eq!(s.len(), 2);
    assert_eq!(
        (s[0].version, s[0].if_index, s[0].failed, s[0].tx_frames),
        (1, 3, 7, 0)
    );
    assert_eq!((s[1].if_index, s[1].tx_frames), (8, 4));
}

#[test]
fn a_reply_reads_at_most_its_buffer_s_records() {
    let reply: Vec<u8> = (0..MAX_STATUS_RECORDS as u64 + 1)
        .flat_map(|i| record(i + 1, &[]))
        .collect();
    let s = parse_status(&reply);
    assert_eq!(s.len(), MAX_STATUS_RECORDS);
    assert_eq!(
        s[MAX_STATUS_RECORDS - 1].if_index,
        MAX_STATUS_RECORDS as u32
    );
}

#[test]
fn a_window_with_only_failed_frames_is_bad_and_an_idle_one_still_reports() {
    let mut w = StatusWatch::default();
    w.step(&[status(7, 100, 2, 1, 1)], 7);
    // No frames sent (idle): a report all the same, clean.
    let r = w.step(&[status(7, 100, 2, 1, 1)], 7).unwrap();
    assert_eq!((r.frames, r.no_slot, r.failed), (0, 0, 0));
    assert!(!r.bad());
    // Only a refused frame, nothing to the socket: bad.
    let r = w.step(&[status(7, 200, 2, 2, 1)], 7).unwrap();
    assert_eq!((r.no_slot, r.failed), (0, 1));
    assert!(r.bad());
}

#[test]
fn any_counter_going_back_alone_starts_a_new_baseline() {
    for back in [
        status(7, 100, 5, 4, 3),
        status(7, 200, 1, 4, 3),
        status(7, 200, 5, 1, 3),
        status(7, 200, 5, 4, 1),
    ] {
        let mut w = StatusWatch::default();
        w.step(&[status(7, 150, 5, 4, 3)], 7);
        assert_eq!(w.step(&[back], 7), None, "{back:?}");
    }
}

/// A v4 record: 27 little-endian u64s.
fn record4(if_index: u64, set: &[(usize, u64)]) -> Vec<u8> {
    let mut w = [0u64; 27];
    w[0] = 4;
    w[1] = if_index;
    for &(i, v) in set {
        w[i] = v;
    }
    w.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn a_version_4_record_reads_the_times_and_the_fallback_bursts() {
    let mut reply = record4(
        6,
        &[
            (6, 900_000_000),
            (18, 12),
            (24, 880_000_000),
            (25, 3),
            (26, 899_000_000),
        ],
    );
    reply.extend(record(2, &[(17, 5)]));
    let s = parse_status(&reply);
    assert_eq!(s.len(), 2);
    assert_eq!(
        (
            s[0].version,
            s[0].now,
            s[0].tx_no_slot,
            s[0].last_fail_time,
            s[0].no_slot_events,
            s[0].last_no_slot_time
        ),
        (4, 900_000_000, 12, 880_000_000, 3, 899_000_000)
    );
    // A v3 record has no fallback fields.
    assert_eq!(
        (
            s[1].if_index,
            s[1].tx_frames,
            s[1].no_slot_events,
            s[1].last_no_slot_time
        ),
        (2, 5, 0, 0)
    );
}

#[test]
fn ago_is_milliseconds_before_the_reading_and_none_for_never_or_the_future() {
    assert_eq!(ago_ms(900_000_000, 899_000_000), Some(100));
    assert_eq!(ago_ms(900_000_000, 900_000_000), Some(0));
    assert_eq!(ago_ms(900_000_000, 0), None);
    assert_eq!(ago_ms(900_000_000, 900_000_001), None);
}

#[test]
fn the_report_carries_the_window_s_fallback_bursts_and_how_long_ago_the_last_events_were() {
    let base = KtxStatus {
        version: 4,
        if_index: 6,
        tx_frames: 100,
        no_slot_events: 1,
        now: 100_000_000,
        ..KtxStatus::default()
    };
    let mut w = StatusWatch::default();
    w.step(&[base], 6);
    let later = KtxStatus {
        tx_frames: 200,
        tx_no_slot: 7,
        failed: 1,
        fail_events: 1,
        no_slot_events: 3,
        now: 200_000_000,
        last_fail_time: 150_000_000,
        last_no_slot_time: 190_000_000,
        ..base
    };
    let r = w.step(&[later], 6).unwrap();
    assert_eq!((r.no_slot, r.no_slot_events), (7, 2));
    assert_eq!(
        (r.last_fail_ago_ms, r.last_no_slot_ago_ms),
        (Some(5000), Some(1000))
    );
    // Fewer fallback bursts than before: the filter restarted.
    let back = KtxStatus {
        no_slot_events: 2,
        tx_frames: 300,
        now: 300_000_000,
        ..later
    };
    assert_eq!(w.step(&[back], 6), None);
}

#[test]
fn the_filter_is_bound_to_an_adapter_only_when_it_has_a_record_for_it() {
    // dasio#125: the filter installed but bound to another NIC is no filter.
    let one = KtxStatus {
        if_index: 6,
        ..KtxStatus::default()
    };
    let other = KtxStatus {
        if_index: 9,
        ..KtxStatus::default()
    };
    assert!(bound_to(&[other, one], 6));
    assert!(!bound_to(&[other], 6));
    assert!(!bound_to(&[], 6));
}

#[test]
fn the_vlan_tag_goes_into_the_header_s_second_word() {
    let a = frame(60, 1);
    let mut buf = Vec::with_capacity(4096);
    pack(&[&a], 14, 70, &mut buf).unwrap();
    assert_eq!(buf[..HEADER], [14, 0, 0, 0, 70, 0, 0, 0]);
    pack(&[&a], 14, VLAN_MAX, &mut buf).unwrap();
    assert_eq!(buf[4..HEADER], 4094u32.to_le_bytes());
    // Back to untagged: the word is written every time.
    pack(&[&a], 14, 0, &mut buf).unwrap();
    assert_eq!(buf[4..HEADER], [0; 4]);
    assert_eq!(pack(&[&a], 14, 4095, &mut buf), Err(PackError::Tag(4095)));
}

#[test]
fn the_tag_reply_names_the_adapters_whose_filter_tags() {
    assert_eq!(IOCTL_DASIO_TX_TAG_STATUS, 0x0017_006C);
    let words = [1u64, 14, 70, 1, 6, 0];
    let reply: Vec<u8> = words.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(parse_tagging(&reply), [14, 6]);
    assert_eq!(parse_tagging(&reply[..24]), [14]);
    // An older filter answers with nothing; half a record names nothing.
    assert_eq!(parse_tagging(&[]), [0u32; 0]);
    assert_eq!(parse_tagging(&reply[..16]), [0u32; 0]);
}

#[test]
fn the_nic_inserts_tags_only_with_its_vlan_setting_on() {
    use crate::pc_profile::Value;
    let s = |v: &str| inserts_tags(Some(&Value::String(v.into())));
    assert_eq!(s("2"), Ok(()));
    assert_eq!(s("3"), Ok(()));
    assert_eq!(inserts_tags(Some(&Value::Dword(2))), Ok(()));
    assert_eq!(inserts_tags(Some(&Value::Dword(3))), Ok(()));
    for off in [s("0"), s("1"), s(""), inserts_tags(None)] {
        assert!(off.unwrap_err().contains("untagged"));
    }
    assert!(inserts_tags(Some(&Value::Dword(1))).is_err());
}

#[test]
fn the_adapter_s_vlan_id_is_read_as_its_driver_writes_it() {
    use crate::pc_profile::Value;
    let s = |v: &str| vlan_of(Some(&Value::String(v.into())));
    assert_eq!(vlan_of(None), Ok(0));
    assert_eq!(s(""), Ok(0));
    assert_eq!(s("0"), Ok(0));
    assert_eq!(s("70"), Ok(70));
    assert_eq!(s(" 89 "), Ok(89));
    assert_eq!(s("4094"), Ok(4094));
    assert_eq!(vlan_of(Some(&Value::Dword(70))), Ok(70));
    assert!(s("4095").unwrap_err().contains("4095"));
    assert!(s("Dante").unwrap_err().contains("Dante"));
    assert!(vlan_of(Some(&Value::Dword(70_000))).is_err());
    assert!(vlan_of(Some(&Value::Binary(vec![70]))).is_err());
}

/// The interface stack of a one-NIC PC at SNV with Dante on a VLAN adapter
/// (11) over its NIC (14), read 16.12.2026.
const VLAN_PC: [(u32, u32); 8] = [
    (11, 26),
    (23, 14),
    (24, 23),
    (25, 24),
    (26, 25),
    (27, 11),
    (28, 6),
    (6, 0),
];

#[test]
fn the_adapters_below_are_followed_through_every_filter() {
    assert_eq!(below(11, &VLAN_PC), [26, 25, 24, 23, 14]);
    // The NIC itself has nothing below, nor has an unknown adapter.
    assert_eq!(below(14, &VLAN_PC), [0u32; 0]);
    assert_eq!(below(6, &VLAN_PC), [0u32; 0]);
    assert_eq!(below(99, &VLAN_PC), [0u32; 0]);
    // Two adapters below, and a loop that must end.
    assert_eq!(below(1, &[(1, 2), (1, 3), (2, 4), (3, 4)]), [2, 3, 4]);
    assert_eq!(below(1, &[(1, 2), (2, 3), (3, 1), (3, 2)]), [2, 3]);
}

/// The filter's status on adapter `if_index`.
fn bound(if_index: u32) -> KtxStatus {
    KtxStatus {
        if_index,
        ..KtxStatus::default()
    }
}

#[test]
fn a_dante_vlan_goes_out_tagged_on_the_nic_below_it() {
    let lower = below(11, &VLAN_PC);
    assert_eq!(
        route(11, 70, &lower, &[bound(14)], &[14]),
        Ok(TxRoute {
            if_index: 14,
            tag: 70
        })
    );
    // An older filter ignores the tag: refused, never untagged on the LAN.
    let e = route(11, 70, &lower, &[bound(14)], &[6]).unwrap_err();
    assert!(e.contains("older than the VLAN tag"), "{e}");
    // The filter nowhere, or on an adapter that is not below.
    for reply in [vec![], vec![bound(6)]] {
        let e = route(11, 70, &lower, &reply, &[6, 14]).unwrap_err();
        assert!(e.contains("nor to the NIC below"), "{e}");
    }
    // Two NICs below with the filter: which one is not known.
    let e = route(11, 70, &[14, 15], &[bound(14), bound(15)], &[14, 15]).unwrap_err();
    assert!(e.contains("exactly one"), "{e}");
    // The filter on the VLAN adapter itself: its driver tags.
    assert_eq!(
        route(11, 70, &lower, &[bound(11)], &[]),
        Ok(TxRoute {
            if_index: 11,
            tag: 0
        })
    );
}

#[test]
fn an_untagged_dante_nic_goes_out_as_before() {
    // Whether the filter can tag or not.
    for tagging in [&[][..], &[6]] {
        assert_eq!(
            route(6, 0, &[], &[bound(6)], tagging),
            Ok(TxRoute {
                if_index: 6,
                tag: 0
            })
        );
    }
    let e = route(6, 0, &[], &[bound(9)], &[9]).unwrap_err();
    assert!(e.contains("not bound to the Dante adapter"), "{e}");
    // On a NIC with the filter but with no VLAN ID of its own: refused.
    let e = route(11, 0, &[26, 14], &[bound(14)], &[14]).unwrap_err();
    assert!(e.contains("would leave untagged"), "{e}");
}
