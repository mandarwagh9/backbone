//! Watches the free RAM while an engine holds a model, for `backbone serve`. Backbone looks at the
//! free memory before it loads a model. Another program can take the rest afterwards.
//!
//! When memory is short, an unused model makes room. A running answer or picture is finished, and
//! stopped only when the computer is almost out of memory.

use backbone_schemas::{DeviceKind, LiveState, Pick, Placement, Profile};
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::OnceLock,
    time::{Duration, Instant},
};

const MIB: u64 = 1 << 20;

/// Below this, memory is short. The planner leaves 768 MiB free when a model is loaded, so a model
/// that uses what was planned does not get here alone, with a third to spare for wrong estimates.
pub const SHORT: u64 = 512 * MIB;

/// Below this, the computer is almost out of memory. Windows raises its own alarm at 64 MiB, and by
/// then it is already busy moving memory to the drive. Assumed, not measured.
pub const CRITICAL: u64 = 256 * MIB;

/// How often to look, and how many times in a row before something happens. Programs take memory for
/// a moment and give it back.
const EVERY: Duration = Duration::from_secs(1);
const IN_A_ROW: usize = 3;

/// After it had to act, Backbone asks for more free memory before it loads a model, for this long.
/// Otherwise a model that only just fits would come and go with every question.
const WARY: Duration = Duration::from_secs(600);
const MOST_EXTRA: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub enum Level {
    Critical,
    Short,
    Enough,
}

