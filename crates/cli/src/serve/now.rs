//! Which model answers a request. The worker decides with this, and the page shows it before anybody asks.

use super::{Answer, App, Failure, is_here, look, names_loaded};
use crate::{
    doctor::gib,
    guard::{self, Guard},
    paths, recommend, run, trust,
};
use axum::{Router, extract::State, routing::get};
use backbone_probe::Detection;
use backbone_schemas::*;
use backbone_store::Store;
use serde_json::{Value, json};

pub fn routes() -> Router<App> {
    Router::new().route("/backbone/now", get(now))
}

/// The model in memory, from the moment when it is chosen.
#[derive(Debug, Clone)]
pub struct Held {
    pub pick: Pick,
    /// The name asked for, when there was one.
    pub wanted: Option<String>,
    /// Why it is not the recommended one.
    pub note: Option<String>,
    /// What was free before it was loaded.
    pub before: LiveState,
    /// A new model has arrived since, which may be better, or its engine has failed.
    pub outdated: bool,
}

impl Held {
    /// Whether it answers a request that names `asked`, so that nothing has to be loaded.
    pub fn takes(&self, ability: Ability, asked: Option<&str>) -> bool {
        // A request without a name gets the best model, which can be the new one.
        !(self.outdated && asked.is_none())
            && names_loaded(self.wanted.as_deref(), &self.pick, asked)
            // The engine for pictures ends after each one.
            && ability != Ability::Image
            // A model loaded for pictures reads text as well.
            && (self.pick.ability == ability || self.pick.ability == Ability::Vision)
    }

    /// Counts its memory as free, because it leaves before another one is chosen. That is what the planner
    /// expects of it, but no more than what has gone since. Some systems count the files of a model as free
    /// memory all the time.
    fn leave(&self, profile: &Profile, live: &mut LiveState) {
        let back = |most: u64, before: u64, now: u64| before.saturating_sub(now).min(most);
        if guard::holds_ram(profile, &self.pick) {
            let took = if self.pick.ram_bytes > 0 { self.pick.ram_bytes } else { self.pick.memory_bytes };
            live.ram_available_bytes += back(took, self.before.ram_available_bytes, live.ram_available_bytes);
        }
        let Placement::Gpu { devices } = &self.pick.placement else { return };
        for id in devices {
            if let Some(now) = live.device_free_bytes.get_mut(id) {
                let before = self.before.device_free_bytes.get(id).copied().unwrap_or(0);
                *now += back(self.pick.memory_bytes, before, *now);
            }
        }
    }
}

/// The model for a request that names `wanted`, or for one without a name, and the memory it was chosen
/// for. `held` is a model that leaves first. Only models that take less than `below` count.
#[allow(clippy::too_many_arguments)]
pub fn choose(
    catalog: &Catalog,
    store: &Store,
    guard: &Guard,
    found: &Detection,
    held: Option<&Held>,
    ability: Ability,
    wanted: Option<&str>,
    below: Option<u64>,
) -> Result<(run::Choice, LiveState), String> {
    let mut live = found.live.clone();
    guard.plan_with(&mut live);
    if let Some(held) = held {
        held.leave(&found.profile, &mut live);
    }
    let has = |m: &Model, v: &Variant| {
        store.has(v) && below.is_none_or(|b| v.loaded_bytes() < b) && run::allowed(m, v, wanted)
    };
    let choice = run::choose(catalog, &found.profile, &live, ability, has, wanted)
        // When nothing else is there, the failure is what counts.
        .map_err(|why| trust::last_reason().filter(|_| ability != Ability::Image).unwrap_or(why))?;
    // A model named by the request is tried even when it does not fit. Not again right after memory ran
    // short, because it would be stopped again.
    if !choice.pick.fits && guard.wary() {
        let name = recommend::name(catalog, &choice.pick.model_id, &choice.pick.variant_id);
        let needs = gib(choice.pick.memory_bytes);
        return Err(format!(
            "{name} needs about {needs}, and other programs hold too much memory now. Close other programs, or ask for a smaller model"
        ));
    }
    Ok((choice, live))
}

