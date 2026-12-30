//! Finds the fastest engine settings by measuring them.
//!
//! This crate decides what to try and what wins. The caller runs the engine.

mod records;

pub use records::{ImageRecord, ImageRun, Record, Records, key};

use backbone_schemas::Cpu;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Length of a typical answer, for weighing reading speed against writing speed.
const TYPICAL_ANSWER: f64 = 200.0;
/// A change has to save at least this share of the time. Smaller gains are within the noise.
const WORTHWHILE: f64 = 0.05;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    /// Whether the model runs on the GPUs the planner chose. Otherwise it runs on the CPU.
    pub gpu: bool,
    /// `None` leaves the number to the engine.
    pub threads: Option<u32>,
    #[serde(default, skip_serializing_if = "Experts::is_planned")]
    pub experts: Experts,
}

/// Where the experts are, for a mixture-of-experts model that is partly in RAM.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Experts {
    /// Where the planner puts them. Also for every other model.
    #[default]
    Planned,
    /// Those of this many layers are in RAM.
    LayersInRam(u32),
    /// All are in RAM, and the engine copies the ones in use to the card.
    Cached,
}

impl Experts {
    fn is_planned(&self) -> bool {
        *self == Experts::Planned
    }
}

impl fmt::Display for Setup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.gpu { "the GPU" } else { "the CPU" })?;
        if let Some(n) = self.threads {
            write!(f, " with {n} threads")?;
        }
        match self.experts {
            Experts::Planned => Ok(()),
            Experts::LayersInRam(n) => write!(f, ", {n} layers in RAM"),
            Experts::Cached => write!(f, ", expert cache"),
        }
    }
}

/// One answer, as the engine timed it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub prompt_seconds: f64,
    pub tokens_per_second: f64,
}

/// The answers of one session, in order. The first one after loading is often slower.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session(pub Vec<Sample>);

impl Session {
    /// Average time for a question and a typical answer, counting the slow first one.
    pub fn seconds_per_answer(&self) -> f64 {
        let total: f64 = self.0.iter().map(|s| s.prompt_seconds + TYPICAL_ANSWER / s.tokens_per_second).sum();
        total / self.0.len() as f64
    }

    /// Median writing speed once the engine has warmed up.
    pub fn tokens_per_second(&self) -> f64 {
        let warm = if self.0.len() > 1 { &self.0[1..] } else { &self.0 };
        let mut speeds: Vec<f64> = warm.iter().map(|s| s.tokens_per_second).collect();
        speeds.sort_by(f64::total_cmp);
        let mid = speeds.len() / 2;
        match speeds.len() % 2 {
            0 => (speeds[mid - 1] + speeds[mid]) / 2.0,
            _ => speeds[mid],
        }
    }
}

/// What to measure. The first entry is what Backbone would do without tuning.
///
/// `cpu_too` is false for cards with their own memory: the model may not fit in RAM, and the card
/// is faster.
pub fn candidates(cpu: &Cpu, gpu: bool, cpu_too: bool) -> Vec<Setup> {
    let mut out = Vec::new();
    if gpu {
        out.push(Setup { gpu: true, ..Default::default() });
    }
    if !gpu || cpu_too {
        out.push(Setup::default());
        let cores = cpu.physical_cores.unwrap_or(cpu.logical_cores);
        let mut threads: Vec<u32> =
            [cpu.performance_cores, Some(cores / 2), Some(cores * 3 / 4)].into_iter().flatten().collect();
        threads.sort_unstable();
        threads.dedup();
        threads.retain(|n| *n > 0 && *n < cores);
        out.extend(threads.into_iter().map(|n| Setup { threads: Some(n), ..Default::default() }));
    }
    out
}

/// The same for a model with the experts of `layers` layers in RAM. The planner counts high, so a few more
/// layers may fit on the card. `all_in_ram` says whether the RAM can hold all experts, which the cache
/// needs.
pub fn split_candidates(layers: u32, all_in_ram: bool) -> Vec<Setup> {
    let on_gpu = |experts| Setup { gpu: true, threads: None, experts };
    let fewer = [2, 4].into_iter().filter(|n| *n < layers).map(|n| Experts::LayersInRam(layers - n));
    let cached = all_in_ram.then_some(Experts::Cached);
    [Experts::Planned].into_iter().chain(fewer).chain(cached).map(on_gpu).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub setup: Setup,
    /// Sessions of the chosen setup.
    pub sessions: Vec<Session>,
    /// Share of the time saved over the untuned setup, from the two closest sessions. Zero when
    /// the untuned setup stays, and `None` when that one could not run.
    pub saved: Option<f64>,
    /// A setup that won the first round but not clearly the second.
    pub unconfirmed: Option<Setup>,
}