impl Level {
    pub fn of(free: u64) -> Level {
        match free {
            0..CRITICAL => Level::Critical,
            CRITICAL..SHORT => Level::Short,
            _ => Level::Enough,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Level::Critical => "critical",
            Level::Short => "short",
            Level::Enough => "enough",
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Step {
    Nothing,
    /// Take the unused model out of memory.
    Release,
    /// Stop the work with an error, and take the model out of memory.
    Stop,
}

/// What to do after these readings, the latest one last. `busy` when an answer or a picture is being
/// made.
pub fn decide(readings: &[u64], busy: bool) -> Step {
    let Some(start) = readings.len().checked_sub(IN_A_ROW) else { return Step::Nothing };
    // The best of the last ones, so that a single good reading is enough to go on.
    let best = readings[start..].iter().max().map_or(Level::Enough, |free| Level::of(*free));
    match (best, busy) {
        (Level::Enough, _) | (Level::Short, true) => Step::Nothing,
        (Level::Critical, true) => Step::Stop,
        (_, false) => Step::Release,
    }
}

/// How much less memory to plan with, after acting so many times in a row, the last time so long ago.
fn extra(times: u32, ago: Duration) -> u64 {
    if ago < WARY { u64::from(times.min(MOST_EXTRA)) * SHORT } else { 0 }
}

/// Whether a model in this place takes RAM. One that is wholly on a card would give almost none back.
pub fn holds_ram(profile: &Profile, pick: &Pick) -> bool {
    if pick.ram_bytes > 0 {
        return true;
    }
    let Placement::Gpu { devices } = &pick.placement else { return true };
    let mut used = profile.devices.iter().filter(|d| devices.contains(&d.id));
    used.any(|d| d.kind != DeviceKind::Discrete || d.memory.shared_with_ram)
}

/// For tests: a file with the free RAM in MiB, for the whole program.
static SIMULATED: OnceLock<PathBuf> = OnceLock::new();

/// The RAM that is free now.
pub fn free_ram() -> Option<u64> {
    match SIMULATED.get() {
        Some(file) => Some(fs::read_to_string(file).ok()?.trim().parse::<u64>().ok()? * MIB),
        None => backbone_probe::free_ram(),
    }
}

#[derive(Clone, Default)]
pub struct Guard {
    readings: VecDeque<u64>,
    last: Option<Instant>,
    /// How often it had to act, and when it last did.
    acted: u32,
    when: Option<Instant>,
}

impl Guard {
    /// `simulated` is for tests: a file with the free RAM in MiB.
    pub fn new(simulated: Option<PathBuf>) -> Guard {
        if let Some(file) = simulated {
            let _ = SIMULATED.set(file);
        }
        Guard::default()
    }

    /// Another engine starts. What was read before says nothing about it.
    pub fn begin(&mut self) {
        self.readings.clear();
        self.last = None;
    }

    /// Time until the next look.
    pub fn due(&self) -> Duration {
        self.last.map_or(Duration::ZERO, |t| EVERY.saturating_sub(t.elapsed()))
    }

    /// Reads the free RAM when it is time to.
    pub fn look(&mut self) -> Option<u64> {
        if !self.due().is_zero() {
            return None;
        }
        self.last = Some(Instant::now());
        let free = free_ram()?;
        self.readings.push_back(free);
        if self.readings.len() > IN_A_ROW {
            self.readings.pop_front();
        }
        Some(free)
    }

    pub fn step(&mut self, busy: bool) -> Step {
        decide(self.readings.make_contiguous(), busy)
    }

    /// Remembers that a model had to go.
    pub fn acted(&mut self) {
        if !self.wary() {
            self.acted = 0;
        }
        self.acted += 1;
        self.when = Some(Instant::now());
        self.begin();
    }

    /// Whether a model had to go a short time ago.
    pub fn wary(&self) -> bool {
        self.extra() > 0
    }

    fn extra(&self) -> u64 {
        self.when.map_or(0, |t| extra(self.acted, t.elapsed()))
    }

    /// The memory to plan the next model with.
    pub fn plan_with(&self, live: &mut LiveState) {
        if SIMULATED.get().is_some() {
            live.ram_available_bytes = free_ram().unwrap_or(live.ram_available_bytes);
            live.device_free_bytes.clear();
        }
        live.ram_available_bytes = live.ram_available_bytes.saturating_sub(self.extra());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use backbone_schemas::Document;

    const PLENTY: u64 = 4096 * MIB;
    const LOW: u64 = 400 * MIB;
    const NONE: u64 = 100 * MIB;

    #[test]
    fn an_unused_model_goes_after_three_low_readings_in_a_row() {
        assert_eq!(decide(&[], false), Step::Nothing);
        assert_eq!(decide(&[NONE, NONE], false), Step::Nothing, "too early");
        assert_eq!(decide(&[LOW, LOW, LOW], false), Step::Release);
        assert_eq!(decide(&[NONE, LOW, NONE], false), Step::Release);
        assert_eq!(decide(&[LOW, PLENTY, LOW], false), Step::Nothing, "a dip");
        assert_eq!(decide(&[PLENTY, LOW, LOW, LOW], false), Step::Release, "only the last ones count");
        assert_eq!(decide(&[NONE, NONE, NONE, PLENTY], false), Step::Nothing);
        assert_eq!(decide(&[SHORT; 3], false), Step::Nothing);
        assert_eq!(decide(&[SHORT - 1; 3], false), Step::Release);
    }

    #[test]
    fn work_is_stopped_only_when_almost_nothing_is_left() {
        assert_eq!(decide(&[LOW; 3], true), Step::Nothing, "it may finish");
        assert_eq!(decide(&[NONE, LOW, NONE], true), Step::Nothing);
        assert_eq!(decide(&[NONE; 3], true), Step::Stop);
        assert_eq!(decide(&[CRITICAL; 3], true), Step::Nothing);
        assert_eq!(decide(&[CRITICAL - 1; 3], true), Step::Stop);
    }

    /// A model may use all but this much, so the limit has to stay below it.
    #[test]
    fn a_model_that_was_just_loaded_does_not_set_it_off() {
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let laptop = Profile::from_json(laptop).unwrap();
        let free = 6 << 30;
        let live = LiveState { ram_available_bytes: free, ..Default::default() };
        for pool in backbone_planner::pools(&laptop) {
            let left = free - pool.limited_to(&live).total();
            assert!(left > SHORT + SHORT / 4, "only {left} bytes stay free");
        }
    }

    #[test]
    fn it_gets_careful_for_a_while_and_then_forgets() {
        let minutes = |m: u64| Duration::from_secs(60 * m);
        assert_eq!(extra(0, minutes(0)), 0);
        assert_eq!(extra(1, minutes(1)), SHORT);
        assert_eq!(extra(2, minutes(9)), 2 * SHORT);
        assert_eq!(extra(99, minutes(1)), 4 * SHORT);
        assert_eq!(extra(2, minutes(10)), 0);
        let mut g = Guard::new(None);
        assert!(!g.wary());
        g.acted();
        g.acted();
        let mut live = LiveState { ram_available_bytes: 3 << 30, ..Default::default() };
        g.plan_with(&mut live);
        assert_eq!(live.ram_available_bytes, 2 << 30);
        g.plan_with(&mut live);
        g.plan_with(&mut live);
        assert_eq!(live.ram_available_bytes, 0, "never below nothing");
    }

    #[test]
    fn only_models_in_ram_are_watched() {
        let profile = |text| Profile::from_json(text).unwrap();
        let on = |placement| {
            let laptop = profile(include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json"));
            let plan = backbone_planner::plan(&laptop, &crate::catalog(), &Default::default());
            Pick { placement, ..plan.picks[0].clone() }
        };
        let (gpu, cpu) = (on(Placement::Gpu { devices: vec!["gpu0".into()] }), on(Placement::Cpu));
        let laptop = profile(include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json"));
        let card = profile(include_str!("../../../fixtures/profiles/sim-gpu-8gb.json"));
        assert!(holds_ram(&laptop, &gpu) && holds_ram(&laptop, &cpu));
        assert!(!holds_ram(&card, &gpu) && holds_ram(&card, &cpu));
        assert!(holds_ram(&card, &Pick { ram_bytes: 1, ..gpu }), "its experts are in RAM");
    }
}
