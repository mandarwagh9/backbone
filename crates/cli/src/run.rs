//! `backbone run`.

use crate::{
    doctor::gib,
    engine::{self, Ready},
    guard, images,
    models::{self, Display},
    paths,
    progress::say,
    recommend, tune,
};
use backbone_engines::{Release, diffusion, llama};
use backbone_planner::{Options, expected_speed, plan, plan_now, pools};
use backbone_schemas::*;
use backbone_store::{Progress, Store};
use serde_json::{Value, json};
use std::{
    io::{IsTerminal, Read, Write, stdin, stdout},
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

#[derive(clap::Subcommand)]
pub enum Run {
    /// Ask a language model something, or chat with it when no question is given
    Text {
        /// The question. Without it, Backbone reads piped input or starts a chat.
        prompt: Option<String>,
        /// Use this downloaded model, for example `qwen3.5-4b` or `qwen3.5-4b:q6_k`
        #[arg(long)]
        model: Option<String>,
        /// Longest answer, in tokens
        #[arg(long, default_value_t = 2048)]
        max_tokens: u32,
    },
    /// Ask a model about a picture
    Vision {
        /// A PNG, JPEG, BMP or GIF file
        image: PathBuf,
        /// What to ask about it
        #[arg(default_value = "Describe this image.")]
        prompt: String,
        /// Use this downloaded model, for example `qwen3.5-4b` or `qwen3.5-4b:q6_k`
        #[arg(long)]
        model: Option<String>,
        /// Longest answer, in tokens
        #[arg(long, default_value_t = 2048)]
        max_tokens: u32,
    },
    /// Make a picture from a description
    Image {
        /// What the picture should show
        prompt: String,
        /// Where to save it. The ending decides the format: .png, .jpg or .webp
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// The same number and prompt give the same picture again. Random when left out
        #[arg(long)]
        seed: Option<u32>,
        /// Use this downloaded model, for example `sdxs-512`
        #[arg(long)]
        model: Option<String>,
    },
}

pub fn run(catalog: &Catalog, what: Run) -> Result<(), String> {
    match what {
        Run::Text { prompt, model, max_tokens } => text(catalog, prompt, model.as_deref(), max_tokens),
        Run::Vision { image, prompt, model, max_tokens } => {
            let bytes =
                std::fs::read(&image).map_err(|e| format!("could not read {}: {e}", image.display()))?;
            let message =
                llama::image_message(&bytes, &prompt).map_err(|e| format!("{}: {e}", image.display()))?;
            let (mut server, _) = load(catalog, Ability::Vision, model.as_deref())?;
            answer(&mut server, &mut Vec::new(), message, max_tokens)
        }
        Run::Image { prompt, output, seed, model } => {
            images::image(catalog, prompt, output, seed, model.as_deref())
        }
    }
}

fn text(catalog: &Catalog, prompt: Option<String>, wanted: Option<&str>, limit: u32) -> Result<(), String> {
    let prompt = match prompt {
        None if !stdin().is_terminal() => {
            let mut input = String::new();
            stdin().read_to_string(&mut input).map_err(|e| format!("could not read the question: {e}"))?;
            Some(input)
        }
        given => given,
    };
    if prompt.as_ref().is_some_and(|p| p.trim().is_empty()) {
        return Err("the question is empty".into());
    }

    let (mut server, _) = load(catalog, Ability::Text, wanted)?;
    let mut messages: Vec<Value> = Vec::new();
    if let Some(prompt) = prompt {
        return answer(&mut server, &mut messages, question(&prompt), limit);
    }
    eprintln!("Type a message and press Enter. An empty line ends the chat.");
    loop {
        eprint!("\n> ");
        let mut line = String::new();
        let read = stdin().read_line(&mut line).map_err(|e| format!("could not read the message: {e}"))?;
        if read == 0 || line.trim().is_empty() {
            return Ok(());
        }
        answer(&mut server, &mut messages, question(line.trim()), limit)?;
    }
}

fn question(text: &str) -> Value {
    json!({ "role": "user", "content": text })
}

fn answer(
    server: &mut llama::Server,
    messages: &mut Vec<Value>,
    question: Value,
    limit: u32,
) -> Result<(), String> {
    messages.push(question);
    let mut out = stdout();
    let reply = server.chat(messages, limit, &mut |piece| {
        // A closed pipe, as with `| head`, is no reason to fail.
        let _ = out.write_all(piece.as_bytes()).and_then(|()| out.flush());
    })?;
    println!();
    eprintln!("\n[{}]", summary(&reply));
    messages.push(json!({ "role": "assistant", "content": reply.text }));
    Ok(())
}

/// Below this many tokens, the time goes to starting up and the speed says little.
const TOKENS_FOR_A_SPEED: u32 = 32;

fn summary(r: &llama::Reply) -> String {
    let mut s = format!("{} tokens", r.tokens);
    if r.tokens >= TOKENS_FOR_A_SPEED {
        s += &format!(" at {:.1} per second", r.tokens_per_second);
    }
    s += &format!(", {:.1} s to read the question", r.prompt_seconds);
    if r.cut_off {
        s += ", cut off at the token limit";
    }
    s
}

/// The engine's own names for the planned GPUs, out of those that it lists. Empty means the CPU.
/// A model that was planned for a GPU only moves to the CPU when it fits there.
pub fn engine_devices(
    profile: &Profile,
    pick: &Pick,
    release: &Release,
    list: impl FnOnce() -> Result<Vec<(String, String)>, String>,
) -> Result<Vec<String>, String> {
    if pick.placement == Placement::Cpu {
        return Ok(Vec::new());
    }
    if let Some(found) = engine::names(profile, pick, release, &list()?) {
        return Ok(found);
    }
    let gpu = recommend::place(&pick.placement, profile);
    on_cpu_instead(profile, pick, &gpu, guard::free_ram().unwrap_or(0))?;
    say(format_args!("The engine cannot use {gpu}, so the model runs on the CPU."));
    Ok(Vec::new())
}

/// Whether a model that was planned for a GPU fits in the RAM that is free now.
fn on_cpu_instead(profile: &Profile, pick: &Pick, gpu: &str, free_ram: u64) -> Result<(), String> {
    let live = LiveState { ram_available_bytes: free_ram, ..Default::default() };
    let ram = pools(profile).pop().expect("the CPU is always there").limited_to(&live).total();
    if pick.memory_bytes <= ram {
        return Ok(());
    }
    Err(format!(
        "the engine cannot use {gpu}, and {}:{} is too large for the CPU: it needs about {}, and {} of RAM is free for models right now. Choose a smaller model with --model",
        pick.model_id,
        pick.variant_id,
        gib(pick.memory_bytes),
        gib(ram)
    ))
}

/// Where a model really runs, given the names from [`engine_devices`].
pub fn placed(pick: &Pick, devices: &[String]) -> Placement {
    if devices.is_empty() { Placement::Cpu } else { pick.placement.clone() }
}

/// Finds a downloaded model with an ability and loads it. Also returns how many tokens of text fit
/// in its memory.
pub fn load(
    catalog: &Catalog,
    ability: Ability,
    wanted: Option<&str>,
) -> Result<(llama::Server, u32), String> {
    let store = Store::new(paths::models());
    let found = backbone_probe::detect(store.dir());
    let choice = choose(catalog, &found.profile, &found.live, ability, |v| store.has(v), wanted)?;
    if let Some(note) = &choice.note {
        eprintln!("{note}");
    }
    let mostly_text = choice.pick.ability == Ability::Text;
    let server = start(catalog, &store, &found.profile, &choice.pick, 1, mostly_text)?;
    Ok((server, context_tokens(&choice.pick)))
}

pub fn context_tokens(pick: &Pick) -> u32 {
    pick.context_tokens.unwrap_or(4096)
}

/// Loads the picked model. `mostly_text` applies the tuned settings when there are any, also to a model
/// that is loaded with its part for pictures. Tuning measures writing, and for a single question about
/// a picture the time to read it counts more.
pub fn start(
    catalog: &Catalog,
    store: &Store,
    profile: &Profile,
    pick: &Pick,
    parallel: u32,
    mostly_text: bool,
) -> Result<llama::Server, String> {
    let (server, _) = engine::with_second_try(profile, pick, |cuda| {
        match prepare(catalog, store, profile, pick, cuda) {
            Ok((engine, settings)) => {
                let server = start_on(&engine, settings, catalog, profile, pick, parallel, mostly_text);
                (engine.release.cuda, server)
            }
            // An engine that could not be installed is a matter of the drive or the network.
            Err(e) => (false, Err(e)),
        }
    });
    server
}

fn start_on(
    engine: &Ready,
    mut settings: llama::Settings,
    catalog: &Catalog,
    profile: &Profile,
    pick: &Pick,
    parallel: u32,
    mostly_text: bool,
) -> Result<llama::Server, String> {
    settings.parallel = parallel;
    let tuned = match mostly_text {
        true => {
            let place = placed(pick, &settings.devices);
            tune::record(profile, &place, &pick.model_id, &pick.variant_id, engine.release)
        }
        false => None,
    };
    if let Some(r) = &tuned {
        settings = tune::apply(&settings, &r.setup);
    }
    let place = match settings.devices.is_empty() {
        true => "the CPU".into(),
        false => recommend::place(&pick.placement, profile),
    };
    let name = recommend::name(catalog, &pick.model_id, &pick.variant_id);
    let state = match (mostly_text, &tuned) {
        (true, Some(_)) => ", tuned",
        (true, None) => ", not tuned yet",
        _ => "",
    };
    say(format_args!("Loading {name} on {place}{state} ..."));
    llama::Server::start(&engine.program, &settings, &paths::logs().join("llama-server.log"))
}

/// Installs the engine if needed. Returns it with the planner's settings for a model. Without `cuda` it
/// is never the one for NVIDIA cards.
pub fn prepare(
    catalog: &Catalog,
    store: &Store,
    profile: &Profile,
    pick: &Pick,
    cuda: bool,
) -> Result<(Ready, llama::Settings), String> {
    let engine = engine::ready(profile, pick, cuda, llama::devices)?;
    let variant = catalog
        .model(&pick.model_id)
        .and_then(|m| m.variant(&pick.variant_id))
        .expect("picks name catalog variants");
    let file = |role| variant.files.iter().find(|f| f.role == role).map(|f| store.path(f));

    let settings = llama::Settings {
        name: format!("{}:{}", pick.model_id, pick.variant_id),
        weights: file(FileRole::Weights).expect("the catalog is tested to have weights"),
        projector: file(FileRole::VisionProjector).filter(|_| pick.ability == Ability::Vision),
        context_tokens: context_tokens(pick),
        devices: engine.devices.clone(),
        threads: None,
        parallel: 1,
    };
    Ok((engine, settings))
}

pub fn engine(release: &Release) -> Result<PathBuf, String> {
    let mut display = Display::new();
    let program = engine_with(release, &Arc::default(), &mut |p| display.show(p));
    display.finish();
    program
}

/// The engine for a kind of work that uses Vulkan, or Metal on a Mac. It also runs on the processor.
pub fn engine_for(ability: Ability) -> &'static Release {
    if ability == Ability::Image { &diffusion::RELEASE } else { &llama::RELEASE }
}

