//! A test program may take 256 MB of data on Linux (dasio#339): a mutant
//! that allocates without end stops itself, not the machine.

#[test]
fn a_test_program_has_a_memory_limit() {
    let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
    let line = limits
        .lines()
        .find(|l| l.starts_with("Max data size"))
        .unwrap();
    let soft = line.split_whitespace().nth(3).unwrap();
    assert_eq!(soft, (256 << 20).to_string(), "{line}");
}
