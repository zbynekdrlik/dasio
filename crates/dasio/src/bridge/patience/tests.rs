use super::*;

/// The blocks until the wait gives, `None` when 1000 are not enough.
fn until_it_gives(mut p: Patience, mut block: impl FnMut(u32, &mut Patience)) -> Option<u32> {
    (0..1_000).find(|&n| {
        let gives = p.gives();
        block(n, &mut p);
        gives
    })
}

#[test]
fn it_gives_after_eight_waits_in_vain() {
    assert_eq!(
        until_it_gives(Patience::default(), |_, p| p.in_vain()),
        Some(8)
    );
}

#[test]
fn it_gives_when_every_answer_has_to_be_waited_for() {
    // The pump is behind by up to its margin all the time.
    assert_eq!(
        until_it_gives(Patience::default(), |_, p| p.waited()),
        Some(24)
    );
}

#[test]
fn it_gives_for_an_app_that_is_in_time_every_third_block() {
    let n = until_it_gives(Patience::default(), |n, p| match n % 3 {
        2 => p.at_once(),
        _ => p.in_vain(),
    });
    assert_eq!(n, Some(14));
}

#[test]
fn a_late_answer_now_and_then_never_makes_it_give() {
    // Every fourth block in vain; or every second one waited for.
    let vain = until_it_gives(Patience::default(), |n, p| match n % 4 {
        0 => p.in_vain(),
        _ => p.at_once(),
    });
    assert_eq!(vain, None);
    let waited = until_it_gives(Patience::default(), |n, p| match n % 2 {
        0 => p.waited(),
        _ => p.at_once(),
    });
    assert_eq!(waited, None);
}

#[test]
fn the_first_answer_in_time_ends_it_however_long_it_lasted() {
    let mut p = Patience::default();
    (0..100_000).for_each(|_| p.in_vain());
    assert!(p.gives());
    p.at_once();
    assert!(!p.gives());
    p.waited();
    assert!(p.gives(), "and one more late answer begins it again");
}
