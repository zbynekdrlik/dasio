//! The PC's shared Dante name service in the check (dasio#361).

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use super::*;
use crate::pc_profile::hub::{READ_WAIT, STATUS_AT, check, read};

/// A hub that is well, cut down from the songs PC's (25.12.2026).
pub(super) const WELL: &str =
    r#"{"app":"dmdns","health":"ok","line":"1 device link (dasio-x)","version":"1.0.4"}"#;

fn pc(hub: Result<&str, &str>) -> Pc {
    Pc {
        hub: Some(hub.map(Into::into).map_err(Into::into)),
        ..Default::default()
    }
}

/// What the check finds on a PC of `profile` with the hub `hub`.
fn found(profile: &str, hub: Result<&str, &str>) -> Option<String> {
    let p = parse(&format!("name = \"x\"\n{profile}")).unwrap();
    check(&p, &pc(hub)).map(|pr| {
        assert!(!pr.must && pr.why.contains("dasio#361"), "{pr:?}");
        assert!(pr.what.contains("dmdns"), "{pr:?}");
        pr.found
    })
}

const DANTE: &str = "nic_guid = \"{65CC9138-0000-0000-0000-000000000000}\"\n";

#[test]
fn a_well_hub_is_no_problem() {
    assert_eq!(found(DANTE, Ok(WELL)), None);
}

