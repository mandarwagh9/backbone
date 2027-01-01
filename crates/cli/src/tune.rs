//! `backbone tune`, and applying its results.

use crate::{paths, recommend, run};
use backbone_engines::{Release, llama};
use backbone_planner::pools;
use backbone_probe::Detection;
use backbone_schemas::*;
use backbone_store::Store;
use backbone_tuner::{
    Experts, Record, Records, Sample, Session, Setup, candidates, key, split_candidates, tune,
};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

/// Tokens per answer. Short, because every setup answers four questions.
const ANSWER: u32 = 64;

fn name(engine: &Release) -> String {
    format!("{} {}", engine.name, engine.version)
}

fn key_of(profile: &Profile, place: &Placement, pick: &Pick, engine: &Release) -> String {
    let layers = if *place == Placement::Cpu { 0 } else { pick.expert_layers_in_ram };
    key(profile, place, layers, &name(engine), &pick.model_id, &pick.variant_id)
}

/// The saved result for a model on this hardware, in the place where the planner puts it.
pub fn record(profile: &Profile, place: &Placement, pick: &Pick, engine: &Release) -> Option<Record> {
    Records::load(&paths::tuning()).get(&key_of(profile, place, pick, engine)).cloned()
}

pub fn measurement(r: &Record, engine: &Release) -> Measurement {
    Measurement {
        value: r.tokens_per_second,
        unit: SpeedUnit::TokensPerSecond,
        // The first answer of a session is not part of the median.
        runs: r.sessions.iter().map(|s| s.0.len() as u32 - 1).sum(),
        date: r.date.clone(),
        conditions: format!("on {}, {}, context {}", r.setup, name(engine), r.context_tokens),
    }
}

pub fn tune_model(catalog: &Catalog, wanted: Option<&str>) -> Result<(), String> {
    let store = Store::new(paths::models());
    let found = backbone_probe::detect(store.dir());
    let profile = &found.profile;
    let choice = run::choose(catalog, profile, &found.live, Ability::Text, |_, v| store.has(v), wanted)?;
    if let Some(note) = &choice.note {
        eprintln!("{note}");
    }
    let pick = &choice.pick;
    let (engine, planned) = run::prepare(catalog, &store, profile, pick, true)?;
    let place = run::placed(pick, &planned.devices);
    let used = profile.devices.iter().filter(|d| match &place {
        Placement::Gpu { devices } => devices.contains(&d.id),
        Placement::Cpu => false,
    });
    let shares_ram = used.clone().count() > 0 && used.clone().all(|d| d.memory.shared_with_ram);
    let setups = match pick.expert_layers_in_ram {
        layers if layers > 0 && !planned.devices.is_empty() => {
            split_candidates(layers, holds_all_experts(catalog, &found, pick))
        }
        _ => candidates(&profile.cpu, !planned.devices.is_empty(), shares_ram),
    };
    println!(
        "Measuring {} setups for {}. Other programs that are busy now will distort the result.\n",
        setups.len(),
        recommend::name(catalog, &pick.model_id, &pick.variant_id)
    );
    println!("  {:<24}{:>14}{:>14}{:>18}", "", "first answer", "later answers", "time per answer");

    let log = paths::logs().join("llama-server.log");
    let mut measured = 0;
    let mut measure = |setup: &Setup| {
        if measured == setups.len() {
            println!("  Again, in reverse order:");
        }
        measured += 1;
        let result =
            llama::Server::start(&engine.program, &apply(&planned, setup), &log).and_then(|mut server| {
                let samples: Result<Vec<_>, String> = questions()
                    .iter()
                    .map(|q| {
                        let reply = server.chat(
                            &[json!({ "role": "user", "content": q })],
                            Some(ANSWER),
                            &mut |_| {},
                        )?;
                        if reply.tokens < ANSWER / 2 {
                            return Err("the answers are too short to time".into());
                        }
                        Ok(Sample {
                            prompt_seconds: reply.prompt_seconds,
                            tokens_per_second: reply.tokens_per_second,
                        })
                    })
                    .collect();
                samples.map(Session)
            });
        match &result {
            Ok(s) => println!(
                "  {:<24}{:>10.1} t/s{:>10.1} t/s{:>16.1} s",
                setup.to_string(),
                s.0[0].tokens_per_second,
                s.tokens_per_second(),
                s.seconds_per_answer()
            ),
            Err(e) => println!("  {:<24}failed: {e}", setup.to_string()),
        }
        result
    };
    let outcome = tune(&setups, &mut measure)?;

    let all: Vec<Sample> = outcome.sessions.iter().flat_map(|s| s.0[1..].iter().copied()).collect();
    // `Session` leaves out its first sample, so a stand-in goes there.
    let speed = Session([&all[..1], &all[..]].concat()).tokens_per_second();
    let record = Record {
        setup: outcome.setup,
        sessions: outcome.sessions,
        tokens_per_second: speed,
        context_tokens: planned.context_tokens,
        date: today(),
    };
    let file = paths::tuning();
    Records::load(&file)
        .save(&file, key_of(profile, &place, pick, engine.release), record)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    println!();
    match outcome.saved {
        Some(0.0) => {
            if let Some(setup) = outcome.unconfirmed {
                println!(
                    "Running on {setup} came first at the start, but the gain did not hold up when repeated."
                );
            }
            println!("Staying with {}.", outcome.setup);
        }
        Some(saved) => println!(
            "Using {} from now on. A question with a typical answer takes at least {:.0}% less time than on {}.",
            outcome.setup,
            saved * 100.0,
            setups[0]
        ),
        None => println!("Using {} from now on, because {} did not work.", outcome.setup, setups[0]),
    }
    println!("Measured speed: {speed:.1} tokens per second.");
    Ok(())
}

