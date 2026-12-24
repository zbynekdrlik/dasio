//! The keeper's hold on the pinned power plan (dasio#348).

use std::cell::{Cell, RefCell};

use super::super::keep::{FIGHT_LIMIT, FIGHT_WINDOW_MS};
use super::super::plan_hold::{PlanHold, Plans};
use super::super::*;

const FAST: &str = "13bb38d3-5d86-4d51-8a7b-60281a094ef0";
const BALANCED: &str = "381b4222-f694-41f0-9685-ff5bb260df2e";

/// A PC whose plans a test switches.
struct Pc {
    active: RefCell<Result<String, String>>,
    refuse: RefCell<Option<String>>,
    asked: Cell<u32>,
}

impl Pc {
    fn on(plan: &str) -> Self {
        Self {
            active: RefCell::new(Ok(plan.into())),
            refuse: RefCell::new(None),
            asked: Cell::new(0),
        }
    }
    fn switch(&self, plan: &str) {
        *self.active.borrow_mut() = Ok(plan.into());
    }
}

impl Plans for Pc {
    fn active(&self) -> Result<String, String> {
        self.active.borrow().clone()
    }
    fn activate(&self, guid: &str) -> Result<(), String> {
        self.asked.set(self.asked.get() + 1);
        if let Some(e) = &*self.refuse.borrow() {
            return Err(e.clone());
        }
        self.switch(guid);
        Ok(())
    }
}

fn pins(more: &str) -> Profile {
    parse(&format!(
        "name = \"pc\"\n[[registry]]\nkey = 'HKLM\\SYSTEM\\CurrentControlSet\\Control\\Power\\User\\PowerSchemes'\nname = \"ActivePowerScheme\"\nstring = \"{FAST}\"\n{more}"
    ))
    .unwrap()
}

#[test]
fn another_plan_is_put_back_at_the_next_pass() {
    let (p, pc, mut hold) = (pins(""), Pc::on(BALANCED), PlanHold::default());
    let line = hold.pass(&p, &pc, 0).unwrap();
    assert_eq!(line, format!("kept the power plan: {BALANCED} -> {FAST}"));
    assert_eq!(*pc.active.borrow(), Ok(FAST.to_string()));
    assert_eq!(hold.pass(&p, &pc, 2_000), None);
    assert_eq!(pc.asked.get(), 1);
    // Windows may write the GUID in capitals.
    pc.switch(&FAST.to_uppercase());
    assert_eq!(hold.pass(&p, &pc, 4_000), None);
    assert_eq!(pc.asked.get(), 1);
}

#[test]
fn a_profile_that_pins_none_or_only_checks_it_holds_none() {
    let pc = Pc::on(BALANCED);
    let none = parse("name = \"pc\"\n").unwrap();
    assert_eq!(PlanHold::default().pass(&none, &pc, 0), None);
    let checked = pins("check_only = true\n");
    assert_eq!(PlanHold::default().pass(&checked, &pc, 0), None);
    assert_eq!(pc.asked.get(), 0);
}

#[test]
fn a_program_that_keeps_switching_gets_a_rest_and_then_the_hold_again() {
    let (p, pc, mut hold) = (pins(""), Pc::on(FAST), PlanHold::default());
    let first = 5_000;
    for n in 1..=FIGHT_LIMIT {
        pc.switch(BALANCED);
        let line = hold.pass(&p, &pc, first + u64::from(n - 1)).unwrap();
        assert_eq!(line.contains("something else"), n == FIGHT_LIMIT, "{line}");
        assert!(
            n < FIGHT_LIMIT || line.contains("5 times within 10 min"),
            "{line}"
        );
    }
    pc.switch(BALANCED);
    assert_eq!(hold.pass(&p, &pc, first + FIGHT_WINDOW_MS - 1), None);
    assert_eq!(pc.asked.get(), FIGHT_LIMIT);
    // The window began at the first switch, not at the last.
    assert!(hold.pass(&p, &pc, first + FIGHT_WINDOW_MS).is_some());
    assert_eq!(*pc.active.borrow(), Ok(FAST.to_string()));
    // And it counts from the beginning again.
    pc.switch(BALANCED);
    let line = hold.pass(&p, &pc, first + FIGHT_WINDOW_MS + 1).unwrap();
    assert!(!line.contains("something else"), "{line}");
}

#[test]
fn an_error_is_said_once_until_it_works_again() {
    let (p, pc, mut hold) = (pins(""), Pc::on(BALANCED), PlanHold::default());
    *pc.refuse.borrow_mut() = Some("no such plan".into());
    let line = hold.pass(&p, &pc, 0).unwrap();
    assert!(
        line.contains(FAST) && line.contains(BALANCED) && line.contains("no such plan"),
        "{line}"
    );
    assert_eq!(hold.pass(&p, &pc, 2_000), None);
    // A refusal is no switch: it uses up nothing.
    for n in 2..10 {
        hold.pass(&p, &pc, n * 2_000);
    }
    assert_eq!(pc.asked.get(), 10);
    *pc.refuse.borrow_mut() = None;
    assert!(hold.pass(&p, &pc, 30_000).unwrap().starts_with("kept"));
    // The same error after it worked is news.
    pc.switch(BALANCED);
    *pc.refuse.borrow_mut() = Some("no such plan".into());
    assert_eq!(hold.pass(&p, &pc, 32_000), Some(line));

    *pc.active.borrow_mut() = Err("access denied".into());
    let unread = hold.pass(&p, &pc, 34_000).unwrap();
    assert!(unread.contains("unreadable: access denied"), "{unread}");
    assert_eq!(hold.pass(&p, &pc, 36_000), None);
    // On the pinned plan again: whatever comes next is news.
    pc.switch(FAST);
    assert_eq!(hold.pass(&p, &pc, 38_000), None);
    *pc.active.borrow_mut() = Err("access denied".into());
    assert_eq!(hold.pass(&p, &pc, 40_000), Some(unread));
}
