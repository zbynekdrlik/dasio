//! `dasio cpu-clock` as a user starts it.

use std::process::{Command, Output};

fn cpu_clock(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dasio"))
        .arg("cpu-clock")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn it_says_what_is_no_cpu() {
    let out = cpu_clock(&["--cpus", "0,x", "--seconds", "1"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        "dasio: not a CPU: x"
    );
}

#[test]
fn it_wants_the_cpus_and_the_time() {
    assert_eq!(cpu_clock(&["--cpus", "0"]).status.code(), Some(2));
    assert_eq!(cpu_clock(&["--seconds", "1"]).status.code(), Some(2));
}

/// The runner is AMD or Intel, whichever GitHub gives: a CPU that shows its
/// clock gets one line each, any other says so.
#[cfg(windows)]
#[test]
fn a_run_ends_with_a_line_per_cpu_or_the_reason() {
    let out = cpu_clock(&["--cpus", "0,1", "--seconds", "1"]);
    let (said, complained) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    if out.status.success() {
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), 2, "{said}");
        for (cpu, line) in lines.iter().enumerate() {
            let usual = line
                .strip_prefix(&format!("cpu-clock cpu {cpu}: usual "))
                .and_then(|l| l.split(' ').next())
                .and_then(|ghz| ghz.parse::<f64>().ok());
            assert!(usual.is_some_and(|ghz| (0.4..7.0).contains(&ghz)), "{line}");
        }
    } else {
        assert!(complained.contains("no RDPRU"), "{complained}");
    }
}