pub fn apply(planned: &llama::Settings, setup: &Setup) -> llama::Settings {
    let mut s = planned.clone();
    if !setup.gpu {
        s.devices.clear();
    }
    s.threads = setup.threads;
    match setup.experts {
        Experts::Planned => {}
        Experts::LayersInRam(n) => s.expert_layers_in_ram = n,
        Experts::Cached => s.expert_cache = true,
    }
    s
}

/// Whether the RAM that is free now can hold all experts of a model.
fn holds_all_experts(catalog: &Catalog, found: &Detection, pick: &Pick) -> bool {
    let variant = catalog.model(&pick.model_id).and_then(|m| m.variant(&pick.variant_id));
    let Some(parts) = variant.and_then(|v| v.parts.as_ref()) else { return false };
    let ram = pools(&found.profile).pop().expect("the CPU is always there").limited_to(&found.live).total();
    parts.expert_bytes + parts.embedding_bytes + (1 << 30) <= ram
}

/// Four unrelated questions of different lengths, so that no answer comes from a cache. Every
/// setup gets the same ones.
fn questions() -> [String; 4] {
    let notes = |topic: &str, n: usize| -> String {
        (1..=n)
            .map(|i| format!("Note {i}: the {topic} report for week {i} lists {} items. ", i * 7 % 40))
            .collect()
    };
    [
        "Write a long story about a lighthouse keeper.".into(),
        format!("{}Write a long summary of these notes.", notes("harbour", 8)),
        format!("{}Write a long letter about these notes.", notes("railway", 30)),
        "Describe in detail how bread is made, from the field to the table, step by step.".into(),
    ]
}

/// Today in UTC, as `2026-12-22`.
pub fn today() -> String {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    date((seconds / 86_400) as i64)
}

/// Days since 1970 to a calendar date (Howard Hinnant's `civil_from_days`).
fn date(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{:02}", doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_right() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(19_782), "2024-02-29");
        assert_eq!(date(20_809), "2026-12-22");
    }

    #[test]
    fn the_cpu_setup_drops_the_gpu() {
        let planned = llama::Settings {
            name: "m:v".into(),
            weights: "m".into(),
            projector: None,
            context_tokens: 4096,
            devices: vec!["Vulkan0".into()],
            expert_layers_in_ram: 30,
            pictures_in_ram: false,
            expert_cache: false,
            table_on_drive: false,
            threads: None,
            parallel: 1,
            always_thinks: None,
        };
        let cpu = apply(&planned, &Setup { threads: Some(4), ..Default::default() });
        assert!(cpu.devices.is_empty() && cpu.threads == Some(4) && cpu.context_tokens == 4096);
        let split = |experts| {
            let s = apply(&planned, &Setup { gpu: true, threads: None, experts });
            assert_eq!(s.devices, ["Vulkan0"]);
            (s.expert_layers_in_ram, s.expert_cache)
        };
        assert_eq!(split(Experts::Planned), (30, false));
        assert_eq!(split(Experts::LayersInRam(26)), (26, false));
        assert!(split(Experts::Cached).1);
    }

    /// The card is busy, so the model is measured on the CPU. Later the card is free again.
    #[test]
    fn a_result_from_the_cpu_does_not_replace_the_gpu() {
        let profile = include_str!("../../../fixtures/profiles/sim-gpu-8gb.json");
        let (catalog, profile) = (crate::catalog(), Profile::from_json(profile).unwrap());
        let placed = |free_on_card: u64| {
            let live = LiveState {
                ram_available_bytes: 12 << 30,
                disk_free_bytes: None,
                device_free_bytes: [("gpu0".to_string(), free_on_card)].into(),
            };
            let wanted = Some("qwen3.5-4b:q4_k_m");
            run::choose(&catalog, &profile, &live, Ability::Text, |_, _| true, wanted).unwrap().pick
        };
        let (busy, free) = (placed(1 << 30), placed(8 << 30));
        println!("busy: {:?}, free: {:?}", busy.placement, free.placement);
        assert_eq!(busy.placement, Placement::Cpu);
        assert!(matches!(free.placement, Placement::Gpu { .. }));

        // What `tune_model` does while the card is busy.
        let setups = candidates(&profile.cpu, false, false);
        let k = |p: &Pick| key_of(&profile, &p.placement, p, &llama::RELEASE);
        let saved = (k(&busy), setups[0]);
        // What `run::start` does when the card is free.
        let planned = llama::Settings {
            name: "m:v".into(),
            weights: "m".into(),
            projector: None,
            context_tokens: 4096,
            devices: vec!["Vulkan0".into()],
            expert_layers_in_ram: 30,
            pictures_in_ram: false,
            expert_cache: false,
            table_on_drive: false,
            threads: None,
            parallel: 1,
            always_thinks: None,
        };
        let settings = if k(&free) == saved.0 { apply(&planned, &saved.1) } else { planned };
        assert_eq!(settings.devices, ["Vulkan0"], "the model leaves the graphics card");
    }
}
