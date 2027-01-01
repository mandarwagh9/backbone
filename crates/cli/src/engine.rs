//! Which engine runs a model, and what happens when the one for NVIDIA cards does not work.

use crate::{progress::say, recommend, run};
use backbone_engines::{Release, diffusion, llama, match_devices};
use backbone_planner::{Api, Options, api, plan};
use backbone_schemas::*;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// How an engine lists the devices it can use, as `(engine name, product name)`.
type List = fn(&Path) -> Result<Vec<(String, String)>, String>;

/// Set for text and for pictures when the CUDA engine failed and the Vulkan engine then worked, so that
/// a program that runs for long does not try and fail every time.
static GAVE_UP: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

fn gave_up(ability: Ability) -> &'static AtomicBool {
    &GAVE_UP[usize::from(ability == Ability::Image)]
}

/// The engine for a kind of work with an interface.
pub fn with(api: Api, ability: Ability) -> &'static Release {
    match (api, ability) {
        (Api::Cuda12, Ability::Image) => &diffusion::CUDA12,
        (Api::Vulkan, _) | (_, Ability::Image) => run::engine_for(ability),
        (Api::Cuda12, _) => &llama::CUDA12,
        (Api::Cuda13, _) => &llama::CUDA13,
    }
}

/// The engine for a model in a place.
pub fn on(profile: &Profile, ability: Ability, place: &Placement) -> &'static Release {
    // The CUDA engines are large, and gain nothing for a model that does not run on a card.
    let card = |d: &Device| d.kind == DeviceKind::Discrete && in_place(d, place);
    let api = if profile.devices.iter().any(card) { api(profile, ability) } else { Api::Vulkan };
    with(api, ability)
}

/// The engine for a model, wherever the planner puts it.
pub fn for_model(profile: &Profile, catalog: &Catalog, model: &Model, variant: &Variant) -> &'static Release {
    let ability = model.abilities[0];
    match alone(profile, catalog, model, variant) {
        Some(pick) => on(profile, ability, &pick.placement),
        None => run::engine_for(ability),
    }
}

/// How the planner would run this one if there were no other models.
pub fn alone(profile: &Profile, catalog: &Catalog, model: &Model, variant: &Variant) -> Option<Pick> {
    let ability = model.abilities[0];
    let mut only = catalog.clone();
    only.models.retain_mut(|m| {
        if !m.abilities.contains(&ability) {
            // The planner always looks for both kinds.
            return true;
        }
        m.variants.retain(|v| v.id == variant.id);
        m.id == model.id
    });
    let options = Options {
        image_alone: ability == Ability::Image,
        any_speed: true,
        any_share: true,
        ..Default::default()
    };
    let plan = plan(profile, &only, &options);
    // With part of it in RAM, where it would not fit otherwise or be slow.
    let offer = plan.offer.clone().map(|p| Pick { ability, ..p });
    offer.or_else(|| plan.pick(ability).cloned())
}

fn in_place(d: &Device, place: &Placement) -> bool {
    matches!(place, Placement::Gpu { devices } if devices.contains(&d.id))
}

/// Whether the Vulkan engine can take over from the CUDA engine in this place.
pub fn has_vulkan(profile: &Profile, place: &Placement) -> bool {
    let mut cards = profile.devices.iter().filter(|d| in_place(d, place)).peekable();
    cards.peek().is_some() && cards.all(|d| d.apis.iter().any(|a| a == "vulkan"))
}

/// An installed engine, and its own names for the devices that a model was planned for.
pub struct Ready {
    pub release: &'static Release,
    pub program: PathBuf,
    pub devices: Vec<String>,
    /// Why the CUDA engine is not used, when it should have been.
    pub trouble: Option<String>,
}

