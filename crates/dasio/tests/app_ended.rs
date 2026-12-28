//! An app that ends without letting go of the driver (dasio#351).
#![cfg(windows)]

use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;

use dasio::run::app_ended::AppWatch;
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
    assert_eq!(watch.look(&device), Some(app.id()));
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
    assert_eq!(AppWatch::default().look(&device), Some(pid));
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