/// Marks the picks whose engine cannot run on this system, for example on an older macOS.
pub fn mark_blocked(plan: &mut Plan, os: &Os) {
    for pick in &mut plan.picks {
        if let Err(why) = engine_for(pick.ability).runs_on(os) {
            (pick.fits, pick.runner_up) = (false, None);
            pick.reason = format!("This does not run here: {why}.");
        }
    }
}

/// Installs an engine and shows the progress elsewhere. Gives up when `stop` is set.
pub fn engine_with(
    release: &Release,
    stop: &Arc<AtomicBool>,
    show: &mut dyn FnMut(Progress),
) -> Result<PathBuf, String> {
    // A question and a download from the page can need the same engine at the same time.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    release.runs_on(&backbone_probe::host().os)?;
    let engines = paths::engines();
    if release.installed(&engines).is_none() {
        let size = release.bytes();
        // The archive and the unpacked files are there at the same time.
        let (needed, free) = (release.room() + DISK_RESERVE, backbone_probe::free_disk(&engines));
        if let Some(free) = free.filter(|f| *f < needed) {
            return Err(format!(
                "not enough space on the drive for the engine {} {}: it needs {}, and {} is free",
                release.name,
                release.version,
                gib(needed),
                gib(free)
            ));
        }
        say(format_args!(
            "Downloading the engine {} {}, {}. Licence: {}",
            release.name,
            release.version,
            gib(size),
            release.licence
        ));
    }
    release.install(&Store::new(engines).with_stop(stop.clone()), show)
}