/// Installs the engine for a pick if needed and finds the devices. Without `cuda`, or when the CUDA
/// engine does not see the card, it is the Vulkan engine.
pub fn ready(profile: &Profile, pick: &Pick, cuda: bool, list: List) -> Result<Ready, String> {
    let best = on(profile, pick.ability, &pick.placement);
    let mut trouble = None;
    if best.cuda && cuda && !gave_up(pick.ability).load(Ordering::Relaxed) {
        let program = run::engine(best)?;
        let found = list(&program);
        if let Some(devices) = found.as_ref().ok().and_then(|f| names(profile, pick, best, f)) {
            return Ok(Ready { release: best, program, devices, trouble });
        }
        if found.is_ok() && !has_vulkan(profile, &pick.placement) {
            // It starts, so it can run the model on the processor.
            let devices = run::engine_devices(profile, pick, best, || found)?;
            return Ok(Ready { release: best, program, devices, trouble });
        }
        let gpu = recommend::place(&pick.placement, profile);
        let why = found.err().map_or(String::new(), |e| format!(": {e}"));
        trouble = Some(format!("The CUDA engine cannot use {gpu}{why}. The other engine is used instead."));
        trouble.iter().for_each(say);
    }
    // Without Vulkan this leads to the processor.
    let release = run::engine_for(pick.ability);
    let program = run::engine(release)?;
    let devices = run::engine_devices(profile, pick, release, || list(&program))?;
    Ok(Ready { release, program, devices, trouble })
}

/// Does something with the best engine. When that is the CUDA engine and it fails, tries once more with
/// the Vulkan engine. `attempt` is told whether CUDA is allowed, and says whether it used it.
pub fn with_second_try<T>(
    profile: &Profile,
    pick: &Pick,
    mut attempt: impl FnMut(bool) -> (bool, Result<T, String>),
) -> (Result<T, String>, Option<String>) {
    let (used_cuda, first) = attempt(true);
    match first {
        // The card is the same, so another engine would not have more memory on it.
        Err(e) if used_cuda && !llama::lacked_memory(&e) && has_vulkan(profile, &pick.placement) => {
            say(format_args!("{e}\nTrying again with the Vulkan engine ..."));
            let second = attempt(false).1;
            if second.is_ok() {
                gave_up(pick.ability).store(true, Ordering::Relaxed);
            }
            (second, Some(format!("The CUDA engine failed: {e}")))
        }
        first => (first, None),
    }
}

/// The engine's names for the devices of a pick. `None` when one is missing.
pub fn names(
    profile: &Profile,
    pick: &Pick,
    release: &Release,
    found: &[(String, String)],
) -> Option<Vec<String>> {
    let Placement::Gpu { devices } = &pick.placement else { return Some(Vec::new()) };
    let mut cards: Vec<&Device> = profile.devices.iter().filter(|d| works_with(release, d)).collect();
    if release.cuda {
        // The order in which CUDA lists them.
        cards.sort_by_key(|d| d.cuda.as_ref().map(|c| c.bus.clone()));
    }
    let names: Vec<&str> = cards.iter().map(|d| d.name.as_str()).collect();
    let wanted: Vec<usize> = (0..cards.len()).filter(|i| devices.contains(&cards[*i].id)).collect();
    if wanted.len() < devices.len() {
        return None;
    }
    match_devices(&wanted, &names, found)
}

