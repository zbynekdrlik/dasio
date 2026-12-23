#!/usr/bin/env bash
# Runs a test program with at most 256 MB of data (dasio#339): cargo's runner on Linux (.cargo/config.toml), so also
# under nextest, cargo-mutants, CI and `cargo run`. A mutant that allocates without end stops with "memory allocation
# of N bytes failed" instead of taking the machine's memory. The limit counts reserved data, not only used: dasio's
# library tests need about 160 MB of it with 16 threads (90 MB used), and more than 256 MB from about 48 threads on.
set -euo pipefail
ulimit -d 262144
exec "$@"