pub fn cannot(model: &Model, ability: Ability) -> String {
    let verb = match ability {
        Ability::Text => "write text",
        Ability::Vision => "read images",
        Ability::Image => "make images",
    };
    format!("{} does not {verb}", model.name)
}

#[derive(Debug)]
pub struct Choice {
    pub pick: Pick,
    /// Why this is not the recommended model, or a warning.
    pub note: Option<String>,
}

/// The best downloaded model with this ability for the memory that is free now, or the one asked for.
pub fn choose(
    catalog: &Catalog,
    profile: &Profile,
    live: &LiveState,
    ability: Ability,
    has: impl Fn(&Variant) -> bool,
    wanted: Option<&str>,
) -> Result<Choice, String> {
    let options = Options { image_alone: ability == Ability::Image, ..Default::default() };
    let kind = if ability == Ability::Image { "image" } else { "language" };
    let best = plan(profile, catalog, &options);
    let best = best.pick(ability).expect("a plan names a model for every ability");
    let best_name = recommend::name(catalog, &best.model_id, &best.variant_id);

    let (wanted_model, wanted_variant) = match wanted {
        None => (None, None),
        Some(name) => {
            let (model, variant) = models::by_name(catalog, name)?;
            if !model.abilities.contains(&ability) {
                return Err(cannot(model, ability));
            }
            (Some(&model.id), name.contains(':').then_some(&variant.id))
        }
    };
    let mut usable = catalog.clone();
    usable.models.retain_mut(|m| {
        if !m.abilities.contains(&ability) {
            // The planner always looks for both kinds.
            return true;
        }
        m.variants.retain(|v| has(v) && wanted_variant.is_none_or(|w| *w == v.id));
        !m.variants.is_empty() && wanted_model.is_none_or(|w| *w == m.id)
    });
    if !usable.models.iter().any(|m| m.abilities.contains(&ability)) {
        return Err(match wanted {
            Some(name) => format!("{name} is not downloaded. Get it with: backbone pull {name}"),
            None => {
                let now = plan_now(profile, live, catalog, &options);
                let now = now.pick(ability).expect("a plan names a model for every ability");
                let mut text =
                    format!("no {kind} model is downloaded. Get {best_name} with: backbone pull {ability}");
                if now.fits && (&now.model_id, &now.variant_id) != (&best.model_id, &best.variant_id) {
                    text += &format!(
                        "\nWith the memory that is free now, a smaller one would start: backbone pull {}:{}",
                        now.model_id, now.variant_id
                    );
                }
                text
            }
        });
    }

    let mut now = plan_now(profile, live, &usable, &options);
    let fits = |p: &Plan| p.pick(ability).is_some_and(|k| k.fits);
    let mut too_slow = false;
    if !fits(&now) {
        // The memory may be enough, and only the speed is not.
        let patient = plan_now(profile, live, &usable, &Options { any_speed: true, ..options.clone() });
        too_slow = fits(&patient);
        if too_slow {
            now = patient;
        }
    }
    let mut pick = now.pick(ability).expect("a plan names a model for every ability").clone();
    let model = usable.model(&pick.model_id).expect("plans name catalog models");
    let variant = model.variant(&pick.variant_id).expect("plans name catalog variants");
    let needs_gpu = matches!(model.sizing, Sizing::Diffusion { suits_cpu: false, .. });
    if pick.placement == Placement::Cpu && needs_gpu {
        // Short memory is no reason to spend many minutes on the CPU. Keep the GPU it would normally use.
        let usual = plan(profile, &usable, &options);
        if let Some(p) = usual.pick(ability).filter(|p| p.model_id == pick.model_id) {
            pick.placement = p.placement.clone();
        }
    }
    let slow = if too_slow {
        let speed = expected_speed(profile, &pick.placement, model, variant);
        Some(format!("it would write only about {speed:.0} tokens per second here (estimate)"))
    } else if pick.placement == Placement::Cpu && needs_gpu && pick.memory_bytes <= now.budget.bytes {
        Some("a picture would take many minutes without a GPU".to_string())
    } else {
        None
    };
    let has_best = catalog.model(&best.model_id).and_then(|m| m.variant(&best.variant_id)).is_some_and(&has);
    let name = recommend::name(catalog, &pick.model_id, &pick.variant_id);
    if let Some(why) = slow.as_ref().filter(|_| wanted.is_none()) {
        let better = match has_best {
            true => format!("Close other programs to make room for {best_name}"),
            false => format!("Get {best_name} with: backbone pull {ability}"),
        };
        return Err(format!(
            "{name} is downloaded, but {why}. {better}\nOr try it anyway with: --model {}:{}",
            pick.model_id, pick.variant_id
        ));
    }
    let budget = format!("it needs about {}, and {}", gib(pick.memory_bytes), now.budget.explanation);
    if !pick.fits && wanted.is_none() {
        return Err(format!(
            "{name} is the smallest downloaded model, but {budget}. Close other programs, or try anyway with: --model {}:{}",
            pick.model_id, pick.variant_id
        ));
    }
    let is_best = (&pick.model_id, &pick.variant_id) == (&best.model_id, &best.variant_id);
    let note = if let Some(why) = slow {
        Some(format!("{name} will be slow: {why}."))
    } else if !pick.fits {
        Some(format!("{name} may be slow or fail to load: {budget}."))
    } else if wanted.is_none() && !is_best {
        let why = if has_best { "needs more memory than is free now" } else { "is not downloaded" };
        Some(format!("Using {name}. The recommended {best_name} {why}."))
    } else {
        None
    };
    Ok(Choice { pick, note })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chooses on the reference laptop with this much free RAM and these downloads.
    fn choice(free_gib: f64, have: &[&str], wanted: Option<&str>) -> Result<Choice, String> {
        choice_for(Ability::Text, free_gib, have, wanted)
    }

    fn choice_for(
        ability: Ability,
        free_gib: f64,
        have: &[&str],
        wanted: Option<&str>,
    ) -> Result<Choice, String> {
        let catalog = crate::catalog();
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let live =
            LiveState { ram_available_bytes: (free_gib * (1u64 << 30) as f64) as u64, ..Default::default() };
        let have: Vec<&Variant> = have.iter().map(|n| models::by_name(&catalog, n).unwrap().1).collect();
        choose(&catalog, &Profile::from_json(laptop).unwrap(), &live, ability, |v| have.contains(&v), wanted)
    }

    fn id(c: &Choice) -> String {
        format!("{}:{}", c.pick.model_id, c.pick.variant_id)
    }

    #[test]
    fn the_recommended_model_runs_without_remarks() {
        let c = choice(14.0, &["qwen3.5-4b:q4_k_m", "qwen3.5-0.8b:q4_k_m"], None).unwrap();
        assert_eq!((id(&c).as_str(), c.note), ("qwen3.5-4b:q4_k_m", None));
    }

    #[test]
    fn a_smaller_download_is_used_when_memory_is_short() {
        let c = choice(3.0, &["qwen3.5-4b:q4_k_m", "qwen3.5-0.8b:q4_k_m"], None).unwrap();
        assert_eq!(id(&c), "qwen3.5-0.8b:q4_k_m");
        assert!(c.note.unwrap().contains("needs more memory than is free now"));
        let c = choice(14.0, &["qwen3.5-0.8b:q4_k_m"], None).unwrap();
        assert!(c.note.unwrap().contains("Qwen3.5 4B (q4_k_m) is not downloaded"));
    }

    #[test]
    fn missing_downloads_come_with_the_command_to_get_them() {
        let e = choice(4.0, &[], None).unwrap_err();
        assert!(e.contains("backbone pull text") && e.contains("backbone pull qwen3.5-2b:q4_k_m"), "{e}");
        let e = choice(14.0, &["qwen3.5-0.8b"], Some("qwen3.5-4b")).unwrap_err();
        assert!(e.contains("backbone pull qwen3.5-4b"), "{e}");
        assert!(choice(14.0, &[], Some("sdxs-512")).unwrap_err().contains("does not write text"));
    }

    #[test]
    fn too_little_memory_stops_the_default_but_not_a_named_model() {
        let e = choice(0.8, &["qwen3.5-0.8b:q4_k_m"], None).unwrap_err();
        assert!(e.contains("--model qwen3.5-0.8b:q4_k_m"), "{e}");
        let c = choice(0.8, &["qwen3.5-0.8b:q4_k_m"], Some("qwen3.5-0.8b")).unwrap();
        assert!(c.note.unwrap().contains("may be slow or fail to load"));
    }

    #[test]
    fn a_named_image_model_stays_on_the_gpu_when_memory_is_short() {
        let have = ["flux.2-klein-4b:q4_k_m", "sdxs-512:q8_0"];
        let c = choice_for(Ability::Image, 5.6, &have, Some("flux.2-klein-4b")).unwrap();
        assert!(matches!(c.pick.placement, Placement::Gpu { .. }) && c.note.is_some());
        let c = choice_for(Ability::Image, 5.6, &have, None).unwrap();
        assert_eq!(id(&c), "sdxs-512:q8_0", "without a name, the one that fits is used");
    }

    #[test]
    fn the_reason_for_not_running_a_model_is_the_real_one() {
        // The model needs 8.26 GiB of the 10.6 GiB that may be used. It would only be slow.
        let default = choice(14.0, &["qwen3.5-9b:q4_k_m"], None).map(|c| (c.pick.placement, c.note));
        let named = choice(14.0, &["qwen3.5-9b:q4_k_m"], Some("qwen3.5-9b"))
            .map(|c| (c.pick.placement, c.pick.context_tokens, c.note));
        println!("{default:?}\n{named:?}");
        assert!(!format!("{default:?}").contains("Close other programs"), "{default:?}");
        let e = default.unwrap_err();
        assert!(e.contains("about 5 tokens per second") && e.contains("backbone pull text"), "{e}");
        assert!(e.contains("--model qwen3.5-9b:q4_k_m"), "{e}");
        assert!(named.unwrap().2.unwrap().contains("will be slow: it would write only about 5 tokens"));
    }

    fn simulated(text: &str) -> Profile {
        Profile::from_json(text).unwrap()
    }

    #[test]
    fn a_named_model_stays_on_the_gpu_although_it_is_slow() {
        let profile = simulated(include_str!("../../../fixtures/profiles/sim-shared-128gb.json"));
        let live = LiveState {
            ram_available_bytes: 28 << 30,
            disk_free_bytes: None,
            device_free_bytes: [("gpu0".to_string(), 110 << 30)].into(),
        };
        let wanted = Some("qwen3.8-27b:q4_k_m");
        let c = choose(&crate::catalog(), &profile, &live, Ability::Text, |_| true, wanted).unwrap();
        assert_eq!(c.pick.placement, Placement::Gpu { devices: vec!["gpu0".into()] });
        assert!(c.pick.fits && c.note.unwrap().contains("will be slow"));
    }

    #[test]
    fn a_picture_model_that_needs_a_gpu_is_not_refused_for_its_memory() {
        let profile = simulated(include_str!("../../../fixtures/profiles/sim-cpu-only-64gb.json"));
        let live = LiveState { ram_available_bytes: 50 << 30, ..Default::default() };
        let catalog = crate::catalog();
        let flux = models::by_name(&catalog, "flux.2-klein-4b").unwrap().1;
        let c = |wanted| choose(&catalog, &profile, &live, Ability::Image, |v| v == flux, wanted);
        let e = c(None).unwrap_err();
        assert!(e.contains("many minutes without a GPU") && e.contains("backbone pull image"), "{e}");
        assert!(c(Some("flux.2-klein-4b")).unwrap().note.unwrap().contains("will be slow"));
    }

    #[test]
    fn a_model_for_the_gpu_moves_to_the_cpu_only_when_it_fits() {
        let profile = simulated(include_str!("../../../fixtures/profiles/sim-gpu-4x96gb.json"));
        let best = plan(&profile, &crate::catalog(), &Options::default());
        let pick = best.pick(Ability::Text).unwrap();
        let e = on_cpu_instead(&profile, pick, "4 GPUs", 200 << 30).unwrap_err();
        assert!(e.contains("cannot use 4 GPUs") && e.contains("too large for the CPU"), "{e}");
        let small = Pick { memory_bytes: 20 << 30, ..pick.clone() };
        assert_eq!(on_cpu_instead(&profile, &small, "4 GPUs", 200 << 30), Ok(()));
        assert!(on_cpu_instead(&profile, &small, "4 GPUs", 20 << 30).is_err());
        assert_eq!(
            (placed(&small, &[]), placed(&small, &["Vulkan0".into()])),
            (Placement::Cpu, small.placement)
        );
    }

    /// Two equal cards, and the first one is in use. The plan chooses the second one.
    #[test]
    fn the_free_card_of_two_equal_ones_is_used() {
        let profile = include_str!("../../../fixtures/profiles/sim-gpu-2x24gb.json");
        let profile = Profile::from_json(profile).unwrap();
        let live = LiveState {
            ram_available_bytes: 48 << 30,
            disk_free_bytes: None,
            device_free_bytes: [("gpu0".to_string(), 1 << 30), ("gpu1".to_string(), 23 << 30)].into(),
        };
        let wanted = Some("qwen3.5-9b");
        let pick = choose(&crate::catalog(), &profile, &live, Ability::Text, |_| true, wanted).unwrap().pick;
        assert_eq!(pick.placement, Placement::Gpu { devices: vec!["gpu1".into()] });
        let engine: Vec<(String, String)> =
            profile.devices.iter().enumerate().map(|(i, d)| (format!("Vulkan{i}"), d.name.clone())).collect();
        let found = engine_devices(&profile, &pick, &llama::RELEASE, || Ok(engine));
        assert_eq!(found.unwrap(), ["Vulkan1"]);
    }
}
