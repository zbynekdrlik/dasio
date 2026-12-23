#!/usr/bin/env bash
# Runs a test program with at most 256 MB of data (dasio#339): cargo's runner on Linux (.cargo/config.toml), so also
# under nextest, cargo-mutants and CI. A mutant that allocates without end stops with "memory allocation of N bytes
# failed" instead of taking the machine's memory; dasio's own tests need 90 MB with 16 threads.
set -euo pipefail
ulimit -d 262144
exec "$@"
