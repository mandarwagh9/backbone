//! What the planner recommends for one machine.

use crate::{Ability, Document, EngineKind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Plan {
    pub schema: String,
    /// True when the profile was written by hand.
    pub simulated: bool,
    pub budget: Budget,
    /// At most one pick per ability. Text and vision often name the same model.
    pub picks: Vec<Pick>,
    pub residency: Residency,
    /// Bytes to fetch for all picks, with shared files counted once.
    pub download_bytes: u64,
    #[serde(default)]
    pub notes: Vec<String>,
    /// A better language model that nobody has tried yet, or not in the way that this computer could hold
    /// it. It is not part of `picks` or of `download_bytes`, and runs only when it is asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<Pick>,
}

impl Document for Plan {
    const SCHEMA: &'static str = "backbone.plan/1";
}

impl Plan {
    pub fn pick(&self, ability: Ability) -> Option<&Pick> {
        self.picks.iter().find(|p| p.ability == ability)
    }
}

/// Memory the planner allowed itself, after reserves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Budget {
    /// Available to models across the chosen devices, or in RAM when running on the CPU.
    pub bytes: u64,
    /// How the number was reached, in words.
    pub explanation: String,
    /// True for graphics cards with memory of their own. There, the table for reading words stays in RAM
    /// and is not part of what a model needs.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub on_cards: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Pick {
    pub ability: Ability,
    pub model_id: String,
    pub variant_id: String,
    pub engine: EngineKind,
    pub placement: Placement,
    /// False when nothing fits and this is only the smallest model there is.
    pub fits: bool,
    /// Estimated memory while running, including working buffers.
    pub memory_bytes: u64,
    /// This many layers of a mixture-of-experts model keep their experts in RAM, while the rest of it
    /// is on a graphics card.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub expert_layers_in_ram: u32,
    /// The part that reads pictures stays in RAM and runs on the processor, while the rest of the model is
    /// on a graphics card.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pictures_in_ram: bool,
    /// The RAM for these parts, on top of `memory_bytes`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ram_bytes: u64,
    /// Context length the estimate assumes. Absent for image models.
    pub context_tokens: Option<u32>,
    /// One sentence for the user.
    pub reason: String,
    pub runner_up: Option<RunnerUp>,
    /// Only ever filled from a run on this machine. `None` is shown as "unmeasured".
    pub measured: Option<Measurement>,
    /// True when Backbone has never been tested on this kind of placement.
    #[serde(default)]
    pub experimental: bool,
}

fn is_zero<T: Default + PartialEq>(n: &T) -> bool {
    *n == T::default()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Placement {
    Cpu,
    /// One or more device ids from the profile.
    Gpu {
        devices: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RunnerUp {
    pub model_id: String,
    pub variant_id: String,
    pub why_not: String,
}

/// How the picks share memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Residency {
    /// Every pick can stay loaded at once.
    Together,
    /// Each pick fits alone. Switching between language and image work reloads a model.
    TakeTurns,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Measurement {
    pub value: f64,
    pub unit: SpeedUnit,
    /// Number of runs behind the value.
    pub runs: u32,
    /// ISO date of the run.
    pub date: String,
    /// Engine version and settings that produced it.
    pub conditions: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SpeedUnit {
    TokensPerSecond,
    SecondsPerImage,
}
