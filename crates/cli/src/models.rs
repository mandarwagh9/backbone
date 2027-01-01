//! `backbone pull` and `backbone list`.

use crate::{doctor::gib, engine, paths, progress::say, recommend, run};
use backbone_planner::{Options, api, download_key, plan};
use backbone_schemas::*;
use backbone_store::{Progress, Store};
use std::{
    io::{IsTerminal, Write, stderr},
    path::PathBuf,
    sync::OnceLock,
    time::{Duration, Instant},
};

/// Finds the variants a user asked for. `recommended` is only called when it is needed, because
/// it has to look at the hardware. Models whose engine cannot run on this system are left out.
fn select<'a>(
    catalog: &'a Catalog,
    wanted: &str,
    recommended: impl FnOnce() -> (Plan, Os),
) -> Result<Vec<(&'a Model, &'a Variant)>, String> {
    let abilities = match wanted {
        "text" => vec![Ability::Text],
        "vision" => vec![Ability::Vision],
        "image" => vec![Ability::Image],
        "all" => Ability::ALL.to_vec(),
        name => return Ok(vec![by_name(catalog, name)?]),
    };
    let (plan, os) = recommended();
    let mut out: Vec<(&Model, &Variant)> = Vec::new();
    let mut blocked = String::new();
    let able = |a: &Ability| match run::engine_for(*a).runs_on(&os) {
        Ok(()) => true,
        Err(why) => {
            blocked = why;
            false
        }
    };
    for pick in abilities.into_iter().filter(able).filter_map(|a| plan.pick(a)) {
        let model = catalog.model(&pick.model_id).expect("plans name catalog models");
        let variant = model.variant(&pick.variant_id).expect("plans name catalog variants");
        if !out.iter().any(|(m, v)| (&m.id, &v.id) == (&model.id, &variant.id)) {
            out.push((model, variant));
        }
    }
    if !blocked.is_empty() {
        eprintln!("Left out: {blocked}.");
    }
    if out.is_empty() { Err("there is nothing to download".into()) } else { Ok(out) }
}

pub fn by_name<'a>(catalog: &'a Catalog, name: &str) -> Result<(&'a Model, &'a Variant), String> {
    let (id, variant) = name.split_once(':').map_or((name, None), |(m, v)| (m, Some(v)));
    let model = catalog.model(id).ok_or_else(|| {
        let known: Vec<_> = catalog.models.iter().map(|m| m.id.as_str()).collect();
        format!("there is no model called {id}. Known models: {}", known.join(", "))
    })?;
    let found = match variant {
        Some(v) => model.variant(v),
        None => model.variants.first(),
    };
    found.map(|v| (model, v)).ok_or_else(|| {
        let known: Vec<_> = model.variants.iter().map(|v| v.id.as_str()).collect();
        format!("{id} comes in these versions: {}", known.join(", "))
    })
}

/// The length of text that the person asked for with `--context`. It holds for the whole program, also
/// for the plan that the page shows.
static CONTEXT: OnceLock<u32> = OnceLock::new();

/// To be called once, before anything is planned.
pub fn set_context(tokens: Option<u32>) {
    if let Some(tokens) = tokens {
        let _ = CONTEXT.set(tokens);
    }
}

/// From the least that a chat can live with to the most that a model in the catalog can read.
pub fn context_range() -> impl clap::builder::TypedValueParser<Value = u32> {
    clap::value_parser!(u32).range(4096..=262_144)
}

pub fn context() -> Option<u32> {
    CONTEXT.get().copied()
}

/// Planner options for the drive that holds the models. What is already there counts for a model, and
/// the engines that are still missing take their share.
pub fn drive(store: &Store, catalog: &Catalog, profile: &Profile, live: &LiveState) -> Options {
    let engines: u64 = [Ability::Text, Ability::Image]
        .into_iter()
        .map(|a| engine::with(api(profile, a), a))
        .filter(|e| e.runs_on(&profile.os).is_ok() && e.installed(&paths::engines()).is_none())
        .map(|e| e.room())
        .sum();
    let variants = catalog.models.iter().flat_map(|m| m.variants.iter().map(move |v| (m, v)));
    Options {
        disk_free_bytes: live.disk_free_bytes.map(|free| free.saturating_sub(engines)),
        missing_bytes: variants.map(|(m, v)| (download_key(m, v), store.missing_bytes(v))).collect(),
        context: context(),
        ..Default::default()
    }
}

pub fn pull(catalog: &Catalog, wanted: &str) -> Result<(), String> {
    let store = Store::new(paths::models());
    let free = || backbone_probe::free_disk(store.dir());
    let chosen = select(catalog, wanted, || {
        let found = backbone_probe::detect(store.dir());
        let plan = plan(&found.profile, catalog, &drive(&store, catalog, &found.profile, &found.live));
        (plan, found.profile.os)
    })?;
    for (model, variant) in chosen {
        let name = recommend::name(catalog, &model.id, &variant.id);
        if store.has(variant) {
            println!("{name} is already downloaded.");
            continue;
        }
        println!(
            "Downloading {name} by {}, {} to go. Licence: {}, {}",
            model.publisher,
            gib(store.missing_bytes(variant)),
            model.licence.id,
            model.licence.url
        );
        if let Some(rules) = &model.licence.usage_policy {
            println!("{} also has rules for its use: {rules}", model.publisher);
        }
        let mut display = Display::new();
        let result = store.download(variant, free(), &mut |p| display.show(p));
        display.finish();
        result.map_err(|e| e.to_string())?;
        println!("{name} is ready. Every file matches its published SHA-256.");
    }
    Ok(())
}

