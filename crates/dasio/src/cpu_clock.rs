//! `dasio cpu-clock --cpus <n,n,..> --seconds <s>`: does the CPU hold its
//! clock under the DAW? A CPU that takes one chip's clock down for 100 ms
//! makes every program on it slower at once, and no trace of who ran shows
//! it (dasio#22, FOH). Run it beside a playing set, on the DAW's own CPUs:
//! it wakes for microseconds, a hundred times a second.

use std::fmt;

#[cfg(windows)]
pub mod windows;

/// Below this share of its usual clock a CPU is in a drop.
const DROP: f64 = 0.92;

/// The mean clock of a CPU over `ms` milliseconds of a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub ms: f64,
    pub ghz: f64,
}

/// A core's two clock counters, read together: the clocks it really ran,
/// and those at its base rate. Both stand still while the core sleeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counters {
    pub real: u64,
    pub base: u64,
}

impl Counters {
    /// The clock since `before` as a multiple of the base rate. None when the
    /// core slept all along, or a counter went back: a virtual CPU moved to
    /// another core.
    pub fn since(self, before: Self) -> Option<f64> {
        let real = self.real.checked_sub(before.real)?;
        let base = self.base.checked_sub(before.base)?;
        (base > 0).then(|| real as f64 / base as f64)
    }
}

/// What a run found on one CPU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuClock {
    pub usual_ghz: f64,
    pub lowest_ghz: f64,
    pub drops: u32,
    pub total_ms: f64,
    pub longest_ms: f64,
}

/// The run's samples in time order; none without a sample.
pub fn cpu_clock(samples: &[Sample]) -> Option<CpuClock> {
    let mut clocks: Vec<f64> = samples.iter().map(|s| s.ghz).collect();
    clocks.sort_by(f64::total_cmp);
    let usual_ghz = *clocks.get(clocks.len() / 2)?;
    let mut found = CpuClock {
        usual_ghz,
        lowest_ghz: clocks[0],
        drops: 0,
        total_ms: 0.0,
        longest_ms: 0.0,
    };
    let low = |s: &Sample| s.ghz < DROP * usual_ghz;
    for drop in samples
        .chunk_by(|a, b| low(a) == low(b))
        .filter(|run| low(&run[0]))
    {
        let ms: f64 = drop.iter().map(|s| s.ms).sum();
        found.drops += 1;
        found.total_ms += ms;
        found.longest_ms = found.longest_ms.max(ms);
    }
    Some(found)
}

impl fmt::Display for CpuClock {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "usual {:.2} GHz, lowest {:.2} GHz, drops {} ({:.0} ms together, longest {:.0} ms)",
            self.usual_ghz, self.lowest_ghz, self.drops, self.total_ms, self.longest_ms
        )
    }
}

/// `8,18,28` as CPU numbers.
pub fn cpus(list: &str) -> Result<Vec<usize>, String> {
    list.split(',')
        .map(|c| c.trim().parse().map_err(|_| format!("not a CPU: {c}")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 ms samples of these clocks.
    fn run(ghz: &[f64]) -> Vec<Sample> {
        ghz.iter().map(|&ghz| Sample { ms: 10.0, ghz }).collect()
    }

    #[test]
    fn a_drop_is_a_stretch_well_under_the_usual_clock() {
        // Two samples, then four, of a CPU that otherwise runs at 5 GHz.
        let clocks = [
            5.0, 5.0, 3.2, 4.0, 5.0, 5.0, 5.0, 4.1, 3.9, 3.5, 4.2, 5.0, 5.0, 5.0, 5.0,
        ];
        let found = cpu_clock(&run(&clocks)).unwrap();
        assert_eq!(
            found,
            CpuClock {
                usual_ghz: 5.0,
                lowest_ghz: 3.2,
                drops: 2,
                total_ms: 60.0,
                longest_ms: 40.0,
            }
        );
        assert_eq!(
            found.to_string(),
            "usual 5.00 GHz, lowest 3.20 GHz, drops 2 (60 ms together, longest 40 ms)"
        );
    }

    #[test]
    fn a_clock_that_breathes_a_little_has_no_drop() {
        // The first chip on FOH: 5.3 GHz with dips of a few percent, here
        // down to the limit itself.
        let limit = DROP * 5.0;
        let found = cpu_clock(&run(&[5.0, 4.8, 5.1, limit, 5.0])).unwrap();
        assert_eq!((found.drops, found.total_ms), (0, 0.0));
        assert_eq!((found.usual_ghz, found.lowest_ghz), (5.0, limit));
    }

    #[test]
    fn a_drop_lasts_as_long_as_its_samples() {
        let mut samples = run(&[5.0, 5.0, 3.0, 5.0, 5.0]);
        samples[2].ms = 37.5;
        let found = cpu_clock(&samples).unwrap();
        assert_eq!((found.total_ms, found.longest_ms), (37.5, 37.5));
    }

    #[test]
    fn the_clock_is_the_ratio_of_the_two_counters() {
        let at = |real, base| Counters { real, base };
        assert_eq!(at(1_500, 2_100).since(at(1_000, 1_700)), Some(1.25));
        // Asleep, and a counter that went back.
        assert_eq!(at(1_000, 1_700).since(at(1_000, 1_700)), None);
        assert_eq!(at(999, 2_100).since(at(1_000, 1_700)), None);
        assert_eq!(at(1_500, 1_699).since(at(1_000, 1_700)), None);
    }

    #[test]
    fn no_sample_no_answer() {
        assert_eq!(cpu_clock(&[]), None);
    }

    #[test]
    fn cpus_are_numbers_between_commas() {
        assert_eq!(cpus("8, 18,28"), Ok(vec![8, 18, 28]));
        assert_eq!(cpus("8,x"), Err("not a CPU: x".into()));
        assert_eq!(cpus(""), Err("not a CPU: ".into()));
    }
}
