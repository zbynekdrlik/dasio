//! An app that ends without letting go of the driver (dasio#351).
#![cfg(windows)]

use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;

use dasio::run::app_ended::{AppWatch, LOOKS};
use shm::{Shape, Shared};

fn app() -> Child {
    Command::new("ping")
        .args(["-n", "120", "127.0.0.1"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

fn attach(driver: &Shared, pid: u32) {
    driver.set_host_pid(pid);
    driver.header().host_attached.store(1, Ordering::Release);
}

fn attached(device: &Shared) -> bool {
    device.header().host_attached.load(Ordering::Acquire) != 0
}

/// The first thing `watch` sees in the looks it takes to be sure, no block
/// answered meanwhile.
fn seen(watch: &mut AppWatch, device: &Shared) -> Option<u32> {
    (0..=LOOKS).find_map(|_| watch.look(device))
}

#[test]
fn an_app_that_still_answers_keeps_the_buffers_when_another_one_ended() {
    // Two apps on one instance: the second one's id stands over the first's.
    let device = Shared::create(84, Shape::new(1, 1, 32).unwrap(), 96_000, (56, 40)).unwrap();
    let driver = Shared::open(84).unwrap();
    let mut watch = AppWatch::default();
    let mut second = app();
    attach(&driver, second.id());
    second.kill().unwrap();
    second.wait().unwrap();
    for block in 1..=3 * u64::from(LOOKS) {
        driver.header().ack.store(block, Ordering::Release);
        assert_eq!(watch.look(&device), None);
    }
    // Then it loads a set: no answer for a while, and it still has them.
    assert_eq!(seen(&mut watch, &device), None);
    assert!(attached(&device));
}

#[test]
fn an_app_ended_by_force_no_longer_has_the_buffers() {
    let device = Shared::create(81, Shape::new(1, 1, 32).unwrap(), 96_000, (56, 40)).unwrap();
    let driver = Shared::open(81).unwrap();
    let mut watch = AppWatch::default();
    assert_eq!(watch.look(&device), None, "nobody there");
    let mut app = app();
    attach(&driver, app.id());
    assert_eq!(watch.look(&device), None);
    assert!(attached(&device), "it runs");
    app.kill().unwrap();
    app.wait().unwrap();
    assert_eq!(seen(&mut watch, &device), Some(app.id()));
    assert!(!attached(&device));
    assert_eq!(device.host_pid(), 0);
    assert_eq!(watch.look(&device), None, "told once");
}

#[test]
fn an_app_that_ended_before_the_first_look_is_seen_too() {
    let device = Shared::create(82, Shape::new(1, 1, 32).unwrap(), 96_000, (56, 40)).unwrap();
    let driver = Shared::open(82).unwrap();
    let mut app = app();
    let pid = app.id();
    app.kill().unwrap();
    app.wait().unwrap();
    // Its handle closed: the id is no process's any more.
    drop(app);
    attach(&driver, pid);
    assert_eq!(seen(&mut AppWatch::default(), &device), Some(pid));
    assert!(!attached(&device));
}

#[test]
fn the_next_app_keeps_its_buffers() {
    let device = Shared::create(83, Shape::new(1, 1, 32).unwrap(), 96_000, (56, 40)).unwrap();
    let driver = Shared::open(83).unwrap();
    let mut watch = AppWatch::default();
    let mut first = app();
    attach(&driver, first.id());
    assert_eq!(watch.look(&device), None);
    first.kill().unwrap();
    first.wait().unwrap();
    // The next one came between two looks.
    attach(&driver, std::process::id());
    assert_eq!(watch.look(&device), None);
    assert!(attached(&device));
    assert_eq!(device.host_pid(), std::process::id());
    // And one that came between the look and the letting go.
    assert!(!device.app_ended(first.id()));
    assert!(attached(&device));
    assert_eq!(device.host_pid(), std::process::id());
}
