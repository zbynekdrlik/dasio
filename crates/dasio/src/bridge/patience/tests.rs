use super::*;

/// `n` waits in vain with the app standing at `ack`; whether each began a rest.
fn vain(p: &mut Patience, n: u32, ack: u64) -> Vec<bool> {
    (0..n)
        .map(|_| {
            assert!(p.waits(ack));
            p.in_vain(ack)
        })
        .collect()
}

#[test]
fn a_rest_begins_with_the_eighth_wait_in_vain() {
    let mut p = Patience::default();
    assert_eq!(
        vain(&mut p, 8, 5),
        [false, false, false, false, false, false, false, true]
    );
    assert!(!p.waits(5));
}

#[test]
fn an_answer_in_time_starts_the_count_again() {
    let mut p = Patience::default();
    vain(&mut p, 7, 5);
    p.answered();
    assert_eq!(vain(&mut p, 7, 6), [false; 7]);
    assert!(p.waits(6));
}

#[test]
fn an_app_that_stands_is_not_waited_for_again() {
    let mut p = Patience::default();
    vain(&mut p, 8, 5);
    assert!((0..1_000).all(|_| !p.waits(5)));
    assert!(p.waits(6), "it returned a block: waited for again");
    assert_eq!(vain(&mut p, 7, 6), [false; 7], "with a count of its own");
}

#[test]
fn a_slow_app_gets_the_wait_back_after_a_rest() {
    // It returns every block, each too late.
    let mut p = Patience::default();
    vain(&mut p, 8, 5);
    let waited: Vec<bool> = (6..15).map(|ack| p.waits(ack)).collect();
    assert_eq!(waited[..8], [false; 8], "the rest");
    assert!(waited[8]);
}

#[test]
fn an_answer_in_time_ends_a_rest_at_once() {
    let mut p = Patience::default();
    vain(&mut p, 8, 5);
    assert!(!p.waits(5));
    p.answered();
    assert!(p.waits(5));
}