/// What a request without a name would get at this moment, for each ability.
async fn now(State(app): State<App>) -> Answer {
    let found = look(app.looks.clone(), move || {
        let store = Store::new(paths::models());
        let found = backbone_probe::detect(store.dir());
        let (held, guard) = {
            let status = app.status.lock().unwrap();
            (status.held.clone(), status.guard.clone())
        };
        let answer = |pick: &Pick, note: Option<String>| json!({ "model": format!("{}:{}", pick.model_id, pick.variant_id), "note": note });
        let next = |ability| {
            if !is_here(&app.catalog, &store, ability) {
                return Value::Null;
            }
            if let Some(held) = held.as_ref().filter(|h| h.takes(ability, None)) {
                return answer(&held.pick, held.note.clone());
            }
            match choose(&app.catalog, &store, &guard, &found, held.as_ref(), ability, None, None) {
                Ok((choice, _)) => answer(&choice.pick, choice.note),
                Err(why) => json!({ "model": null, "note": why }),
            }
        };
        Ability::ALL.into_iter().map(|a| (a.to_string(), next(a))).collect::<Value>()
    });
    match found.await {
        Some(now) => Answer::json(200, &now),
        None => Failure(500, "this computer could not be looked at".into()).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn held(profile: &str, before: LiveState) -> (Held, Profile) {
        let profile = Profile::from_json(profile).unwrap();
        let plan = backbone_planner::plan(&profile, &crate::catalog(), &Default::default());
        let pick = plan.pick(Ability::Text).unwrap().clone();
        (Held { pick, wanted: None, note: None, before, outdated: false }, profile)
    }

    #[test]
    fn a_model_that_leaves_gives_back_what_it_took_and_no_more() {
        let laptop = include_str!("../../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let ram = |bytes| LiveState { ram_available_bytes: bytes, ..Default::default() };
        let (held, profile) = held(laptop, ram(9 * GIB));
        let takes = held.pick.memory_bytes;
        assert!((5 * GIB..6 * GIB).contains(&takes));
        let after = |free| {
            let mut live = ram(free);
            held.leave(&profile, &mut live);
            live.ram_available_bytes
        };
        assert_eq!(after(9 * GIB - takes), 9 * GIB);
        assert_eq!(after(GIB), GIB + takes, "other programs took the rest");
        assert_eq!(after(8 * GIB), 9 * GIB, "its files counted as free already");
        assert_eq!(after(12 * GIB), 12 * GIB, "somebody else has left");
    }

    #[test]
    fn a_card_gets_its_own_memory_back_and_the_computer_nothing() {
        let live = |ram, card| LiveState {
            ram_available_bytes: ram,
            device_free_bytes: [("gpu0".to_string(), card)].into(),
            ..Default::default()
        };
        let card = include_str!("../../../../fixtures/profiles/sim-gpu-24gb.json");
        let (held, profile) = held(card, live(50 * GIB, 23 * GIB));
        assert_eq!(held.pick.placement, Placement::Gpu { devices: vec!["gpu0".into()] });
        let mut now = live(40 * GIB, 23 * GIB - held.pick.memory_bytes);
        held.leave(&profile, &mut now);
        assert_eq!(now, live(40 * GIB, 23 * GIB));
    }

    #[test]
    fn a_loaded_model_answers_what_it_can() {
        let laptop = include_str!("../../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let (mut held, _) = held(laptop, Default::default());
        assert!(held.takes(Ability::Text, None) && !held.takes(Ability::Vision, None));
        held.pick.ability = Ability::Vision;
        assert!(held.takes(Ability::Text, None) && held.takes(Ability::Vision, None));
        assert!(!held.takes(Ability::Image, None));
        let own = format!("{}:{}", held.pick.model_id, held.pick.variant_id);
        held.outdated = true;
        assert!(!held.takes(Ability::Text, None) && held.takes(Ability::Text, Some(&own)));
        held = Held { outdated: false, wanted: Some(own), ..held };
        assert!(!held.takes(Ability::Text, None), "the best one can be another");
        held.pick.ability = Ability::Image;
        assert!(!held.takes(Ability::Image, None) && !held.takes(Ability::Text, None));
    }
}
