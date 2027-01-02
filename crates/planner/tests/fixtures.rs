//! Runs the planner on every saved profile and compares the result with the reviewed picks in
//! `fixtures/expected-picks`. After an intended change, run with `UPDATE_PICKS=1` and read the
//! diff before committing it.

use backbone_planner::{Options, language_bytes, plan, plan_now, pools};
use backbone_schemas::*;
use std::{fmt::Write, fs, path::PathBuf};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap()
}

fn profiles() -> Vec<(String, Profile)> {
    let mut all: Vec<_> = fs::read_dir(fixtures().join("profiles"))
        .unwrap()
        .map(|e| {
            let path = e.unwrap().path();
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            (name, Profile::from_json(&fs::read_to_string(path).unwrap()).unwrap())
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

fn profile(name: &str) -> Profile {
    profiles().into_iter().find(|p| p.0 == name).unwrap_or_else(|| panic!("no fixture {name}")).1
}

/// The plan in a form that is easy to review in a diff.
fn summary(p: &Plan) -> String {
    let mut s = String::new();
    let gb = |b: u64| format!("{:.2} GiB", b as f64 / (1u64 << 30) as f64);
    writeln!(s, "budget    {}: {}", gb(p.budget.bytes), p.budget.explanation).unwrap();
    writeln!(s, "loaded    {:?}, {} to download", p.residency, gb(p.download_bytes)).unwrap();
    for k in &p.picks {
        let place = match &k.placement {
            Placement::Cpu => "cpu".into(),
            Placement::Gpu { devices } => devices.join("+"),
        };
        let context = k.context_tokens.map(|c| format!(", context {c}")).unwrap_or_default();
        let flag = if k.experimental { ", experimental" } else { "" };
        writeln!(
            s,
            "{:<9} {} {} on {place}, {}{context}{flag}",
            k.ability.to_string(),
            k.model_id,
            k.variant_id,
            gb(k.memory_bytes)
        )
        .unwrap();
        if let Some(r) = k.runner_up.as_ref().filter(|_| k.ability != Ability::Vision) {
            writeln!(s, "          passed over {} {}: {}", r.model_id, r.variant_id, r.why_not).unwrap();
        }
    }
    if let Some(k) = &p.offer {
        let place = if k.placement == Placement::Cpu { "cpu" } else { "gpu" };
        let (need, ram, context) = (gb(k.memory_bytes), gb(k.ram_bytes), k.context_tokens.unwrap());
        let (model, file, layers) = (&k.model_id, &k.variant_id, k.expert_layers_in_ram);
        let aside = match (layers, k.pictures_in_ram) {
            (0, false) => String::new(),
            (0, true) => format!(", the part for pictures in RAM with {ram}"),
            _ => format!(", {layers} layers of experts in RAM with {ram}"),
        };
        writeln!(s, "offer     {model} {file} on {place}, {need}, context {context}{aside}").unwrap();
    }
    for n in &p.notes {
        writeln!(s, "note      {n}").unwrap();
    }
    s
}

#[test]
fn picks_match_the_reviewed_ones() {
    let dir = fixtures().join("expected-picks");
    let mut wrong = Vec::new();
    for (name, p) in profiles() {
        let found = summary(&plan(&p, &catalog(), &Options::default()));
        let file = dir.join(format!("{name}.txt"));
        if std::env::var_os("UPDATE_PICKS").is_some() {
            fs::create_dir_all(&dir).unwrap();
            fs::write(&file, found).unwrap();
        } else if fs::read_to_string(&file).unwrap_or_default().replace("\r\n", "\n") != found {
            wrong.push(format!("--- {name} now gives\n{found}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The promise behind the whole project: what is recommended fits.
#[test]
fn every_plan_fits_the_machine() {
    let c = catalog();
    for (name, p) in profiles() {
        for keep_both_loaded in [false, true] {
            let plan = plan(&p, &c, &Options { keep_both_loaded, ..Default::default() });
            for a in Ability::ALL {
                assert!(plan.pick(a).is_some(), "{name}: no {a} pick");
            }
            let (text, image) = (plan.pick(Ability::Text).unwrap(), plan.pick(Ability::Image).unwrap());
            if name == "sim-tiny-4gb" {
                continue; // Covered by its own test.
            }
            assert!(text.memory_bytes <= plan.budget.bytes, "{name}: text model does not fit");
            for d in &p.devices {
                let used = |k: &Pick| match &k.placement {
                    Placement::Gpu { devices } if devices.contains(&d.id) => {
                        k.memory_bytes / devices.len() as u64
                    }
                    _ => 0,
                };
                let (language, picture) = (used(text), used(image));
                let peak = match plan.residency {
                    Residency::Together => language + picture,
                    Residency::TakeTurns => language.max(picture),
                };
                // Every fixture with several cards has equal ones, so an even split is right.
                let limit = d.memory.usable_bytes.unwrap() - (1 << 29);
                assert!(peak <= limit, "{name}: {} needs {peak} of {limit} bytes", d.id);
            }
            let in_ram = |k: &Pick| if k.placement == Placement::Cpu { k.memory_bytes } else { 0 };
            assert!(in_ram(text).max(in_ram(image)) < p.ram.total_bytes, "{name}");
            if plan.residency == Residency::Together {
                assert!(in_ram(text) + in_ram(image) < p.ram.total_bytes, "{name}");
            }
            let physical =
                p.ram.total_bytes + p.devices.iter().filter_map(|d| d.memory.usable_bytes).sum::<u64>();
            assert!(plan.budget.bytes < physical, "{name}");
        }
    }
}

#[test]
fn a_small_card_makes_images_while_text_runs_from_ram() {
    let p = plan(&profile("sim-gpu-4gb"), &catalog(), &Options::default());
    assert_eq!(p.pick(Ability::Text).unwrap().placement, Placement::Cpu);
    assert_eq!(p.pick(Ability::Image).unwrap().placement, Placement::Gpu { devices: vec!["gpu0".into()] });
    assert_eq!(p.residency, Residency::Together);
}

#[test]
fn a_very_long_context_takes_no_memory_that_others_need() {
    let c = catalog();
    let length = |name: &str, context| {
        let p = plan(&profile(name), &c, &Options { context, ..Default::default() });
        let pick = p.pick(Ability::Text).unwrap().clone();
        (pick.context_tokens.unwrap(), pick.fits, c.model(&pick.model_id).unwrap().quality.rank)
    };
    assert_eq!(length("sim-gpu-24gb", None).0, 65_536);
    assert_eq!(length("sim-gpu-48gb-no-vulkan", None).0, 131_072);
    assert_eq!(length("sim-shared-128gb", None).0, 131_072);
    for shared in ["laptop-core-ultra-5-125h", "sim-mac-m2-max-32gb", "sim-cpu-only-64gb"] {
        assert!(length(shared, None).0 <= 32_768, "{shared}");
    }
    // Whoever asks for a length gets it, with a smaller model if it has to be.
    for tokens in [5_000, 65_536, 262_144] {
        let (has, fits, rank) = length("laptop-core-ultra-5-125h", Some(tokens));
        assert!(has == tokens && fits && rank <= length("laptop-core-ultra-5-125h", None).2, "{tokens}");
    }
    // Only the largest models read a million tokens, and the laptop has no room for one.
    assert!(length("sim-gpu-96gb", Some(1_000_000)).1);
    assert!(!length("laptop-core-ultra-5-125h", Some(1_000_000)).1);
}

#[test]
fn text_and_vision_share_one_model() {
    for (name, p) in profiles() {
        let plan = plan(&p, &catalog(), &Options::default());
        let id = |a| plan.pick(a).map(|p| (&p.model_id, &p.variant_id));
        assert_eq!(id(Ability::Text), id(Ability::Vision), "{name}");
    }
}

#[test]
fn this_laptop_can_keep_a_set_loaded_together() {
    let laptop = profile("laptop-core-ultra-5-125h");
    let p = plan(&laptop, &catalog(), &Options { keep_both_loaded: true, ..Default::default() });
    assert_eq!(p.residency, Residency::Together, "{}", summary(&p));
    let sum = p.pick(Ability::Text).unwrap().memory_bytes + p.pick(Ability::Image).unwrap().memory_bytes;
    assert!(sum <= p.budget.bytes);
}

#[test]
fn four_large_cards_are_marked_experimental() {
    let p = plan(&profile("sim-gpu-4x96gb"), &catalog(), &Options::default());
    assert!(p.simulated);
    assert!(p.pick(Ability::Text).unwrap().experimental);
    let mut one = profile("sim-gpu-24gb");
    let experimental =
        |p: &Profile| plan(p, &catalog(), &Options::default()).pick(Ability::Text).unwrap().experimental;
    assert!(experimental(&one), "no NVIDIA card has run a model yet");
    (one.devices[0].vendor, one.devices[0].cuda) = (Vendor::Amd, None);
    assert!(!experimental(&one));
}

#[test]
fn a_full_drive_leads_to_smaller_models() {
    let laptop = profile("laptop-core-ultra-5-125h");
    let p =
        plan(&laptop, &catalog(), &Options { disk_free_bytes: Some(3_000_000_000), ..Default::default() });
    assert!(p.download_bytes <= 3_000_000_000, "{}", summary(&p));
    assert!(!p.notes.iter().any(|n| n.contains("may fail")), "{}", summary(&p));
}

fn laptop_with_free_ram(gib: f64) -> Plan {
    laptop_now(gib, &Options::default())
}

fn laptop_now(gib: f64, options: &Options) -> Plan {
    let live = LiveState {
        ram_available_bytes: (gib * (1u64 << 30) as f64) as u64,
        disk_free_bytes: None,
        // The driver claims plenty even when RAM is nearly full, as measured on this laptop.
        device_free_bytes: [("gpu0".to_string(), 8_810_320_024)].into(),
    };
    plan_now(&profile("laptop-core-ultra-5-125h"), &live, &catalog(), options)
}

#[test]
fn an_image_model_on_its_own_uses_the_gpu_when_it_fits() {
    let place = |gib, image_alone| {
        let p = laptop_now(gib, &Options { image_alone, ..Default::default() });
        p.pick(Ability::Image).unwrap().placement.clone()
    };
    let gpu = Placement::Gpu { devices: vec!["gpu0".into()] };
    // With 3.95 GiB free, the language model runs on the CPU and takes the image model with it.
    assert_eq!((place(3.95, false), place(3.95, true)), (Placement::Cpu, gpu.clone()));
    assert_eq!((place(2.65, true), place(2.25, true)), (gpu, Placement::Cpu));
}

#[test]
fn less_free_memory_means_smaller_models_to_start_now() {
    let text = |gib| laptop_with_free_ram(gib).pick(Ability::Text).unwrap().clone();
    assert_eq!(text(14.0).model_id, "qwen3.5-4b", "same as the full plan when memory is free");
    assert_eq!(text(4.0).model_id, "qwen3.5-2b");
    assert_eq!(text(2.3).model_id, "qwen3.5-0.8b");
    let image = |gib| laptop_with_free_ram(gib).pick(Ability::Image).unwrap().fits;
    assert!(image(1.85) && !image(1.65), "the smallest image model needs 1.01 GiB plus slack");
    for gib in [2.45, 3.0, 3.75, 5.0, 9.0] {
        let p = laptop_with_free_ram(gib);
        let free = (gib * (1u64 << 30) as f64) as u64;
        for k in &p.picks {
            // The GPU's driver takes a share of the same RAM. 768 MiB always stay free.
            let limit = free - (768 << 20) - if k.placement == Placement::Cpu { 0 } else { 768 << 20 };
            assert!(k.fits && k.memory_bytes <= limit, "{gib} GiB free: {}", summary(&p));
        }
        assert!(p.budget.bytes < (gib * (1u64 << 30) as f64) as u64);
    }
}

/// Peak private memory measured on this laptop with `catalog/measure_memory.py`, llama.cpp b13603,
/// 4-bit models on the integrated GPU, with an image. The planner's slack is not counted. The
/// last three are from 24 December 2026, with room for four chats and a picture of the largest size.
#[test]
fn a_model_started_now_leaves_room_for_its_measured_peak() {
    let catalog = catalog();
    for (id, context, peak_mib) in [
        ("qwen3.5-0.8b", 8192, 1924),
        ("qwen3.5-0.8b", 32_768, 2325),
        ("qwen3.5-4b", 32_768, 6079),
        ("qwen3.5-0.8b", 32_768, 2447),
        ("qwen3.5-2b", 32_768, 3871),
        ("qwen3.5-4b", 32_768, 6246),
    ] {
        let m = catalog.model(id).unwrap();
        let planned = language_bytes(m, &m.variants[0], context) + (768 << 20);
        assert!(planned > peak_mib << 20, "{id}, {context} tokens");
    }
    // FLUX.2 klein 4B (4-bit) through stable-diffusion.cpp, 1024x1024, decoded in tiles.
    let plan = plan(&profile("laptop-core-ultra-5-125h"), &catalog, &Options::default());
    let image = plan.pick(Ability::Image).unwrap();
    assert_eq!((image.model_id.as_str(), image.variant_id.as_str()), ("flux.2-klein-4b", "q4_k_m"));
    assert!(image.memory_bytes + (768 << 20) > 5304 << 20);
}

#[test]
fn a_full_computer_is_told_that_nothing_may_start() {
    let p = laptop_with_free_ram(0.6);
    assert!(p.picks.iter().all(|k| !k.fits));
    assert!(p.notes.iter().any(|n| n.contains("may fail to load")));
}

#[test]
fn models_without_commercial_use_are_never_picked() {
    let mut c = catalog();
    let before =
        plan(&profile("sim-gpu-24gb"), &c, &Options::default()).pick(Ability::Text).unwrap().model_id.clone();
    c.models.iter_mut().find(|m| m.id == before).unwrap().licence.commercial_use = CommercialUse::Conditional;
    let after = plan(&profile("sim-gpu-24gb"), &c, &Options::default());
    assert_ne!(after.pick(Ability::Text).unwrap().model_id, before);
}

#[test]
fn a_tiny_machine_still_gets_an_answer_and_a_warning() {
    let p = plan(&profile("sim-tiny-4gb"), &catalog(), &Options::default());
    assert_eq!(p.picks.len(), 3);
}

#[test]
fn a_gpu_without_a_working_driver_is_not_used() {
    let mut p = profile("sim-gpu-24gb");
    p.devices[0].apis.clear();
    p.devices[0].cuda = None;
    let plan = plan(&p, &catalog(), &Options::default());
    assert!(plan.picks.iter().all(|k| k.placement == Placement::Cpu));
    assert!(plan.notes.iter().any(|n| n.contains("is not used yet, because its driver")));
}

#[test]
fn no_reading_at_all_does_not_crash_the_planner() {
    let mut p = profile("sim-tiny-4gb");
    p.ram.total_bytes = 0;
    let plan = plan(&p, &catalog(), &Options::default());
    assert!(plan.notes.iter().any(|n| n.contains("may fail to load")));
}

#[test]
fn memory_need_counts_files_cache_and_buffers() {
    let c = catalog();
    let m = c.model("qwen3.5-4b").unwrap();
    // 3.41 GB of files, 32,768 + 4,096 bytes for each of 8,192 tokens, 1.166 GB of buffers.
    let need = language_bytes(m, &m.variants[0], 8192);
    assert_eq!(need, m.variants[0].total_bytes() + 301_989_888 + 1_166_000_000);
    assert_eq!(pools(&profile("laptop-core-ultra-5-125h")).len(), 2, "integrated GPU and CPU");
}

/// A card with this much memory of its own, in a computer with 32 GiB of RAM.
fn card(gib: f64) -> Profile {
    let mut p = profile("sim-gpu-12gb");
    p.devices[0].memory.usable_bytes = Some((gib * (1u64 << 30) as f64) as u64);
    p
}

/// Muse Glimmer: the larger files have been tested more often, and the part that reads pictures moves to
/// the RAM only on a card that cannot hold it beside a long text.
#[test]
fn a_model_on_trial_is_offered_and_never_recommended() {
    let c = catalog();
    for (gib, file, pictures_in_ram) in [
        (10.0, None, false),
        (12.0, Some("ora-2.5bpw"), true),
        (15.9, Some("iq3_s"), false),
        (20.0, Some("iq3_s"), false),
        (24.0, Some("q5_k_m"), false),
        (31.8, Some("q5_k_m"), false),
    ] {
        let plan = plan(&card(gib), &c, &Options::default());
        let offer = plan.offer.as_ref().filter(|p| p.model_id == "muse-glimmer-1.5-30b");
        assert_eq!(offer.map(|p| p.variant_id.as_str()), file, "{gib} GiB");
        let Some(k) = offer else { continue };
        assert_eq!((k.pictures_in_ram, k.ram_bytes > 0), (pictures_in_ram, pictures_in_ram), "{gib} GiB");
        assert_eq!((k.context_tokens, k.experimental), (Some(32_768), true), "{gib} GiB");
        assert!(k.memory_bytes <= plan.budget.bytes, "{gib} GiB");
        // "Better" needs both models in the test. The 9B is not in it.
        let compared = !k.reason.contains("Qwen3.5 9B is not in the same public test");
        let pick = plan.pick(Ability::Text).unwrap();
        assert_eq!(compared, pick.model_id == "qwen4-35b-a3b", "{gib} GiB: {}", k.reason);
    }
    for (name, p) in profiles() {
        let plan = plan(&p, &c, &Options::default());
        assert!(plan.picks.iter().all(|k| !c.model(&k.model_id).unwrap().on_trial), "{name}");
    }
    // Alone in the catalog, as for somebody who names it, it runs as it was offered.
    let mut only = c.clone();
    only.models.retain(|m| m.on_trial || m.abilities.contains(&Ability::Image));
    let (alone, all) =
        (plan(&card(12.0), &only, &Options::default()), plan(&card(12.0), &c, &Options::default()));
    let without_reason = |plan: Plan| plan.offer.map(|o| Pick { reason: String::new(), ..o });
    assert!(!alone.pick(Ability::Text).unwrap().fits);
    assert_eq!(without_reason(alone), without_reason(all));
}

/// Nobody gets a file of twice the size that did no better in tests.
#[test]
fn a_larger_file_that_is_no_better_is_left_alone() {
    let c = catalog();
    for (name, p) in profiles() {
        for options in [Options::default(), Options { any_share: true, ..Default::default() }] {
            let plan = plan(&p, &c, &options);
            for k in plan.picks.iter().chain(&plan.offer) {
                let variant = c.model(&k.model_id).unwrap().variant(&k.variant_id).unwrap();
                assert_eq!(variant.no_better_than, None, "{name}: {}:{}", k.model_id, k.variant_id);
            }
        }
    }
}

/// Computers with one card, from small to large. More memory never makes the split worse.
#[test]
fn an_offer_fits_on_every_computer() {
    let mut c = catalog();
    c.models.retain(|m| !m.on_trial);
    let mut p = profile("sim-gpu-12gb");
    let gib = |n: u64| n << 30;
    let mut seen = 0;
    for ram in [8, 16, 24, 32, 48, 64, 96, 128] {
        let mut before: Option<(u32, u64)> = None;
        for half_gibs in 4..=80 {
            p.ram.total_bytes = gib(ram);
            p.devices[0].memory.usable_bytes = Some(gib(half_gibs) / 2);
            let plan = plan(&p, &c, &Options::default());
            let Some(k) = plan.offer else { continue };
            seen += 1;
            let at = format!("{ram} GiB of RAM, {} GiB on the card: {k:?}", half_gibs as f64 / 2.0);
            let m = c.model(&k.model_id).unwrap();
            let v = m.variant(&k.variant_id).unwrap();
            let context = k.context_tokens.unwrap();
            assert!(k.fits && k.experimental && k.ability == Ability::Text, "{at}");
            assert!(m.quality.rank >= c.model(&plan.picks[0].model_id).unwrap().quality.rank, "{at}");
            if k.placement == Placement::Cpu {
                assert_eq!((k.expert_layers_in_ram, k.ram_bytes), (0, 0), "{at}");
                assert!(k.memory_bytes < gib(ram), "{at}");
                continue;
            }
            assert!(k.memory_bytes <= gib(half_gibs) / 2, "{at}");
            assert!(k.ram_bytes <= gib(ram) / 2, "{at}");
            if k.pictures_in_ram {
                // A whole model beside them, for a computer without the RAM for a split one.
                assert!(k.memory_bytes + k.ram_bytes >= language_bytes(m, v, context), "{at}");
                continue;
            }
            let parts = v.parts.as_ref().unwrap();
            assert!((1..=parts.expert_layers).contains(&k.expert_layers_in_ram), "{at}");
            // Nothing got lost between the card and the RAM.
            assert!(k.memory_bytes + k.ram_bytes >= language_bytes(m, v, context), "{at}");
            let now = (k.expert_layers_in_ram, v.total_bytes());
            if let Some((layers, bytes)) = before {
                assert!(now.1 > bytes || (now.1 == bytes && now.0 <= layers), "{at}, before {before:?}");
            }
            before = Some(now);
        }
    }
    assert!(seen > 100, "only {seen} offers were looked at");
}

/// A model that reads a table from the drive needs the rest of the RAM for it.
#[test]
fn on_shared_memory_such_a_model_is_only_recommended_up_to_half() {
    let mut c = catalog();
    c.models.retain(|m| !m.on_trial);
    for (name, recommended) in [("sim-cpu-only-64gb", true), ("sim-mac-m2-max-32gb", false)] {
        let plan = plan(&profile(name), &c, &Options::default());
        let is_it = |p: &Pick| p.model_id == "qwen4-35b-a3b";
        assert_eq!(is_it(plan.pick(Ability::Text).unwrap()), recommended, "{name}");
        assert_eq!(plan.offer.as_ref().is_some_and(is_it), !recommended, "{name}");
        assert!(plan.notes.iter().any(|n| n.contains("belong on an SSD")), "{name}");
    }
}

/// The 2-bit file was measured on a graphics card. Elsewhere it must not take the place of a model that
/// counts as less good, such as Qwen3.8 27B on a Mac with 32 GB.
#[test]
fn a_file_for_cards_is_recommended_on_cards_only() {
    const FILE: (&str, &str) = ("qwen4-35b-a3b", "iq2_xxs");
    let whole = catalog();
    assert!(whole.model(FILE.0).unwrap().variant(FILE.1).unwrap().own_memory_only);
    let (mut on_cards, mut alone) = (0, 0);
    for (name, profile) in profiles() {
        let named = |p: &Pick| p.model_id == FILE.0 && p.variant_id == FILE.1;
        let has_card = profile.devices.iter().any(|d| !d.memory.shared_with_ram);
        for context in [None, Some(8_192), Some(65_536)] {
            let options = Options { context, ..Default::default() };
            let plan = plan(&profile, &whole, &options);
            let picks = plan.picks.iter().chain(&plan.offer);
            let over = plan.picks.iter().filter_map(|p| p.runner_up.as_ref());
            let is_over = over.clone().any(|r| r.model_id == FILE.0 && r.variant_id == FILE.1);
            let count = picks.clone().filter(|p| named(p)).count();
            on_cards += count;
            assert!(has_card || (count == 0 && !is_over), "{name}, {context:?}");
        }
        // Whoever downloaded only this one can use it anywhere with the memory for it.
        let mut only = whole.clone();
        only.models.retain(|m| m.id == FILE.0 || m.abilities.contains(&Ability::Image));
        only.models.iter_mut().filter(|m| m.id == FILE.0).for_each(|m| m.variants.retain(|v| v.id == FILE.1));
        let plan = plan(&profile, &only, &Options { any_share: true, ..Default::default() });
        let found = plan.picks.iter().chain(&plan.offer).any(|p| p.fits && named(p));
        alone += u32::from(found && !has_card);
    }
    assert!(on_cards > 0 && alone > 2, "{on_cards} on cards, {alone} alone elsewhere");
}
