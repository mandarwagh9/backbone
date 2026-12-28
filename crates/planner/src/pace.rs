//! How fast a model is expected to be on a computer, for a list of all models.

use crate::{Pool, pools, speed_in, too_slow};
use backbone_schemas::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    /// A guess for a language model. `None` on a graphics card with its own memory, where the speed is
    /// not the limit and nobody has measured it.
    pub tokens_per_second: Option<f64>,
    /// The planner passes the model over for this alone, even when it fits.
    pub too_slow: bool,
}

/// What the planner expects of a model in the memory that `plan` is about.
pub fn pace(profile: &Profile, plan: &Plan, m: &Model, v: &Variant) -> Pace {
    let pools = pools(profile);
    if let Sizing::Diffusion { suits_cpu, .. } = m.sizing {
        let only_cpu = pools.iter().all(|p| p.devices.is_empty() || p.largest_device() == 0);
        return Pace { tokens_per_second: None, too_slow: only_cpu && !suits_cpu };
    }
    let here = |p: &&Pool| match plan.pick(Ability::Text).map(|p| &p.placement) {
        Some(Placement::Gpu { devices }) => p.devices.iter().any(|d| devices.contains(&d.0)),
        _ => p.devices.is_empty(),
    };
    let speed = pools.iter().find(here).filter(|p| !p.fast).map(|p| speed_in(p, m, v));
    Pace { tokens_per_second: speed, too_slow: speed.is_some_and(too_slow) }
}