/// A measured speed in words.
pub fn speed(m: &Measurement) -> String {
    let unit = match m.unit {
        SpeedUnit::TokensPerSecond => "tokens per second",
        SpeedUnit::SecondsPerImage => "seconds per image",
    };
    let runs = if m.runs == 1 { "run" } else { "runs" };
    format!("{:.1} {unit} {} ({} {runs}, {})", m.value, m.conditions, m.runs, m.date)
}

pub fn list(catalog: &Catalog) -> Result<(), String> {
    let store = Store::new(paths::models());
    println!("Models are kept in {}\n", paths::display(store.dir()));
    let rows: Vec<[String; 4]> = catalog
        .models
        .iter()
        .flat_map(|m| m.variants.iter().map(move |v| (m, v)))
        .map(|(m, v)| {
            let (total, missing) = (v.total_bytes(), store.missing_bytes(v));
            let state = match missing {
                0 => "downloaded".to_string(),
                n if n < total => format!("{:.0}% downloaded", 100.0 * (total - n) as f64 / total as f64),
                _ => String::new(),
            };
            let abilities: Vec<_> = m.abilities.iter().map(Ability::to_string).collect();
            [format!("{}:{}", m.id, v.id), abilities.join(", "), gib(total), state]
        })
        .collect();
    let width = |i: usize| rows.iter().map(|r| r[i].len()).max().unwrap_or(0);
    let (a, b, c) = (width(0), width(1), width(2));
    for r in &rows {
        println!("{}", format!("{:<a$}  {:<b$}  {:>c$}  {}", r[0], r[1], r[2], r[3]).trim_end());
    }
    Ok(())
}

/// Progress on stderr: one moving line in a terminal, a few plain lines in a log.
pub struct Display {
    terminal: bool,
    file: PathBuf,
    start: Option<(Instant, u64)>,
    drawn: Option<Instant>,
    tenth: u64,
}

impl Display {
    pub fn new() -> Display {
        let terminal = stderr().is_terminal();
        Display { terminal, file: PathBuf::new(), start: None, drawn: None, tenth: 0 }
    }

    pub fn show(&mut self, p: Progress) {
        if self.file != p.file.path {
            self.finish();
            *self = Display {
                file: p.file.path.clone(),
                start: Some((Instant::now(), p.done)),
                ..Display::new()
            };
        }
        let done = p.done == p.file.bytes;
        let tenth = p.done * 10 / p.file.bytes;
        let due = match self.terminal {
            true => done || self.drawn.is_none_or(|t| t.elapsed() > Duration::from_millis(200)),
            false => self.drawn.is_none() || tenth > self.tenth,
        };
        if !due {
            return;
        }
        self.drawn = Some(Instant::now());
        self.tenth = tenth;
        let (since, first) = self.start.expect("set above");
        let speed = (p.done - first.min(p.done)) as f64 / since.elapsed().as_secs_f64().max(0.001) / 1e6;
        let name = p.file.path.file_name().unwrap_or_default().to_string_lossy();
        let percent = 100.0 * p.done as f64 / p.file.bytes as f64;
        let line = format!("  {name}  {percent:>3.0}% of {}  {speed:.1} MB/s", gib(p.file.bytes));
        if self.terminal {
            let _ = write!(stderr(), "\r{line:<78}").and_then(|()| stderr().flush());
        } else {
            say(line);
        }
    }

    pub fn finish(&mut self) {
        if self.terminal && self.drawn.take().is_some() {
            say("");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(wanted: &str) -> Result<Vec<String>, String> {
        let catalog = crate::catalog();
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let recommended = || {
            let profile = Profile::from_json(laptop).unwrap();
            (plan(&profile, &catalog, &Options::default()), profile.os)
        };
        Ok(select(&catalog, wanted, recommended)?.iter().map(|(m, v)| format!("{}:{}", m.id, v.id)).collect())
    }

    #[test]
    fn words_mean_the_recommended_models() {
        assert_eq!(names("text").unwrap(), ["qwen3.5-4b:q4_k_m"]);
        assert_eq!(names("vision").unwrap(), ["qwen3.5-4b:q4_k_m"]);
        assert_eq!(names("all").unwrap(), ["qwen3.5-4b:q4_k_m", "flux.2-klein-4b:q4_k_m"], "shared once");
    }

    #[test]
    fn a_model_can_be_named() {
        assert_eq!(names("qwen3.5-9b").unwrap(), ["qwen3.5-9b:q4_k_m"]);
        assert_eq!(names("qwen3.5-9b:q8_0").unwrap(), ["qwen3.5-9b:q8_0"]);
        assert!(names("qwen3.5-9b:q1").unwrap_err().contains("q4_k_m, q6_k, q8_0"));
        assert!(names("nope").unwrap_err().contains("sdxs-512"));
    }
}
