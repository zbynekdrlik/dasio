use super::*;
use crate::gains::Keeper;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// One request on a connection of its own: the status code, the ETag and
/// the body.
fn http(at: SocketAddr, line: &str, more: &str, body: &str) -> (u16, String, Value) {
    let mut s = TcpStream::connect(at).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    write!(
        s,
        "{line} HTTP/1.1\r\nHost: t\r\nConnection: close\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n{more}\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut text = String::new();
    s.read_to_string(&mut text).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let code = head.split(' ').nth(1).unwrap().parse().unwrap();
    let etag = head.lines().find_map(|l| {
        l.split_once(": ")
            .filter(|(k, _)| k.eq_ignore_ascii_case("etag"))
    });
    (
        code,
        etag.map_or(String::new(), |(_, v)| v.to_string()),
        serde_json::from_str(body).unwrap_or(Value::Null),
    )
}

/// A bridge's API over real gains, its run loop played by a thread: read,
/// changed, refused and asked for its token over the network.
#[test]
fn the_api_reads_and_sets_the_running_gains_over_http() {
    let dir = std::env::temp_dir().join(format!("dasio-rig-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir); // left by a killed run
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = DeviceConfig::from_toml(&format!(
        "name = \"test-device\"\nmanufacturer = \"dasio\"\nmodel = \"dasio\"\n\
         sample_rate = 96000\nencoding = 24\nlatency_ns = 1000000\nblock = 64\n\
         state_file = '{}'\nrx = [\"TO 1\"]\ntx = [\"MAIN L\", \"MAIN R\"]\n",
        dir.join("state.toml").display()
    ))
    .unwrap();
    let keeper = Keeper::new(Ok(String::new()), 1, 2).unwrap();
    let live = Arc::new(Mutex::new(Live::new(keeper, vec![Some("player".into())])));
    let bridge = || Bridge {
        live: Arc::clone(&live),
        runner: Arc::new(Mutex::new(Status {
            state: RunState::Running,
            ..Status::default()
        })),
        driver: "Desk ASIO".into(),
        cfg: cfg.clone(),
        dir: dir.clone(),
        names: Mutex::default(),
        one: Mutex::default(),
    };
    assert_eq!(start(&dir, bridge()), Ok(None), "no rig.toml, no API");
    let token = dir.join("token");
    std::fs::write(
        dir.join(crate::rig::FILE),
        format!(
            "addr = \"127.0.0.1:0\"\nmachine = \"test-pc\"\ntoken_file = '{}'",
            token.display()
        ),
    )
    .unwrap();
    assert!(start(&dir, bridge()).unwrap_err().contains("`token_file`"));
    std::fs::write(&token, "\n").unwrap();
    assert!(start(&dir, bridge()).unwrap_err().contains("is empty"));
    std::fs::write(&token, "secret\n").unwrap();
    let at = start(&dir, bridge()).unwrap().unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let run_loop = {
        let (live, stop, path) = (Arc::clone(&live), Arc::clone(&stop), dir.join(gains::FILE));
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                {
                    let mut l = lock(&live);
                    l.file_read(std::fs::read_to_string(&path));
                    l.refresh(&[Some("player".into())], Instant::now());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        })
    };

    let (code, _, s) = http(at, "GET /api/status", "", "");
    assert_eq!(code, 200);
    assert_eq!((&s["app"], &s["contract"]), (&json!("dasio"), &json!(2)));
    assert_eq!(s["version"], crate::VERSION);
    assert_eq!(s["machine"]["name"], "test-pc");
    assert_eq!(s["switchable"], json!(false));
    assert_eq!(s["health"], "ok");
    assert_eq!(s["outputs"][0]["label"], "MAIN L");
    // A rename over Dante, kept in the state file, shows at the next read.
    let mut state = DeviceState::load_or_default(&cfg).unwrap();
    state.tx[0] = "DESK L".into();
    state.save(&cfg.state_file).unwrap();
    let (_, _, s) = http(at, "GET /api/status", "", "");
    assert_eq!(s["outputs"][0]["label"], "DESK L");
    let (code, etag, mut c) = http(at, "GET /api/config", "", "");
    assert_eq!((code, etag.is_empty()), (200, false));
    let (code, _, schema) = http(at, "GET /api/schema", "", "");
    assert_eq!(code, 200);
    let fields = &schema["properties"]["channels"]["properties"];
    assert_eq!(fields["02"]["title"], "02 MAIN R");
    assert_eq!(http(at, "GET /api/sources", "", "").2["errors"], json!([]));

    c["level_difference_db"] = json!(4.0);
    c["channels"]["02"]["follows"] = json!(true);
    let body = c.to_string();
    let match_only = format!("If-Match: {etag}\r\n");
    let both = format!("{match_only}Authorization: Bearer secret\r\n");
    assert_eq!(http(at, "PUT /api/config", &match_only, &body).0, 401);
    let (code, new_etag, got) = http(at, "PUT /api/config", &both, &body);
    assert_eq!((code, &got), (200, &c));
    assert_eq!(lock(&live).shown().from_asio, [0.0, 4.0]);
    assert_eq!(lock(&live).shown().to_asio, [-4.0]);
    assert_eq!(http(at, "PUT /api/config", &both, &body).0, 412, "stale");
    c["level_difference_db"] = json!(30);
    let both = format!("If-Match: {new_etag}\r\nAuthorization: Bearer secret\r\n");
    let (code, _, e) = http(at, "PUT /api/config", &both, &c.to_string());
    assert_eq!(code, 400);
    let e = e["error"].as_str().unwrap();
    assert!(e.starts_with("level_difference_db must be"), "{e}");
    let off = r#"{"state": "off"}"#;
    assert_eq!(http(at, "PUT /api/state", &both, off).0, 400);

    // The port is taken: said, the first one goes on.
    std::fs::write(
        dir.join(crate::rig::FILE),
        format!("addr = \"{at}\"\nmachine = \"test-pc\""),
    )
    .unwrap();
    assert!(start(&dir, bridge()).is_err());
    stop.store(true, Ordering::Relaxed);
    run_loop.join().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
