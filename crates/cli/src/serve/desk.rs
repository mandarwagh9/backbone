//! What the page shows about computers and models, and deleting a model.

use super::{Answer, App, Event, Failure, look, read};
use crate::{engine, live_plan, measured, models, paths, recommend, run};
use axum::{
    Router,
    extract::{Request, State},
    http::Uri,
    routing::{get, post},
};
use backbone_planner::{LENGTHS, image_bytes, need, pace, plan};
use backbone_schemas::*;
use backbone_store::{Deleted, Store, StoreError};
use serde_json::{Value, json};
use std::{io, thread, time::Duration};
use tokio::sync::oneshot;

macro_rules! profiles {
    ($($id:literal)*) => {
        &[$(($id, include_str!(concat!("../../../../fixtures/profiles/", $id, ".json")))),*]
    };
}

/// Computers that nobody measured, for people who want to know what another one could do. Small ones
/// first, by kind.
const SIMULATED: &[(&str, &str)] = profiles! {
    "sim-tiny-4gb"
    "sim-cpu-only-8gb"
    "sim-cpu-only-16gb"
    "sim-cpu-only-64gb"
    "sim-gpu-4gb"
    "sim-gpu-8gb"
    "sim-gpu-12gb"
    "sim-gpu-16gb"
    "sim-gpu-24gb"
    "sim-gpu-32gb"
    "sim-gpu-2x24gb"
    "sim-gpu-48gb-no-vulkan"
    "sim-gpu-96gb"
    "sim-gpu-4x96gb"
    "sim-mac-m1-8gb"
    "sim-mac-m4-16gb"
    "sim-mac-m3-pro-18gb"
    "sim-mac-m2-max-32gb"
    "sim-mac-m3-ultra-512gb"
    "sim-shared-128gb"
};

/// The computer that Backbone runs on.
const THIS: &str = "this";

pub fn routes() -> Router<App> {
    Router::new()
        .route("/backbone/computers", get(computers))
        .route("/backbone/fit", get(fit))
        .route("/backbone/models/delete", post(delete))
}

/// A value from the part of an address after `?`.
pub fn asked_for(uri: &Uri, name: &str) -> Option<String> {
    let query = uri.query()?.split('&');
    let value = query.filter_map(|q| q.split_once('=')).find(|(n, _)| *n == name)?.1;
    Some(decoded(value))
}

