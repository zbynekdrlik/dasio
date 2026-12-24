//! What dasio's commands print and decide on a PC, in one test program
//! (dasio#334: each file directly in `tests/` links the whole crate again).
//! Tests that change their own process or the PC's devices stay apart, in
//! `pc_profile_cli.rs`.

mod cpu_clock;
mod dstack_scripts;
#[cfg(windows)]
mod networks;
mod nic_driver;
mod pinned_dstack;
#[cfg(windows)]
mod single_nic;
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
mod test_limit;
mod version;