fn works_with(release: &Release, d: &Device) -> bool {
    match release.cuda {
        true => d.cuda.is_some(),
        false => d.apis.iter().any(|a| a == "vulkan" || a == "metal"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(text: &str) -> Profile {
        Profile::from_json(text).unwrap()
    }

    fn four_cards() -> Profile {
        profile(include_str!("../../../fixtures/profiles/sim-gpu-4x96gb.json"))
    }

    fn pick(place: Placement) -> Pick {
        let plan = plan(&four_cards(), &crate::catalog(), &Options::default());
        Pick { placement: place, ..plan.pick(Ability::Text).unwrap().clone() }
    }

    fn gpu(ids: &[&str]) -> Placement {
        Placement::Gpu { devices: ids.iter().map(|i| i.to_string()).collect() }
    }

    #[test]
    fn the_large_engine_is_only_for_models_on_an_nvidia_card() {
        let p = four_cards();
        assert_eq!(on(&p, Ability::Text, &gpu(&["gpu0"])).version, llama::CUDA13.version);
        assert_eq!(on(&p, Ability::Text, &Placement::Cpu).version, llama::RELEASE.version);
        // There is no CUDA engine for pictures on Linux.
        assert_eq!(on(&p, Ability::Image, &gpu(&["gpu0"])).version, diffusion::RELEASE.version);
        let laptop = profile(include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json"));
        assert_eq!(on(&laptop, Ability::Text, &gpu(&["gpu0"])).version, llama::RELEASE.version);
    }

    /// The planner knows from a table which engines exist, and this crate has their archives.
    #[test]
    fn every_engine_that_the_planner_names_can_be_downloaded_here() {
        let mut p = four_cards();
        p.os = backbone_probe::host().os;
        for (driver, generation) in [("620.1", "12.0"), ("580.1", "8.9"), ("572.0", "6.1"), ("551.61", "7.5")]
        {
            for d in &mut p.devices {
                let bus = "0000:01:00.0".into();
                d.cuda = Some(Cuda { driver: driver.into(), generation: generation.into(), bus });
            }
            for ability in Ability::ALL {
                let release = on(&p, ability, &gpu(&["gpu0"]));
                assert!(release.runs_on(&p.os).is_ok() || !release.cuda, "{driver} {generation} {ability}");
            }
        }
        if cfg!(all(windows, target_arch = "x86_64")) {
            assert_eq!(on(&p, Ability::Image, &gpu(&["gpu0"])).version, diffusion::CUDA12.version);
        }
    }

    /// CUDA lists by address, and the profile may have another order.
    #[test]
    fn equal_cards_are_told_apart_by_their_address() {
        let mut p = four_cards();
        for (d, bus) in p.devices.iter_mut().zip(["c1", "81", "41", "01"]) {
            d.cuda.as_mut().unwrap().bus = format!("0000:{bus}:00.0");
        }
        let found: Vec<_> = (0..4).map(|i| (format!("CUDA{i}"), p.devices[0].name.clone())).collect();
        let names = |ids: &[&str], found| names(&p, &pick(gpu(ids)), &llama::CUDA13, found);
        assert_eq!(names(&["gpu3"], &found).unwrap(), ["CUDA0"]);
        assert_eq!(names(&["gpu0"], &found).unwrap(), ["CUDA3"]);
        assert_eq!(names(&["gpu0", "gpu1", "gpu2", "gpu3"], &found).unwrap().len(), 4);
        assert_eq!(names(&["gpu0", "gpu1", "gpu2", "gpu3"], &found[..3]), None);
        assert_eq!(names(&["gpu0"], &[]), None);
    }

    #[test]
    fn a_failure_is_tried_again_only_where_vulkan_can_help() {
        let mut p = four_cards();
        let pick = Pick { ability: Ability::Vision, ..pick(gpu(&["gpu0"])) };
        let mut asked = Vec::new();
        let (result, trouble) = with_second_try(&p, &pick, |cuda| {
            asked.push(cuda);
            (cuda, if cuda { Err("no kernel image".to_string()) } else { Ok(7) })
        });
        assert_eq!((result, asked), (Ok(7), vec![true, false]));
        assert!(trouble.unwrap().contains("no kernel image"));
        assert!(gave_up(Ability::Text).swap(false, Ordering::Relaxed));

        // The Vulkan engine failed by itself, so there is nothing else to try.
        let once = with_second_try(&p, &pick, |_| (false, Err::<(), _>("x".to_string())));
        assert_eq!(once, (Err("x".into()), None));
        p.devices[0].apis = vec!["cuda".into()];
        let alone = with_second_try(&p, &pick, |cuda| (cuda, Err::<(), _>("x".to_string())));
        assert_eq!(alone, (Err("x".into()), None));
        assert!(!gave_up(Ability::Text).load(Ordering::Relaxed));
    }
}