/// Measures every candidate once, then the best one and the untuned one again.
///
/// `measure` runs one session. An error only rules out that candidate.
pub fn tune(
    candidates: &[Setup],
    measure: &mut dyn FnMut(&Setup) -> Result<Session, String>,
) -> Result<Outcome, String> {
    let untuned = *candidates.first().ok_or("there is nothing to measure")?;
    let mut first_error = None;
    let mut results: Vec<(Setup, Session)> = Vec::new();
    for c in candidates {
        match measure(c) {
            Ok(s) => results.push((*c, s)),
            Err(e) => first_error = first_error.or(Some(e)),
        }
    }
    let Some(best) =
        results.iter().min_by(|a, b| a.1.seconds_per_answer().total_cmp(&b.1.seconds_per_answer())).cloned()
    else {
        return Err(first_error.unwrap_or_else(|| "nothing could be measured".into()));
    };
    let Some(before) = results.iter().find(|r| r.0 == untuned).cloned() else {
        return Ok(Outcome { setup: best.0, sessions: vec![best.1], saved: None, unconfirmed: None });
    };
    let stay = |sessions, unconfirmed| Outcome { setup: untuned, sessions, saved: Some(0.0), unconfirmed };
    if best.0 == untuned {
        return Ok(stay(vec![before.1], None));
    }
    // The order is reversed, so a computer that slows down as it warms up favours neither.
    let best_again = measure(&best.0)?;
    let before_again = measure(&untuned)?;
    let saved =
        |before: &Session, after: &Session| 1.0 - after.seconds_per_answer() / before.seconds_per_answer();
    let saved = saved(&before.1, &best.1).min(saved(&before_again, &best_again));
    Ok(if saved >= WORTHWHILE {
        Outcome { setup: best.0, sessions: vec![best.1, best_again], saved: Some(saved), unconfirmed: None }
    } else {
        stay(vec![before.1, before_again], Some(best.0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPU: Setup = Setup { gpu: true, threads: None, experts: Experts::Planned };
    const CPU: Setup = Setup { gpu: false, ..GPU };
    const FOUR: Setup = Setup { threads: Some(4), ..CPU };

    fn session(prompt_seconds: f64, tokens_per_second: f64) -> Session {
        Session(vec![Sample { prompt_seconds, tokens_per_second }; 4])
    }

    fn laptop() -> Cpu {
        Cpu {
            name: "test".into(),
            physical_cores: Some(14),
            logical_cores: 18,
            performance_cores: Some(4),
            features: vec![],
        }
    }

    #[test]
    fn candidates_depend_on_the_hardware() {
        let all = candidates(&laptop(), true, true);
        assert_eq!(all[..3], [GPU, CPU, FOUR]);
        assert_eq!(all[3..].iter().map(|c| c.threads.unwrap()).collect::<Vec<_>>(), [7, 10]);
        assert_eq!(candidates(&laptop(), true, false), [GPU]);
        assert_eq!(candidates(&laptop(), false, true)[0], CPU);
        let small = Cpu { physical_cores: None, logical_cores: 1, performance_cores: None, ..laptop() };
        assert_eq!(candidates(&small, false, true), [CPU]);
        let words = |all: Vec<Setup>| all.iter().map(Setup::to_string).collect::<Vec<_>>();
        let split = words(split_candidates(30, true));
        assert_eq!(
            split,
            ["the GPU", "the GPU, 28 layers in RAM", "the GPU, 26 layers in RAM", "the GPU, expert cache"]
        );
        assert_eq!(words(split_candidates(2, false)), ["the GPU"]);
    }

    #[test]
    fn earlier_results_can_still_be_read() {
        let old: Setup = serde_json::from_str(r#"{"gpu":true,"threads":null}"#).unwrap();
        assert_eq!(old, GPU);
        assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"gpu":true,"threads":null}"#);
        let new = Setup { experts: Experts::LayersInRam(26), ..GPU };
        assert_eq!(serde_json::from_str::<Setup>(&serde_json::to_string(&new).unwrap()).unwrap(), new);
    }

    #[test]
    fn slow_reading_can_outweigh_fast_writing() {
        let o = tune(&[GPU, CPU], &mut |s| Ok(if s.gpu { session(3.0, 50.0) } else { session(0.2, 45.0) }));
        assert_eq!(o.unwrap().setup, CPU);
    }

    #[test]
    fn a_small_or_unrepeated_gain_changes_nothing() {
        let o = tune(&[GPU, CPU], &mut |s| Ok(session(0.0, if s.gpu { 50.0 } else { 51.0 }))).unwrap();
        assert_eq!((o.setup, o.saved, o.sessions.len()), (GPU, Some(0.0), 2));
        // Faster the first time, slower the second.
        let mut runs = 0;
        let o = tune(&[GPU, CPU], &mut |s| {
            runs += 1;
            Ok(session(
                0.0,
                if s.gpu {
                    50.0
                } else if runs == 2 {
                    80.0
                } else {
                    40.0
                },
            ))
        });
        let o = o.unwrap();
        assert_eq!((o.setup, o.unconfirmed), (GPU, Some(CPU)));
    }

    #[test]
    fn a_setup_that_fails_is_left_out() {
        let broken_gpu = |s: &Setup| if s.gpu { Err("driver".to_string()) } else { Ok(session(0.1, 40.0)) };
        let o = tune(&[GPU, CPU], &mut { broken_gpu }).unwrap();
        assert_eq!((o.setup, o.saved), (CPU, None));
        assert_eq!(tune(&[GPU], &mut { broken_gpu }).unwrap_err(), "driver");
    }

    #[test]
    fn the_slow_first_answer_counts_for_time_but_not_for_speed() {
        let s = |t| Sample { prompt_seconds: 1.0, tokens_per_second: t };
        let session = Session(vec![s(10.0), s(50.0), s(40.0), s(20.0)]);
        assert_eq!(session.tokens_per_second(), 40.0);
        assert_eq!(session.seconds_per_answer(), 1.0 + (20.0 + 4.0 + 5.0 + 10.0) / 4.0);
    }
}