/// Browsers write other signs as `%41` or, for a space, `+`.
fn decoded(text: &str) -> String {
    let (bytes, mut out, mut at) = (text.as_bytes(), Vec::new(), 0);
    while let Some(byte) = bytes.get(at) {
        let hex = text.get(at + 1..at + 3).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
        match (byte, hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(value)) => {
                out.push(value);
                at += 2;
            }
            (b'+', _) => out.push(b' '),
            _ => out.push(*byte),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

async fn computers(State(app): State<App>) -> Answer {
    let list = look(app.looks.clone(), || {
        let this = backbone_probe::detect(&paths::models()).profile;
        let entry = |id: &str, p: &Profile| json!({ "id": id, "name": recommend::machine(p), "simulated": is_simulated(p) });
        let others = SIMULATED.iter().map(|(id, text)| entry(id, &profile(text)));
        let all: Vec<Value> = [entry(THIS, &this)].into_iter().chain(others).collect();
        json!({ "computers": all })
    });
    match list.await {
        Some(list) => Answer::json(200, &list),
        None => Failure(500, "this computer could not be looked at".into()).into(),
    }
}

fn profile(text: &str) -> Profile {
    Profile::from_json(text).expect("the built-in profiles are tested")
}

fn is_simulated(p: &Profile) -> bool {
    matches!(p.origin, Origin::Simulated { .. })
}

async fn fit(State(app): State<App>, uri: Uri) -> Answer {
    let id = asked_for(&uri, "computer").unwrap_or(THIS.into());
    let saved = SIMULATED.iter().find(|(name, _)| *name == id).map(|(_, text)| *text);
    if saved.is_none() && id != THIS {
        return Failure(404, "there is no such computer".into()).into();
    }
    let found = look(app.looks.clone(), move || {
        let (plan, profile) = match saved {
            Some(text) => {
                let profile = profile(text);
                let mut plan = plan(&profile, &app.catalog, &Default::default());
                run::mark_blocked(&mut plan, &profile.os);
                (plan, profile)
            }
            None => {
                let (plan, _, profile) = live_plan(&app.catalog, false);
                (plan, profile)
            }
        };
        let speed = |m: &Model, v: &Variant| {
            // Nobody measured on a computer that is not there.
            saved.is_none().then(|| measured_here(&app.catalog, &profile, &plan, m, v))?
        };
        let store = Store::new(paths::models());
        let mut fit = fit_json(&id, &plan, &profile, &app.catalog, &store, speed);
        if saved.is_none() {
            let all = app.catalog.models.iter().flat_map(|m| &m.variants);
            fit["disk_bytes"] = store.disk_bytes(all).into();
        }
        fit
    });
    match found.await {
        Some(fit) => Answer::json(200, &fit),
        None => Failure(500, "what fits could not be worked out".into()).into(),
    }
}

/// The speed as it was measured on this computer, where the planner would put the model.
fn measured_here(
    catalog: &Catalog,
    profile: &Profile,
    plan: &Plan,
    m: &Model,
    v: &Variant,
) -> Option<Measurement> {
    let mut picks = plan.picks.iter().filter(|p| p.model_id == m.id && p.variant_id == v.id);
    let alone = || measured(catalog, profile, &engine::alone(profile, catalog, m, v)?);
    picks.find_map(|p| p.measured.clone()).or_else(alone)
}

fn fit_json(
    id: &str,
    plan: &Plan,
    profile: &Profile,
    catalog: &Catalog,
    store: &Store,
    speed: impl Fn(&Model, &Variant) -> Option<Measurement>,
) -> Value {
    let pick_json = |p: &Pick| {
        json!({
            "ability": p.ability,
            "model": format!("{}:{}", p.model_id, p.variant_id),
            "context_tokens": p.context_tokens,
            "memory_bytes": p.memory_bytes,
            "expert_layers_in_ram": p.expert_layers_in_ram,
            "pictures_in_ram": p.pictures_in_ram,
            "ram_bytes": p.ram_bytes,
            "fits": p.fits,
            "reason": p.reason,
            "experimental": p.experimental,
            "runner_up": p.runner_up.as_ref().map(|r| json!({
                "model": format!("{}:{}", r.model_id, r.variant_id),
                "why_not": r.why_not,
            })),
        })
    };
    let models = catalog.models.iter().map(|m| {
        let variants = m.variants.iter().map(|v| variant_json(plan, profile, store, m, v, speed(m, v)));
        json!({
            "id": m.id,
            "name": m.name,
            "publisher": m.publisher,
            "licence": m.licence.id,
            "licence_url": m.licence.url,
            "usage_policy": m.licence.usage_policy,
            "abilities": m.abilities,
            "rank": m.quality.rank,
            "test_url": m.quality.test.as_ref().map(|t| &t.url),
            "max_context_tokens": match m.sizing {
                Sizing::Language { max_context_tokens, .. } => Some(max_context_tokens),
                Sizing::Diffusion { .. } => None,
            },
            "variants": variants.collect::<Vec<_>>(),
        })
    });
    json!({
        "computer": { "id": id, "name": recommend::machine(profile), "simulated": is_simulated(profile) },
        "memory": {
            "total": total_memory(profile),
            "room": plan.budget.bytes,
            "cards": plan.pick(Ability::Text).map_or(1, |p| cards(&p.placement)),
            "explanation": plan.budget.explanation,
        },
        "notes": plan.notes,
        "lengths": LENGTHS,
        "picks": plan.picks.iter().map(pick_json).collect::<Vec<_>>(),
        "offer": plan.offer.as_ref().map(pick_json),
        "models": models.collect::<Vec<_>>(),
    })
}

fn variant_json(
    plan: &Plan,
    profile: &Profile,
    store: &Store,
    m: &Model,
    v: &Variant,
    measured: Option<Measurement>,
) -> Value {
    let (base, per_token) = match m.sizing {
        Sizing::Language { kv_bytes_per_token, .. } => {
            (need(m, v, 0, plan.budget.on_cards), kv_bytes_per_token)
        }
        Sizing::Diffusion { .. } => (image_bytes(m, v), 0),
    };
    // Of the files: what stays on the drive, and in RAM beside a graphics card.
    let on_cards = plan.budget.on_cards && matches!(m.sizing, Sizing::Language { .. });
    let aside = v.total_bytes() - v.loaded_bytes() + if on_cards { v.always_in_ram() } else { 0 };
    let pace = pace(profile, plan, m, v);
    json!({
        "id": format!("{}:{}", m.id, v.id),
        "label": v.id,
        "grounds": m.quality.grounds(&v.id),
        "bytes": v.total_bytes(),
        "missing_bytes": store.missing_bytes(v),
        "base_bytes": base,
        "aside_bytes": aside,
        "bytes_per_token": per_token,
        "estimate_tokens_per_second": pace.tokens_per_second,
        "too_slow": pace.too_slow,
        "measured": measured,
    })
}

/// The RAM, and the memory that graphics cards have of their own.
pub fn total_memory(profile: &Profile) -> u64 {
    let of_gpus = profile.devices.iter().map(|d| match d.memory.usable_bytes {
        // RAM is counted already, except for the part that the system does not see.
        Some(_) if d.memory.shared_with_ram => d.memory.set_aside_bytes,
        own => own.unwrap_or(0),
    });
    profile.ram.total_bytes + of_gpus.sum::<u64>()
}

/// In how many separate parts the memory for a model is.
pub fn cards(place: &Placement) -> usize {
    match place {
        Placement::Gpu { devices } => devices.len().max(1),
        Placement::Cpu => 1,
    }
}

async fn delete(State(app): State<App>, request: Request) -> Answer {
    app.delete(request).await.unwrap_or_else(Answer::from)
}

/// What stands in the way of deleting a model.
enum Obstacle {
    /// It is in memory, and as far as one can see nobody uses it.
    Idle,
    /// Another program holds a file. Windows does not delete it then.
    Held(StoreError),
    Refused(Failure),
}

/// How often to try while an engine that was just ended still holds the file. 2 seconds in all.
const TRIES: u32 = 20;
const PAUSE: Duration = Duration::from_millis(100);

impl App {
    async fn delete(self, request: Request) -> Result<Answer, Failure> {
        let (body, _hold) = self.take(request).await?;
        let body = read(&body)?;
        let id = body["model"].as_str().ok_or(Failure(400, "model is missing".into()))?.to_string();
        let (model, variant) = models::by_name(&self.catalog, &id).map_err(|e| Failure(404, e))?;
        // `by_name` would choose the first one. That is no way to choose what is deleted.
        if !id.contains(':') {
            return Err(Failure(400, format!("say which version to delete, such as {id}:{}", variant.id)));
        }
        // As the worker names it.
        let id = format!("{}:{}", model.id, variant.id);
        let name = recommend::name(&self.catalog, &model.id, &variant.id);
        let mut freed = false;
        loop {
            let work = {
                let (app, id, name) = (self.clone(), id.clone(), name.clone());
                move || app.delete_patiently(&id, &name)
            };
            let result = tokio::task::spawn_blocking(work).await;
            match result.map_err(|_| Failure(500, "the model could not be deleted".into()))? {
                Ok(bytes) => return Ok(Answer::json(200, &json!({ "freed_bytes": bytes }))),
                // Somebody asked it something at the same moment.
                Err(Obstacle::Idle) if freed => return Err(in_use(&name)),
                Err(Obstacle::Idle) => {
                    freed = true;
                    if !self.release(&id).await? {
                        return Err(in_use(&name));
                    }
                }
                Err(Obstacle::Held(e)) => {
                    let e = format!("{name} could not be deleted. Another program may be using it: {e}");
                    return Err(Failure(409, e));
                }
                Err(Obstacle::Refused(e)) => return Err(e),
            }
        }
    }

    /// Lets the worker take a model out of memory. False when it is in use.
    async fn release(&self, id: &str) -> Result<bool, Failure> {
        let (done, released) = oneshot::channel();
        let gone = || Failure(500, "Backbone has stopped working. Start it again.".into());
        self.jobs.send(Event::Release(id.into(), done)).map_err(|_| gone())?;
        released.await.map_err(|_| gone())
    }

    /// Returns the bytes that went away.
    fn delete_patiently(&self, id: &str, name: &str) -> Result<u64, Obstacle> {
        let mut gone = Deleted::default();
        for _ in 1..TRIES {
            let result = self.delete_now(id, name, &mut gone);
            if !matches!(result, Err(Obstacle::Held(_))) {
                return result.map(|()| gone.bytes);
            }
            thread::sleep(PAUSE);
        }
        self.delete_now(id, name, &mut gone).map(|()| gone.bytes)
    }

    /// Deletes a model that nobody uses. The status stays locked meanwhile, and the worker names there
    /// what it is about to load, so it cannot start with files that are going away.
    fn delete_now(&self, id: &str, name: &str, gone: &mut Deleted) -> Result<(), Obstacle> {
        let refuse = |status, e: String| Err(Obstacle::Refused(Failure(status, e)));
        let status = self.status.lock().unwrap();
        if status.working.as_ref().is_some_and(|w| w["model"] == id) {
            return Err(Obstacle::Refused(in_use(name)));
        }
        if status.loaded.as_deref() == Some(id) {
            return Err(if status.chats == 0 { Obstacle::Idle } else { Obstacle::Refused(in_use(name)) });
        }
        let named = |id: &str| models::by_name(&self.catalog, id);
        let variant = named(id).map_err(|e| Obstacle::Refused(Failure(404, e)))?.1;
        let store = Store::new(paths::models());
        let result = self.downloads.while_absent(id, |coming| {
            let coming: Vec<&Variant> = coming.iter().filter_map(|id| Some(named(id).ok()?.1)).collect();
            let all = self.catalog.models.iter().flat_map(|m| &m.variants);
            let others = all.filter(|v| !std::ptr::eq(*v, variant));
            store.delete(variant, others, |v| coming.iter().any(|c| std::ptr::eq(*c, v)), gone)
        });
        match result {
            None => refuse(409, format!("{name} is being downloaded. Stop the download first.")),
            Some(Ok(())) if gone.files == 0 => refuse(404, format!("{name} is not downloaded")),
            Some(Ok(())) => Ok(()),
            Some(Err(StoreError::Disk { path, error })) if is_held(&error) => {
                Err(Obstacle::Held(StoreError::Disk { path, error }))
            }
            Some(Err(e @ StoreError::Busy { .. })) => refuse(409, format!("{name} cannot be deleted: {e}")),
            Some(Err(e)) => refuse(500, format!("{name} could not be deleted: {e}")),
        }
    }
}

/// Windows does not delete a file that somebody has open (32) or in memory (5).
fn is_held(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32))
}