#[test]
fn a_missing_hub_and_one_that_is_not_well_are_named() {
    assert_eq!(
        found(DANTE, Err("connection refused")).as_deref(),
        Some("no answer (connection refused)")
    );
    // Its counts are not in the text: the service logs a problem again only
    // when its text changes.
    for (health, words) in [("bad", "health bad"), ("warn", "health warn")] {
        let text = WELL.replace("\"ok\"", &format!("\"{health}\""));
        assert_eq!(found(DANTE, Ok(&text)).as_deref(), Some(words));
    }
    assert_eq!(
        found(DANTE, Ok(r#"{"app":"dmdns"}"#)).as_deref(),
        Some("health not told")
    );
    assert_eq!(
        found(DANTE, Ok(r#"{"app":"other","health":"ok"}"#)).as_deref(),
        Some("other answers there")
    );
    for text in ["<html>", "[]", r#"{"health":"ok"}"#] {
        assert_eq!(
            found(DANTE, Ok(text)).as_deref(),
            Some("another program answers there"),
            "{text}"
        );
    }
}

#[test]
fn a_profile_without_a_dante_nic_asks_nobody() {
    let p = parse("name = \"x\"\n").unwrap();
    let r = pc(Err("connection refused"));
    assert!(check(&p, &r).is_none());
    assert_eq!(r.hub_reads.get(), 0);
}

#[test]
fn the_check_runs_it() {
    let p = parse(&format!("name = \"x\"\n{DANTE}")).unwrap();
    let hubs = |r: &Pc| {
        crate::pc_profile::check(&p, r)
            .iter()
            .filter(|pr| pr.what.contains("dmdns"))
            .count()
    };
    assert_eq!(hubs(&pc(Err("connection refused"))), 1);
    assert_eq!(hubs(&Pc::default()), 0);
}

/// One connection taken on `l`; nobody comes for 5 s: the test ends.
fn accept(l: &TcpListener) -> TcpStream {
    l.set_nonblocking(true).unwrap();
    let end = Instant::now() + LONG;
    loop {
        match l.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false).unwrap();
                return s;
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                assert!(Instant::now() < end, "nobody asked");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("{e}"),
        }
    }
}

/// A server of one connection on this PC: it reads the request, sends
/// `parts` one after another and closes after `hold`. Its address, and the
/// request it read.
fn serve(
    parts: Vec<&'static str>,
    hold: Duration,
) -> (SocketAddr, std::thread::JoinHandle<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let t = std::thread::spawn(move || {
        let mut s = accept(&l);
        let mut asked = Vec::new();
        let mut buf = [0u8; 512];
        while !asked.ends_with(b"\r\n\r\n") {
            let n = s.read(&mut buf).unwrap();
            assert_ne!(n, 0, "the request ended early");
            asked.extend_from_slice(&buf[..n]);
        }
        for p in parts {
            // The reader may be gone: its limit is what some tests check.
            let _ = s.write_all(p.as_bytes());
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(hold);
        String::from_utf8(asked).unwrap()
    });
    (at, t)
}

const LONG: Duration = Duration::from_secs(5);

#[test]
fn a_status_is_read_over_this_pc_s_own_address() {
    let parts = vec![
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n",
        "\r\n{\"app\":",
        "\"dmdns\"}",
    ];
    let (at, server) = serve(parts, Duration::ZERO);
    assert_eq!(read(at, LONG), Ok("{\"app\":\"dmdns\"}".to_string()));
    let asked = server.join().unwrap();
    assert!(asked.starts_with("GET /api/status HTTP/1.0\r\n"), "{asked}");
    assert!(
        SocketAddr::from(STATUS_AT).ip().is_loopback(),
        "asked on this PC only"
    );
}

#[test]
fn an_answer_that_is_no_status_says_what_it_was() {
    let refused = |parts: Vec<&'static str>| {
        let (at, server) = serve(parts, Duration::ZERO);
        let got = read(at, LONG);
        server.join().unwrap();
        got
    };
    assert_eq!(
        refused(vec!["HTTP/1.1 404 Not Found\r\n\r\nno"]),
        Err("HTTP/1.1 404 Not Found".to_string())
    );
    assert_eq!(
        refused(vec!["hello"]),
        Err("no HTTP answer there".to_string())
    );
    assert_eq!(refused(vec![]), Err("no HTTP answer there".to_string()));
}

#[test]
fn a_hub_that_is_not_there_or_never_answers_costs_a_bounded_time() {
    // A port nobody listens on any more.
    let gone = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    assert!(read(gone, READ_WAIT).is_err());
    // A server that goes on sending: the limit is for all of it.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let mut s = accept(&l);
        for _ in 0..200 {
            if s.write_all(b"x").is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    let start = Instant::now();
    let got = read(at, Duration::from_millis(300));
    let took = start.elapsed();
    server.join().unwrap();
    assert_eq!(got, Err("no whole answer within 300 ms".to_string()));
    assert!(took < Duration::from_secs(2), "{took:?}");
}

#[test]
fn an_answer_of_64_kb_is_read_and_a_longer_one_cut() {
    let answer = |rest: usize| {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut s = accept(&l);
            let mut asked = [0u8; 512];
            assert_ne!(s.read(&mut asked).unwrap(), 0);
            let head = b"HTTP/1.1 200 OK\r\n\r\n";
            s.write_all(head).unwrap();
            // Alone, so that no later read ends at a whole number of blocks.
            std::thread::sleep(Duration::from_millis(50));
            let _ = s.write_all(&vec![b'x'; rest - head.len()]);
        });
        let got = read(at, LONG);
        server.join().unwrap();
        got.map(|text| text.len())
    };
    assert_eq!(answer(64 * 1024), Ok(64 * 1024 - 19));
    assert_eq!(
        answer(64 * 1024 + 1),
        Err("more than 64 KB: no status".to_string())
    );
    assert_eq!(
        answer(1024 * 1024),
        Err("more than 64 KB: no status".to_string())
    );
}

#[test]
fn a_connection_the_other_side_breaks_off_says_so() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let s = accept(&l);
        // Closed with the request unread: a reset, no end of an answer.
        std::thread::sleep(Duration::from_millis(100));
        drop(s);
    });
    let why = read(at, LONG).unwrap_err();
    server.join().unwrap();
    assert!(
        !why.contains("within") && !why.contains("no HTTP answer"),
        "{why}"
    );
}
