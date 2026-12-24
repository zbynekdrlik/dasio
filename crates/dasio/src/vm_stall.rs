//! The probe's VM-stall accounting (dasio#114): which of the host's gaps
//! and lost impulses a stop of the whole guest explains.
//!
//! The probe's host is driven by the device, so a device-only stall shows
//! as a host gap too. A watchdog thread on its own timer tells them apart:
//! a VM stop delays the watchdog and the switches together, a device stall
//! only the switches. Every span here is in µs since the probe's start,
//! `(start, end)` with `start <= end`.

/// A watchdog wake later than this past its due time is a stall, µs: the
/// same 1 ms the probe's `gaps_over_1ms` counts the host's gaps by.
pub const STALL_US: u64 = 1_000;

/// The stall a watchdog wake shows: `Some((due, woke))` when it woke more
/// than [`STALL_US`] after it was due, else `None`.
pub fn stall_of(due_us: u64, woke_us: u64) -> Option<(u64, u64)> {
    (woke_us > due_us + STALL_US).then_some((due_us, woke_us))
}

/// Whether `span` and any of `stalls` share a moment (touching ends count:
/// a switch that came the instant the guest resumed was held by it).
pub fn overlaps(span: (u64, u64), stalls: &[(u64, u64)]) -> bool {
    stalls.iter().any(|&(s, e)| s <= span.1 && span.0 <= e)
}

/// A lost impulse's way: from its emit to the next one, µs, and the late
/// lost time the device's pump added meanwhile, µs (its header figure at
/// the two emits; it is written every 100 ms, so a loss just before the
/// emit is in it too).
#[derive(Clone, Copy, Debug)]
pub struct Way {
    pub from: u64,
    pub to: u64,
    pub pump_late_us: u64,
}

/// How many of `ways` the runner's lost CPU explains (dasio#114): a host gap
/// ended inside the way (after the emit, up to and with the next; one that
/// ended at the emit's own switch came before the impulse left), or the
/// device's pump woke late and lost blocks meanwhile, as it measured itself.
/// Time the pump lost to any other cause is not in `pump_late_us`.
pub fn lost_to_the_runner(ways: &[Way], ends: &[u64]) -> u64 {
    ways.iter()
        .filter(|w| w.pump_late_us > 0 || ends.iter().any(|&e| w.from < e && e <= w.to))
        .count() as u64
}

/// The blocks of the host's gaps that overlap a stall: each gap is
/// `((start, end), blocks)`, its blocks as `probe::blocks_in_gap` counts
/// them.
pub fn explained_blocks(gaps: &[((u64, u64), u64)], stalls: &[(u64, u64)]) -> u64 {
    gaps.iter()
        .filter(|(sp, _)| overlaps(*sp, stalls))
        .map(|&(_, blocks)| blocks)
        .sum()
}

/// The blocks of `block_us` the stalls span, each rounded up: the switches
/// a stopped guest could not take.
pub fn stall_blocks(stalls: &[(u64, u64)], block_us: u64) -> u64 {
    if block_us == 0 {
        return 0;
    }
    stalls
        .iter()
        .map(|&(s, e)| (e - s).div_ceil(block_us))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_up_to_one_ms_late_is_no_stall() {
        assert_eq!(stall_of(1_000, 1_000), None);
        assert_eq!(stall_of(1_000, 2_000), None);
        assert_eq!(stall_of(1_000, 2_001), Some((1_000, 2_001)));
        // CI 43579913777: the guest stopped ~16 ms.
        assert_eq!(stall_of(5_000, 21_000), Some((5_000, 21_000)));
    }

    #[test]
    fn spans_overlap_when_they_share_a_moment() {
        let stalls = [(100, 200), (1_000, 1_500)];
        assert!(overlaps((150, 160), &stalls));
        assert!(overlaps((50, 100), &stalls));
        assert!(overlaps((200, 300), &stalls));
        assert!(overlaps((1_400, 2_000), &stalls));
        assert!(!overlaps((201, 999), &stalls));
        assert!(!overlaps((0, 99), &stalls));
        assert!(!overlaps((1_501, 1_600), &stalls));
        assert!(!overlaps((150, 160), &[]));
    }

    fn way(from: u64, to: u64, pump_late_us: u64) -> Way {
        Way {
            from,
            to,
            pump_late_us,
        }
    }

    #[test]
    fn a_gap_counts_for_a_lost_impulse_when_it_ends_on_its_way() {
        let ways = [way(1_000, 2_000, 0), way(5_000, 6_000, 0)];
        // Ended at the emit itself: before the impulse left.
        assert_eq!(lost_to_the_runner(&ways, &[1_000]), 0);
        assert_eq!(lost_to_the_runner(&ways, &[1_001]), 1);
        // Ended at the next emit's switch: on its way.
        assert_eq!(lost_to_the_runner(&ways, &[2_000]), 1);
        assert_eq!(lost_to_the_runner(&ways, &[2_001]), 0);
        assert_eq!(lost_to_the_runner(&ways, &[1_500, 5_500]), 2);
        assert_eq!(lost_to_the_runner(&ways, &[1_500, 1_600]), 1);
        assert_eq!(lost_to_the_runner(&ways, &[]), 0);
        assert_eq!(lost_to_the_runner(&[], &[1_500]), 0);
    }

    #[test]
    fn an_impulse_in_the_pump_s_late_loss_is_the_runner_s() {
        // CI 51652855978: the pump woke 9.5 ms late as the impulse left; the
        // host's gap ended at the emit, the impulse came back at 1 % of its
        // height.
        let hit = way(2_000_000, 3_000_000, 14_333);
        assert_eq!(lost_to_the_runner(&[hit], &[2_000_000]), 1);
        assert_eq!(lost_to_the_runner(&[way(0, 1_000, 1)], &[]), 1);
        // Both at once is one impulse, and nothing late is the device's.
        assert_eq!(lost_to_the_runner(&[hit], &[2_500_000]), 1);
        let ways = [hit, way(3_000_000, 4_000_000, 0)];
        assert_eq!(lost_to_the_runner(&ways, &[]), 1);
    }

    #[test]
    fn a_device_stall_explains_no_blocks() {
        let stalls = [(10_000, 26_000)];
        // A host gap inside the guest's stop: its blocks are the runner's.
        // One elsewhere (the device stalled alone): none.
        let gaps = [((9_900, 26_100), 49), ((40_000, 42_000), 6)];
        assert_eq!(explained_blocks(&gaps, &stalls), 49);
        assert_eq!(explained_blocks(&gaps[1..], &stalls), 0);
        assert_eq!(explained_blocks(&gaps, &[]), 0);
    }

    #[test]
    fn stall_blocks_round_each_stall_up() {
        // Block 32 at 96 kHz: 333 us.
        assert_eq!(stall_blocks(&[(0, 333)], 333), 1);
        assert_eq!(stall_blocks(&[(0, 334)], 333), 2);
        assert_eq!(stall_blocks(&[(0, 16_000), (20_000, 20_001)], 333), 49 + 1);
        assert_eq!(stall_blocks(&[], 333), 0);
        assert_eq!(stall_blocks(&[(0, 16_000)], 0), 0);
    }
}
