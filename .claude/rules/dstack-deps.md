---
paths:
  - "crates/dasio/Cargo.toml"
  - "crates/dasio/src/place.rs"
  - "crates/dasio/src/run.rs"
  - "crates/dasio/src/start.rs"
  - "scripts/install.ps1"
---

# dstack dependencies and the device's place

- `dstack-endpoint` brings cpal, which on Linux is built with ALSA's headers:
  the CI's Linux jobs install `libasound2-dev`, and so must a Linux computer
  that builds dasio (since 1.0.41, dasio#117).
- `DeviceConfig`'s `arc_port`, `cmc_port`, `flows_port` and `process_id` are
  plain `u16` with serde defaults: "absent" is visible only in the TOML
  text. `place::device_config` reads the table for that.
- Any one of those four keys in a PC's config turns the slot pick off for
  that instance. To let a PC pick (mbc beside ConMon), remove all four
  lines from its config at deploy.
- `iface = "<alias>"` in a device.toml (dasio's own key, dtray's settings page writes it, dstack#246) wins over `--ip`/`--iface`; `place::device_config` removes it before dstack's `DeviceConfig` (deny_unknown_fields) reads the file.
- `--iface` names the Windows interface alias (if-addrs' FriendlyName),
  compared exactly. `install.ps1` matches it with `-ceq`, never
  `-InterfaceAlias`, which takes wildcards and ignores case.
- `--iface` takes the interface's address only when it is not link-local: at boot Windows puts APIPA (169.254.x.y) on a DHCP NIC until the lease comes, and a device started on it was unreachable until a manual restart (dsg, 15.11.2026, dasio#121). The service keeps waiting and logs "only its link-local address"; after `place::LINK_LOCAL_AFTER` (60 s) without a lease it takes the link-local address with a WARN (a Dante network without DHCP). `--ip 169.254.x.y` and `dasio run` take it at once.
- While the device runs, the service watches its place's address every 0.5 s (`place::moved_to`, dasio#287): the one routable address of its interface, when it is not the one it runs on (the lease after a link-local start, a new lease after a replug) ends the service with an error naming both addresses, and the SCM's recovery action (`restart/2000`) starts it on the new one. A link-local address is never a move target, nor one of several routable addresses; `--ip` never moves. A panic of the watch stops the device with an error too (else the service would not hear a Stop). alex-nb 11.12.2026: the USB NIC appeared after the 60 s wait with only APIPA, the device took it and stayed unreachable for 10 min.

- **A lost packet is asked for again only from 3 ms of receive latency on** (dstack v1.11.0, dstack issue 753), and only of a dstack
  sender by unicast: a loss from a Dante card of another maker (the hall's Yamaha) stays a hole, and so does any loss on a device
  under 3 ms (FOH: 1 ms). A latency raised over 3 ms counts from the device's next start. From
  v1.11.1 on the question and the reply carry the sound's DSCP (else they wait behind other traffic in the NDIS filter); the
  reply's is the sender's dstack. Read from outside: dcontroller
  `/api/history/<device>` `resend[]` (`recovered` beside `missing`). Never raise a latency for it (the owner's subject).

## Checking a device's audio from outside (sine checker)

- Read levels first: dcontroller `GET /api/meters/<device>` gives each TX/RX channel's dBFS (~1 s frames), for dstack devices too.
- `check <rx> sine <hz>` works only on dstack-dev's Unix control socket: dstack-dev on Windows has none. Run it on dev1 (Dante VLAN `enp38s0.70`) with `--clock dsync` (dev1's dsync follows the FOH card; `--clock system` makes every packet late, no sudo for 319/320).
- Subscribe 2 channels at most. A 16-channel test receiver ran band-asio-dante out of TX flows ("No more flows (Tx)").
- Two channels on separate flows separate the cases: a sender stall breaks both, a receiver's own lateness only one (dev1 runs at normal priority).
- Live's Preferences Test Tone switches off when the Settings window closes.
- `install.ps1` brings `dmdns` (the PC's one Dante name service, dasio#361) before it
  touches the instance: missing, older or not running = `dmdns.exe service install`
  (a new one with `--machine <the PC profile's name>`, an update keeps its options),
  same or newer and running = left alone, because a start anew takes the names
  of ALL the PC's dstack apps down. `uninstall.ps1` leaves it. On songs-snv no other
  program may use UDP 5353 on the Dante leg, so without it the device has no name there.
  A device looks for the hub at its start only: the PC profile check names one that
  runs without it (restart its service). Never an SCM dependency of `dasio-N` on
  `dmdns`: Windows then refuses the hub's own update (its stop, error 1051).
- `install.ps1` swaps `dtray.exe` and starts a running dtray anew in its session (from 1.0.5, dasio#357; before it, end it and start the new one with the MCP App tool: a window program never starts from the Shell). `dtray --settings` opens the per-instance settings window (dstack#246); on dsg it can open behind Process Lasso's licence reminder, so bring it up with the App tool's `switch` (`dasio Settings`) before a snapshot, and close it with Cancel (Apply restarts `dasio-N`). Its Apply writes device.toml through an elevated helper, restarts `dasio-N` and leaves `dtray-apply.result` in the instance folder.
- A device out of Dante discovery while its flows run on: read `mdns.top` in its
  5-minute status line. Only its own address there = its socket no longer gets the
  group 224.0.0.251 (dsg, whenever its second card's link came up, 26.12.2026,
  dasio#372; the switch was not it). From dstack v1.1.6 the socket's owner, the device
  or `dmdns`, asks, opens it again and shows `mdns_deaf_s`. A restart of the PC with that link up helped too.
  A second card's link-up alone does not do it: 40 link-ups of songs-snv's Wi-Fi beside sockets that had joined once, 20 of
  them with a new `Public` network profile, cost no packet (29.12.2026). Do not repeat that test; what is left is the bridge's own second port.
  The repair was tried on an installed PC (songs-snv, 29.12.2026): a firewall rule that blocks inbound UDP to local port 5353 on
  the Dante card makes the socket deaf; opened again after 68 s, line in `C:\ProgramData\dstack\dmdns\dmdns.log`.
- The same symptom has a second cause: no inbound firewall rule for `dmdns.exe` on a PC whose firewall blocks by
  default (`dmdns service install` makes it from dstack 1.4.1 on; dasio 1.0.19 to 1.0.24 made one of its own, dasio#372). The sign: after dcontroller's own start the device
  comes into its list up to half a minute after all others, while its flows run on. To tell the causes apart use
  `pktmon` (filter UDP 5353): `INET: receive inspection` is the firewall. A listening PowerShell script cannot: Windows
  answers its first bind with a Block rule for `powershell.exe`.

- **Connected everywhere, and the hall hears nothing** (dasio#408, dstack issue 744): a hardware receiver names a port two
  higher at each new subscription, and the Dante filter before dstack 1.8.1 dropped what went above 14591. Only a PC with
  two networks has that filter. Its way back is the firewall as exported before (`netsh advfirewall export`), never the
  older `dante-leg.ps1`. A device with an older dstack reads the 1.8.1 rule as `open`; the filter works all the same.

## Moving the dstack tag

- Move all six dstack git deps together and update the lock for those packages only: `cargo update -p dstack -p dstack-audio-io -p dstack-asio -p dlink -p dstack-endpoint -p dstack-resample` (a lock refresh, not a build). Then read the tag's CHANGELOG "Consumers" line and port the API it names.
- Push the move only when the release holds its files (`gh release view <tag> -R zbynekdrlik/dstack --json assets`, `dtray-*-windows-x86_64.exe`): the tag comes about 15 minutes earlier, and the `bundle` job downloads dtray from it.
- The CHANGELOG does not name every API change: also diff the tags' `pub` lines in cargo's git cache (`git -C ~/.cargo/git/db/dstack-* diff <old sha> <new sha> -- crates | grep -E '^[-+]\s*pub '`, the shas from Cargo.lock) and grep dasio for each changed item, struct literals included. v0.6.211 gave `stream::Timing` two fields, unnamed there, and two test literals stopped compiling (0.1.157, dev run 44941042658); build it with `Timing::new` or `Timing::of`.
- Write a dstack issue as "dstack issue N" in commit messages, never "#N": the commit gate reads a bare "#N" as a dasio ticket and refuses the commit when that number does not exist here (0.1.108, dstack issue 325).

## Tests are a dstack test run (dasio#167)

- `.cargo/config.toml` sets `DSTACK_TEST_LOOPBACK=1` for every process cargo runs (tests, nextest, cargo-mutants, `cargo run`). dstack then serves a device on loopback only and refuses a site address unless `DSTACK_LIVE_TEST=1`; `place::address` takes the same rule (`address_for`), so `dasio run --ip 127.0.0.1` works under cargo and nowhere else (production refuses loopback).
- A test that starts a device (the e2e test's `dasio run` children inherit the variable) uses 127.0.0.1, never the routed address: on dev1 that put test mDNS on the LAN next to FOH's Dante leg (dasio#127). The one exception is CI's `scripts/ci-service-test.ps1`: it installs the real SCM service (no cargo, so no variable; production refuses loopback) on the runner's routed address, on a GitHub runner's network, outside `mdns_watch`'s window.
- The Windows CI test job runs the suite under `scripts/mdns_watch.py --require-loopback`: Dante mDNS (`_netaudio`) heard from the runner's routed address fails the job; the devices' announcements on 127.0.0.1 and a control query of its own must be heard.
- dstack v0.6.165+: `spin_no_yield_tail` (DeviceConfig, default false) stays OFF in every dasio config until dstack says the dstack issue 351 soak passed and flips the default.
- A stock Dante transmitter can leave out single packets of a flow asked at 4 frames a packet (dstack's default for one whose
  record names no size): `RX packets missing ... gaps=1 frames=4 socket_drops=0` from one transmitter every few minutes, the
  other flows clean (FOH 28.12.2026, 12 in 97 minutes; the same at another card, iemmixer issue 175). `rx_fpp_override =
  { "<its name>" = 8 }` at the top of `device.toml`, no latency change while it fits the playout; then 0 in 4 h 24 min
  (the flow was asked for anew at that moment, so which of the two cured it is not separated).
- A dstack program that is a PC's main sound (`dsend` on songs-snv, dstack issue 734) needs `main_audio(true)` and an
  elevated start: the service MMCSS is off on every dasio PC, so Windows raises no thread by itself. Started unelevated it
  cannot mark its packets either: it needs a QoS policy for its name (DSCP 46).
- Every receiver at SNV has a gap of about 0.09 s when the PTP leader changes to one with another time base; a stage
  device put back into a wrong port did it. Look at the leader before you look for a cause on the PC.