fn in_use(name: &str) -> Failure {
    Failure(409, format!("{name} is in use. Try again when the answer is finished."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fit_of(text: &str) -> (Profile, Plan, Value) {
        let (profile, catalog) = (profile(text), crate::catalog());
        let plan = plan(&profile, &catalog, &Default::default());
        let store = Store::new(std::env::temp_dir().join("backbone-no-models-here"));
        let fit = fit_json("x", &plan, &profile, &catalog, &store, |_, _| None);
        (profile, plan, fit)
    }

    #[test]
    fn every_simulated_computer_is_offered_and_no_real_one() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/profiles");
        let mut left_out = Vec::new();
        for file in fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let id = path.file_stem().unwrap().to_str().unwrap().to_string();
            let known = SIMULATED.iter().any(|(name, _)| *name == id);
            assert_eq!(known, is_simulated(&profile(&fs::read_to_string(&path).unwrap())), "{id}");
            if !known {
                left_out.push(id);
            }
        }
        assert_eq!(left_out, ["laptop-core-ultra-5-125h"]);
        let names: std::collections::HashSet<_> =
            SIMULATED.iter().map(|(_, text)| recommend::machine(&profile(text))).collect();
        assert_eq!(names.len(), SIMULATED.len(), "two computers have the same name");
        assert!(names.iter().all(|n| !n.contains("(R)") && !n.contains("(TM)")), "{names:?}");
    }

    /// The page works out the memory for any length of text, and must come to what the planner says.
    #[test]
    fn the_numbers_are_those_of_the_planner() {
        let catalog = crate::catalog();
        let laptop = include_str!("../../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        for (id, text) in SIMULATED.iter().copied().chain([("laptop", laptop)]) {
            let (profile, plan, fit) = fit_of(text);
            let find = |id: &str| {
                let models = fit["models"].as_array().unwrap().iter();
                let mut all = models.flat_map(|m| m["variants"].as_array().unwrap());
                all.find(|v| v["id"] == id).unwrap().clone()
            };
            for m in catalog.models.iter().filter(|m| m.abilities.contains(&Ability::Text)) {
                for v in &m.variants {
                    let j = find(&format!("{}:{}", m.id, v.id));
                    let (base, each) = (j["base_bytes"].as_u64().unwrap(), &j["bytes_per_token"]);
                    let Sizing::Language { overhead_bytes, .. } = m.sizing else { panic!("{}", m.id) };
                    let aside = j["aside_bytes"].as_u64().unwrap();
                    assert_eq!(base + aside, v.total_bytes() + overhead_bytes, "{id} {}:{}", m.id, v.id);
                    for tokens in LENGTHS {
                        let need = base + each.as_u64().unwrap() * u64::from(tokens);
                        assert_eq!(need, backbone_planner::need(m, v, tokens, plan.budget.on_cards));
                    }
                }
            }
            for (p, j) in plan.picks.iter().zip(fit["picks"].as_array().unwrap()) {
                let v = find(j["model"].as_str().unwrap());
                let tokens = u64::from(p.context_tokens.unwrap_or(0));
                let need =
                    v["base_bytes"].as_u64().unwrap() + v["bytes_per_token"].as_u64().unwrap() * tokens;
                assert_eq!(need, p.memory_bytes, "{id}");
                assert!(!p.fits || need <= fit["memory"]["room"].as_u64().unwrap(), "{id}");
                assert!(!p.fits || v["too_slow"] == false, "{id} recommends {v}, which is too slow");
                // What was passed over for its speed is marked, with the same estimate.
                let Some(r) = &p.runner_up else { continue };
                let v = find(j["runner_up"]["model"].as_str().unwrap());
                if r.why_not.contains("tokens per second") {
                    let speed = v["estimate_tokens_per_second"].as_f64().unwrap();
                    assert!(
                        v["too_slow"] == true
                            && r.why_not.contains(&format!("about {:.0} ", backbone_planner::whole(speed))),
                        "{id}"
                    );
                }
                if r.why_not.contains("without a GPU") {
                    assert_eq!(v["too_slow"], true, "{id}");
                }
            }
            // The other address for the same numbers.
            let memory = super::super::memory_json(&plan, &profile, &catalog);
            for key in ["total", "room", "cards"] {
                assert_eq!(memory[key], fit["memory"][key], "{id}");
            }
        }
    }

    #[test]
    fn addresses_are_read_as_browsers_write_them() {
        let of = |text: &str| asked_for(&text.parse().unwrap(), "path");
        assert_eq!(of("/x?a=1&path=C%3A%5CUsers%5CJos%C3%A9+B%2Bc").unwrap(), "C:\\Users\\Jos\u{e9} B+c");
        assert_eq!(of("/x?path=").unwrap(), "");
        assert_eq!(of("/x?path=100%&b").unwrap(), "100%");
        assert_eq!(of("/x?path=%zz%4").unwrap(), "%zz%4");
        assert_eq!((of("/x"), of("/x?paths=1")), (None, None));
    }
}
