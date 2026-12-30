---
paths:
  - ".cargo/mutants.toml"
  - ".github/workflows/ci.yml"
  - "crates/*/src/**/windows.rs"
  - "crates/asio-driver/src/driver/*.rs"
---

# The diff-scoped mutation gate (CI `mutation` job, 20 min)

- cargo-mutants mutates `#[cfg(windows)]` code too: on the Linux runner it is
  compiled out, so every such mutant is MISSED. Put Windows glue in its own
  `<module>/windows.rs` and add it to `exclude_globs` in
  `.cargo/mutants.toml` (cpu_sets, dasio#120); never an inline
  `#[cfg(windows)] mod windows { .. }` in a mutated file.
- The driver's child modules (`driver/worker.rs`, `driver/freeshape.rs`,
  `driver/spawn.rs`) are Windows-only like `driver.rs`, so each is in
  `exclude_globs` by file name: a new file under `driver/` needs its line too,
  or its mutants survive unseen on the Linux runner (dasio#269). Keep the
  decision in a portable module (`freerun.rs`) and the glue thin.
- A `while` walk over a buffer (`at += size`) hangs under its `*=`/`-=`
  mutants and the job is cancelled at 20 min with no log. Bound the loop by
  the most iterations the input allows (`for _ in 0..len.div_ceil(8)`).
  The same for a walk over a mask's bits: `cpus()`'s `while i < 64` ran
  forever under `i += 1` → `i *= 1` and an inverted bit test, and both
  mutation jobs of PR #200 died ("runner has received a shutdown
  signal"); it is `for i in 0..=64` now.
- `a | b` on masks that never overlap is an equivalent mutant (`^`): either
  compute the mask another way (one `range`) or add the function to the
  `replace \| with \^ in (...)` exclusion with the reason.
- Error-path tests assert the whole message: a `contains("size 0")` let a
  `||`-as-`&&` mutant through (it failed one check later, same words).
  Test edge checks at an offset > 0 too (`len - at` as `len + at`).
- The job runs in three shards (`--shard k/3 --sharding round-robin`): one
  runner tests 7 to 14 mutants a minute (104 took 15 min on PR #393, 141
  took 10 on PR #208). Count a large diff's mutants before pushing:
  `cargo mutants --list --in-diff <diff>` only parses, it builds nothing.
  Past ~100 a shard, add a shard rather than raising the timeout.
- A wait's `now >= end` hangs under `<` for the 300 s limit and fails the job
  as TIMEOUT: leave the loop by `within.checked_sub(start.elapsed())`, which
  has nothing to mutate (`rig::apply`, PR #393).
