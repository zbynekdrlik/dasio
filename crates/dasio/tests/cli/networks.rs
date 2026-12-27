//! The PC's networks (dasio#298) on a GitHub-hosted Windows runner: what
//! dasio reads of the firewall matches Windows' own cmdlets, and `dasio
//! pc-profile networks` answers for the runner's one network.

use std::process::Command;

use dasio::pc_profile::networks::{Legs, Scan};
use dasio::pc_profile::windows::networks::{
    group_rules, profiles_off, read_for, run_leg, service_program, shut_out,
};

use crate::pinned_dstack;

fn powershell(script: &str) -> String {
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .env_remove("PSModulePath")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// The runner's routed address (no packet is sent).
fn routed() -> std::net::Ipv4Addr {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
    s.connect("192.0.2.1:9").unwrap();
    match s.local_addr().unwrap().ip() {
        std::net::IpAddr::V4(ip) => ip,
        other => panic!("{other}"),
    }
}

#[test]
fn the_firewall_profiles_read_match_windows_active_store() {
    let off = powershell(
        "@(Get-NetFirewallProfile -PolicyStore ActiveStore | Where-Object { \"$($_.Enabled)\" -ne 'True' } | Sort-Object Name | ForEach-Object { $_.Name }) -join ','",
    );
    assert_eq!(profiles_off().unwrap().join(","), off);
}

#[test]
fn an_active_block_rule_of_the_group_is_counted_and_a_disabled_one_is_not() {
    assert!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted"),
        "this test adds firewall rules: a GitHub-hosted runner only"
    );
    let before = group_rules().unwrap();
    // Port 9 (discard) from a documentation address: nothing uses it.
    powershell(
        "$ErrorActionPreference = 'Stop'; foreach ($on in 'True', 'False') { [void](New-NetFirewallRule -DisplayName \"dasio ci $on\" -Group 'dstack Dante leg' -Direction Inbound -Action Block -Protocol UDP -LocalPort 9 -RemoteAddress 192.0.2.1 -Enabled $on) }",
    );
    let with = group_rules();
    powershell("Get-NetFirewallRule -DisplayName 'dasio ci *' | Remove-NetFirewallRule");
    assert_eq!(with.unwrap(), before + 1);
    assert_eq!(group_rules().unwrap(), before);
}

#[test]
fn a_program_is_shut_out_until_a_rule_lets_it_in() {
    assert!(
        std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted"),
        "this test adds a firewall rule: a GitHub-hosted runner only"
    );
    // No such file: nothing is let in for real. The rule's name is outside
    // `dasio ci *`, which the test above removes while this one runs.
    let exe = [r"C:\Program Files\dasio\dasio-ci-no-such.exe".to_string()];
    let blocks = powershell(
        "@(Get-NetFirewallProfile -PolicyStore ActiveStore | Where-Object { \"$($_.DefaultInboundAction)\" -ne 'Allow' }).Count",
    );
    assert_ne!(blocks, "0", "the runner's firewall lets everything in");
    assert_eq!(shut_out(&exe), Ok(exe.to_vec()));
    powershell(&format!(
        "$ErrorActionPreference = 'Stop'; [void](New-NetFirewallRule -Name dasio-ci-no-such -DisplayName 'dasio-ci-no-such' -Direction Inbound -Action Allow -Protocol UDP -Program '{}' -Profile Any)",
        exe[0]
    ));
    let with = shut_out(&exe);
    powershell("Remove-NetFirewallRule -Name dasio-ci-no-such");
    assert_eq!(with, Ok(Vec::new()));
    assert_eq!(shut_out(&exe), Ok(exe.to_vec()));
}

#[test]
fn a_service_s_program_is_read_without_its_arguments() {
    let dhcp = service_program("Dhcp").unwrap().to_lowercase();
    assert!(dhcp.ends_with(r"\system32\svchost.exe"), "{dhcp}");
    assert_eq!(service_program("dasio-no-such"), None);
}

#[test]
fn the_runner_is_a_one_network_pc_and_install_passes_it() {
    let ip = routed();
    let n = read_for(ip, Scan::InProcess).unwrap();
    assert_eq!(n.legs, Ok(Legs::One), "{n:?}");
    assert_eq!(n.leg, None);
    assert_eq!(n.self_heal, Ok(false));
    let out = Command::new(env!("CARGO_BIN_EXE_dasio"))
        .args(["pc-profile", "networks", "--ip", &ip.to_string()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert_eq!(
        stdout.trim_end(),
        format!("NETWORKS '{}': one network", n.adapter)
    );
}

#[test]
fn dstack_s_own_script_runs_and_its_findings_are_read() {
    let adapter = read_for(routed(), Scan::InProcess).unwrap().adapter;
    let script = pinned_dstack::script("dante-leg.ps1");
    // The runner has no mDNS cap and no self-heal task.
    let r = run_leg(&script, Legs::One.mode(), &adapter, true, 60).unwrap();
    assert_eq!(r.exit, Ok(1), "{r:?}");
    assert!(
        r.errors.iter().any(|e| e.starts_with("the mDNS cap ")),
        "{r:?}"
    );
    assert!(matches!(r.task, Some(Err(_))), "{r:?}");
    // An adapter that is not there: the script throws, and that is read too.
    let r = run_leg(&script, Legs::Two.mode(), "dasio 'no' such", false, 60).unwrap();
    assert_eq!(
        r.exit,
        Err("no network adapter named 'dasio 'no' such'".into())
    );
    assert_eq!(r.task, None);
}

#[test]
fn a_script_that_hangs_is_ended_at_the_limit() {
    let dir = std::env::temp_dir().join(format!("dasio-leg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("hang.ps1");
    std::fs::write(
        &script,
        "param($Mode, $InterfaceAlias) Start-Sleep -Seconds 120\n",
    )
    .unwrap();
    let start = std::time::Instant::now();
    let r = run_leg(&script, "check", "x", false, 3);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(r, Err("still running after 3 s, ended".into()));
    assert!(start.elapsed().as_secs() < 30);
}

#[test]
fn a_missing_script_is_an_error_not_silence() {
    // Cargo's target folder holds no dante-leg.ps1.
    let n = read_for(routed(), Scan::Whole).unwrap();
    let why = n.leg.unwrap().unwrap_err();
    assert!(why.contains("dante-leg.ps1 is not there"), "{why}");
}
