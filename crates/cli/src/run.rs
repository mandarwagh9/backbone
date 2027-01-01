//! `backbone run`.

use crate::{
    doctor::gib,
    engine::{self, Ready},
    guard, images,
    models::{self, Display},
    paths,
    progress::say,
    recommend, trust, tune,
};
use backbone_engines::{Release, diffusion, llama};
use backbone_planner::{Options, expected_speed, plan, plan_now, pools, too_slow, whole};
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
        /// Let the model think before it answers. Better for hard questions, and slower
        #[arg(long)]
        think: bool,
        /// Longest answer, in tokens. Without it, an answer can be as long as the memory for text
        #[arg(long)]
        max_tokens: Option<u32>,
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
        /// Longest answer, in tokens. Without it, an answer can be as long as the memory for text
        #[arg(long)]
        max_tokens: Option<u32>,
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
        Run::Text { prompt, model, think, max_tokens } => {
            text(catalog, prompt, model.as_deref(), think, max_tokens)
        }
        Run::Vision { image, prompt, model, max_tokens } => {
            let bytes =
                std::fs::read(&image).map_err(|e| format!("could not read {}: {e}", image.display()))?;
            let message =
                llama::image_message(&bytes, &prompt).map_err(|e| format!("{}: {e}", image.display()))?;
            let (mut server, _) = load(catalog, Ability::Vision, model.as_deref())?;
            show_thoughts(&mut server);
            answer(&mut server, &mut Vec::new(), message, max_tokens)
        }
        Run::Image { prompt, output, seed, model } => {
            images::image(catalog, prompt, output, seed, model.as_deref())
        }
    }
}

fn text(
    catalog: &Catalog,
    prompt: Option<String>,
    wanted: Option<&str>,
    think: bool,
    limit: Option<u32>,
) -> Result<(), String> {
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
    server.think = think;
    show_thoughts(&mut server);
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

/// Beside the answer, so that `>` saves only the answer.
fn show_thoughts(server: &mut llama::Server) {
    server.on_thought = Some(|piece| eprint!("{piece}"));
}

fn question(text: &str) -> Value {
    json!({ "role": "user", "content": text })
}

fn answer(
    server: &mut llama::Server,
    messages: &mut Vec<Value>,
    question: Value,
    limit: Option<u32>,
) -> Result<(), String> {
    messages.push(question);
    let mut out = stdout();
    let mut thinking = server.thinks();
    if thinking {
        eprintln!("Thinking ...");
    }
    let reply = server.chat(messages, limit, &mut |piece| {
        if std::mem::take(&mut thinking) {
            eprintln!("\n");
        }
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
        s += ", cut off at the longest length";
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
    let need = pick.memory_bytes + pick.ram_bytes;
    if need <= ram {
        return Ok(());
    }
    Err(format!(
        "the engine cannot use {gpu}, and {}:{} is too large for the CPU: it needs about {}, and {} of RAM is free for models right now. Choose a smaller model with --model",
        pick.model_id,
        pick.variant_id,
        gib(need),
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
    let look = |below: Option<u64>| {
        let has = |m: &Model, v: &Variant| {
            store.has(v) && below.is_none_or(|b| v.loaded_bytes() < b) && allowed(m, v, wanted)
        };
        let choice = choose(catalog, &found.profile, &found.live, ability, has, wanted)
            // When nothing else is there, the failure is what counts.
            .map_err(|why| trust::last_reason().unwrap_or(why))?;
        choice.note.iter().for_each(|note| eprintln!("{note}"));
        Ok((found.profile.clone(), choice))
    };
    let (_, choice, server) = load_best(catalog, &store, wanted, 1, |p| p.ability == Ability::Text, look)?;
    Ok((server, context_tokens(&choice.pick)))
}

/// Whether a model may be used: one that failed everywhere only by its name.
pub fn allowed(m: &Model, v: &Variant, wanted: Option<&str>) -> bool {
    wanted.is_some() || !trust::is_left_out(&m.id, &v.id)
}

/// Loads the best model. One that cannot be used makes way for another, and one that finds too little
/// memory for a smaller one. `look` finds the best that takes fewer bytes than it is told. The choice that
/// comes back is what was loaded, and its note says why it is not the first one.
pub fn load_best(
    catalog: &Catalog,
    store: &Store,
    wanted: Option<&str>,
    parallel: u32,
    mostly_text: impl Fn(&Pick) -> bool,
    mut look: impl FnMut(Option<u64>) -> Result<(Profile, Choice), String>,
) -> Result<(Profile, Choice, llama::Server), String> {
    let (mut below, mut short): (Option<u64>, Option<String>) = (None, None);
    loop {
        let (profile, mut choice) = match look(below) {
            Ok(found) => found,
            // The first one is the one that the person wants to hear about.
            Err(why) => {
                let advice = |w| format!("{w}. Close other programs, or choose a smaller model");
                return Err(short.map_or(why, advice));
            }
        };
        let pick = &choice.pick;
        let name = recommend::name(catalog, &pick.model_id, &pick.variant_id);
        match start(catalog, store, &profile, pick, parallel, mostly_text(pick)) {
            Ok((server, used)) => {
                if short.is_some() {
                    choice.note = short.map(|why| format!("{why}. Using {name} instead."));
                } else if used.context_tokens < pick.context_tokens {
                    let less = format!(
                        "There was not enough free memory for a long text, so {name} holds {} tokens now.",
                        context_tokens(&used)
                    );
                    choice.note = Some(choice.note.map_or(less.clone(), |note| format!("{note} {less}")));
                }
                choice.pick = used;
                return Ok((profile, choice, server));
            }
            Err(e) if wanted.is_none() && trust::is_left_out(&pick.model_id, &pick.variant_id) => {
                say(format_args!("{e}. Looking for another model."));
            }
            Err(e) if llama::lacked_memory(&e) => {
                say(format_args!("{e}\nLooking for a smaller model."));
                let variant = catalog.model(&pick.model_id).and_then(|m| m.variant(&pick.variant_id));
                below = variant.map(Variant::loaded_bytes);
                let why = format!("{name} did not load, because there was not enough free memory");
                short.get_or_insert(why);
            }
            Err(e) => return Err(e),
        }
    }
}

/// The same model with room for a shorter text, after it found too little memory. `None` when the length
/// is short already, or was chosen by the person.
fn shorter(catalog: &Catalog, pick: &Pick) -> Option<Pick> {
    let Sizing::Language { kv_bytes_per_token, .. } = catalog.model(&pick.model_id)?.sizing else {
        return None;
    };
    let now = pick.context_tokens.filter(|_| models::context().is_none())?;
    let tokens = (now / 4).max(8_192);
    let saved = kv_bytes_per_token * u64::from(now.checked_sub(tokens).filter(|n| *n > 0)?);
    let memory_bytes = pick.memory_bytes.saturating_sub(saved);
    Some(Pick { context_tokens: Some(tokens), memory_bytes, ..pick.clone() })
}

pub fn context_tokens(pick: &Pick) -> u32 {
    pick.context_tokens.unwrap_or(4096)
}

/// Loads the picked model. `mostly_text` applies the tuned settings when there are any, also to a model
/// that is loaded with its part for pictures. Tuning measures writing, and for a single question about
/// a picture the time to read it counts more. Also returns how it was loaded in the end.
pub fn start(
    catalog: &Catalog,
    store: &Store,
    profile: &Profile,
    pick: &Pick,
    parallel: u32,
    mostly_text: bool,
) -> Result<(llama::Server, Pick), String> {
    let once = |pick: &Pick| {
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
        server.map(|s| (s, pick.clone()))
    };
    let started = |pick: &Pick| {
        let mut result = once(pick);
        let mut less = pick.clone();
        while let Err(why) = &result
            && llama::lacked_memory(why)
            && let Some(shorter) = shorter(catalog, &less)
        {
            less = shorter;
            let tokens = context_tokens(&less);
            say(format_args!("{why}\nTrying it with room for {tokens} tokens of text ..."));
            result = once(&less);
        }
        result
    };
    let mut result = match garbled_on_card(catalog, profile, pick) {
        // It failed earlier, and the processor can do it.
        Some(on_cpu) => started(&on_cpu),
        None => started(pick),
    };
    if let Err(why) = &result
        && !trust::garbled(pick, false)
        && let Some(on_cpu) = garbled_on_card(catalog, profile, pick)
    {
        say(format_args!("{why}. Trying it on the CPU ..."));
        result = started(&on_cpu);
    }
    if let Err(why) = &result
        && (trust::garbled(pick, true) || trust::garbled(pick, false))
    {
        trust::leave_out(pick, why);
    }
    result
}

/// The same model on the processor, when its answers on the graphics card made no sense, and the
/// processor has the memory and the speed for it.
fn garbled_on_card(catalog: &Catalog, profile: &Profile, pick: &Pick) -> Option<Pick> {
    if pick.placement == Placement::Cpu || !trust::garbled(pick, true) {
        return None;
    }
    let variant = catalog.model(&pick.model_id)?.variant(&pick.variant_id)?;
    let quick = !too_slow(expected_speed(profile, &Placement::Cpu, variant));
    let fits = || on_cpu_instead(profile, pick, "", guard::free_ram().unwrap_or(0)).is_ok();
    (quick && fits()).then(|| Pick {
        placement: Placement::Cpu,
        memory_bytes: pick.memory_bytes + pick.ram_bytes,
        expert_layers_in_ram: 0,
        pictures_in_ram: false,
        ram_bytes: 0,
        ..pick.clone()
    })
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
    let place = placed(pick, &settings.devices);
    let tuned = match mostly_text {
        true => tune::record(profile, &place, pick, engine.release),
        false => None,
    };
    if let Some(r) = &tuned {
        settings = tune::apply(&settings, &r.setup);
    }
    let (place, at) = match settings.devices.is_empty() {
        true => (Placement::Cpu, "the CPU".into()),
        false => (place, recommend::place(&pick.placement, profile)),
    };
    let split = match (&place, pick.expert_layers_in_ram) {
        (Placement::Cpu, _) | (_, 0) => String::new(),
        (_, layers) => format!(" and {layers} layers of experts in RAM"),
    };
    let name = recommend::name(catalog, &pick.model_id, &pick.variant_id);
    let state = match (mostly_text, &tuned) {
        (true, Some(_)) => ", tuned",
        (true, None) => ", not tuned yet",
        _ => "",
    };
    say(format_args!("Loading {name} on {at}{split}{state} ..."));
    let log = paths::logs().join("llama-server.log");
    let mut server = llama::Server::start(&engine.program, &settings, &log)?;
    trust::check(&mut server, profile, &place, pick, engine.release)?;
    Ok(server)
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
    let model = catalog.model(&pick.model_id).expect("picks name catalog models");
    let variant = model.variant(&pick.variant_id).expect("picks name catalog variants");
    let file = |role| variant.files.iter().find(|f| f.role == role).map(|f| store.path(f));

    let settings = llama::Settings {
        name: format!("{}:{}", pick.model_id, pick.variant_id),
        weights: file(FileRole::Weights).expect("the catalog is tested to have weights"),
        projector: file(FileRole::VisionProjector).filter(|_| pick.ability == Ability::Vision),
        context_tokens: context_tokens(pick),
        devices: engine.devices.clone(),
        expert_layers_in_ram: pick.expert_layers_in_ram,
        pictures_in_ram: pick.pictures_in_ram,
        expert_cache: false,
        table_on_drive: variant.parts.as_ref().is_some_and(|p| p.on_drive_bytes > 0),
        threads: None,
        parallel: 1,
        always_thinks: model.unasked_thoughts,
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

/// The catalog without the versions with this ability that `keep` turns down.
fn only(catalog: &Catalog, ability: Ability, keep: impl Fn(&Model, &Variant) -> bool) -> Catalog {
    let mut out = catalog.clone();
    out.models.retain_mut(|m| {
        if !m.abilities.contains(&ability) {
            // The planner always looks for both kinds.
            return true;
        }
        let whole = m.clone();
        m.variants.retain(|v| keep(&whole, v));
        !m.variants.is_empty()
    });
    out
}

/// Which of the language models that `has` allows Backbone would load with other programs closed, and
/// how many tokens of text it would hold. `None` for pictures, and when none of them fits.
pub fn longest_text(
    catalog: &Catalog,
    profile: &Profile,
    ability: Ability,
    has: impl Fn(&Model, &Variant) -> bool,
) -> Option<(String, u32)> {
    let some = only(catalog, ability, has);
    if ability == Ability::Image || !some.models.iter().any(|m| m.abilities.contains(&ability)) {
        return None;
    }
    let options =
        Options { any_speed: true, any_share: true, context: models::context(), ..Default::default() };
    let plan = plan(profile, &some, &options);
    let pick = plan.pick(ability).filter(|p| p.fits).or(plan.offer.as_ref())?;
    Some((format!("{}:{}", pick.model_id, pick.variant_id), pick.context_tokens?))
}

/// The best downloaded model with this ability for the memory that is free now, or the one asked for.
pub fn choose(
    catalog: &Catalog,
    profile: &Profile,
    live: &LiveState,
    ability: Ability,
    has: impl Fn(&Model, &Variant) -> bool,
    wanted: Option<&str>,
) -> Result<Choice, String> {
    let options = Options {
        image_alone: ability == Ability::Image,
        // Whoever names a model may fill the RAM with it.
        any_share: wanted.is_some(),
        context: models::context(),
        ..Default::default()
    };
    let kind = if ability == Ability::Image { "image" } else { "language" };
    let best = plan(profile, catalog, &options);
    let best = best.pick(ability).expect("a plan names a model for every ability");
    let best_name = recommend::name(catalog, &best.model_id, &best.variant_id);

    // The one that would start with the memory that is free now, when it is not the recommended one.
    let smaller = || {
        let now = plan_now(profile, live, catalog, &options);
        let now = now.pick(ability).expect("a plan names a model for every ability");
        match now.fits && (&now.model_id, &now.variant_id) != (&best.model_id, &best.variant_id) {
            true => format!(
                "\nWith the memory that is free now, a smaller one would start: backbone pull {}:{}",
                now.model_id, now.variant_id
            ),
            false => String::new(),
        }
    };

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
    let usable = only(catalog, ability, |m, v| {
        has(m, v) && wanted_model.is_none_or(|w| *w == m.id) && wanted_variant.is_none_or(|w| *w == v.id)
    });
    if !usable.models.iter().any(|m| m.abilities.contains(&ability)) {
        return Err(match wanted {
            Some(name) => format!("{name} is not downloaded. Get it with: backbone pull {name}"),
            None => {
                format!(
                    "no {kind} model is downloaded. Get {best_name} with: backbone pull {ability}{}",
                    smaller()
                )
            }
        });
    }

    let mut now = plan_now(profile, live, &usable, &options);
    let fits = |p: &Plan| p.pick(ability).is_some_and(|k| k.fits);
    // Partly in RAM, or in most of it. For a model that was asked for, or when nothing else fits.
    let offer = now.offer.take().filter(|_| ability != Ability::Image && (wanted.is_some() || !fits(&now)));
    if let Some(offer) = offer {
        let name = recommend::name(catalog, &offer.model_id, &offer.variant_id);
        let note = format!("{name}: {}", offer.reason);
        return Ok(Choice { pick: Pick { ability, ..offer }, note: Some(note) });
    }
    let mut only_slow = false;
    if !fits(&now) {
        // The memory may be enough, and only the speed is not.
        let mut patient = plan_now(profile, live, &usable, &Options { any_speed: true, ..options.clone() });
        if !fits(&patient) {
            // A model on trial is only ever offered. Beside a card its speed is not known.
            let whole = patient.offer.take().filter(|o| ability != Ability::Image && o.ram_bytes == 0);
            if let (Some(offer), Some(pick)) =
                (whole, patient.picks.iter_mut().find(|p| p.ability == ability))
            {
                *pick = Pick { ability, ..offer };
            }
        }
        only_slow = fits(&patient);
        if only_slow {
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
    let slow = if only_slow {
        let speed = expected_speed(profile, &pick.placement, variant);
        Some(format!("it would write only about {:.0} tokens per second here (estimate)", whole(speed)))
    } else if pick.placement == Placement::Cpu && needs_gpu && pick.memory_bytes <= now.budget.bytes {
        Some("a picture would take many minutes without a GPU".to_string())
    } else {
        None
    };
    let has_best =
        catalog.model(&best.model_id).is_some_and(|m| m.variant(&best.variant_id).is_some_and(|v| has(m, v)));
    let name = recommend::name(catalog, &pick.model_id, &pick.variant_id);
    let is_best = (&pick.model_id, &pick.variant_id) == (&best.model_id, &best.variant_id);
    if let Some(why) = slow.as_ref().filter(|_| wanted.is_none()) {
        if is_best && only_slow {
            // Backbone told the user to get it, so it answers.
            let room = "Close other programs to give it the graphics card back.";
            return Ok(Choice {
                pick,
                note: Some(format!("{name} will be slow: {why}. {room}{}", smaller())),
            });
        }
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
            "{name} is the smallest downloaded model, but {budget}. Close other programs{}, or try anyway with: --model {}:{}{}",
            if options.context.is_some() { ", choose a smaller --context" } else { "" },
            pick.model_id,
            pick.variant_id,
            smaller()
        ));
    }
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
        choose(
            &catalog,
            &Profile::from_json(laptop).unwrap(),
            &live,
            ability,
            |_, v| have.contains(&v),
            wanted,
        )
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

    #[test]
    fn a_model_that_is_partly_in_ram_runs_when_it_is_asked_for() {
        let profile = simulated(include_str!("../../../fixtures/profiles/sim-gpu-12gb.json"));
        let catalog = crate::catalog();
        let live = |card: u64, ram: u64| LiveState {
            ram_available_bytes: ram << 30,
            disk_free_bytes: None,
            device_free_bytes: [("gpu0".to_string(), card << 30)].into(),
        };
        let have = |_: &Model, v: &Variant| v.id == "q4_k_m";
        let c = |live, wanted| choose(&catalog, &profile, &live, Ability::Vision, have, wanted);
        let usual = c(live(12, 28), None).unwrap();
        assert_eq!((usual.pick.model_id.as_str(), usual.pick.ram_bytes), ("qwen3.5-9b", 0));

        let named = c(live(12, 28), Some("qwen4-35b-a3b")).unwrap();
        let (layers, note) = (named.pick.expert_layers_in_ram, named.note.unwrap());
        assert!(layers > 20 && named.pick.ram_bytes > 10 << 30, "{:?}", named.pick);
        assert_eq!(named.pick.ability, Ability::Vision);
        assert!(note.contains("of its 40 layers in RAM") && note.contains("not tried"), "{note}");
        // Another program holds a part of the card, so more goes into RAM.
        let less = c(live(9, 28), Some("qwen4-35b-a3b")).unwrap();
        assert!(less.pick.expert_layers_in_ram > layers, "{:?}", less.pick);
        // Without the RAM for it, there is no such way.
        let none = c(live(12, 12), Some("qwen4-35b-a3b")).unwrap();
        assert!(!none.pick.fits && none.pick.ram_bytes == 0, "{:?}", none.pick);
    }

    /// Muse Glimmer, which nobody has run with Backbone.
    #[test]
    fn a_model_on_trial_runs_when_it_is_asked_for() {
        const MUSE: &str = "muse-glimmer-1.5-30b";
        let catalog = crate::catalog();
        let live = |card: Option<u64>, ram: u64| LiveState {
            ram_available_bytes: ram << 30,
            disk_free_bytes: None,
            device_free_bytes: card.map(|c| ("gpu0".to_string(), c << 30)).into_iter().collect(),
        };
        let both =
            |m: &Model, v: &Variant| v.id == "ora-2.5bpw" || (m.id == "qwen3.5-4b" && v.id == "q4_k_m");
        let one = |_: &Model, v: &Variant| v.id == "ora-2.5bpw";
        let card = simulated(include_str!("../../../fixtures/profiles/sim-gpu-12gb.json"));
        let now = live(Some(12), 28);
        let usual = choose(&catalog, &card, &now, Ability::Vision, both, None).unwrap();
        assert_eq!(usual.pick.model_id, "qwen3.5-4b");
        let named = choose(&catalog, &card, &now, Ability::Vision, both, Some(MUSE)).unwrap();
        assert!(named.pick.pictures_in_ram && named.pick.context_tokens == Some(32_768), "{:?}", named.pick);
        assert!(named.note.unwrap().contains("public test"));
        // The only one there is.
        let only = choose(&catalog, &card, &now, Ability::Text, one, None).unwrap();
        assert_eq!((only.pick.model_id.as_str(), only.pick.fits), (MUSE, true));

        // It fits in the RAM, and would be slow.
        let plain = simulated(include_str!("../../../fixtures/profiles/sim-cpu-only-64gb.json"));
        let slow = choose(&catalog, &plain, &live(None, 56), Ability::Text, one, Some(MUSE)).unwrap();
        assert!(slow.pick.fits && slow.pick.context_tokens >= Some(32_768), "{:?}", slow.pick);
        assert!(slow.note.unwrap().contains("will be slow: it would write only about"));
    }

    /// Other programs took a part of the card after the download.
    #[test]
    fn an_8_gb_card_that_is_partly_taken() {
        let profile = simulated(include_str!("../../../fixtures/profiles/sim-gpu-8gb.json"));
        let catalog = crate::catalog();
        let own = models::by_name(&catalog, "qwen3.5-4b:q6_k").unwrap().1;
        let choice = |on_card: u64, ram: u64| {
            let live = LiveState {
                ram_available_bytes: ram << 30,
                disk_free_bytes: None,
                device_free_bytes: [("gpu0".to_string(), on_card << 20)].into(),
            };
            choose(&catalog, &profile, &live, Ability::Text, |_, v| v == own, None)
        };
        let c = choice(7168, 20).unwrap();
        assert_eq!((c.pick.context_tokens, c.note), (Some(32_768), None));
        let c = choice(6656, 20).unwrap();
        assert_eq!((c.pick.context_tokens, c.note), (Some(16_384), None), "a shorter text still fits");
        // The recommended model is there, so it answers, and says what would make it faster.
        let c = choice(5120, 20).unwrap();
        let note = c.note.unwrap();
        assert_eq!(c.pick.placement, Placement::Cpu);
        assert!(note.contains("will be slow") && note.contains("Close other programs"), "{note}");
        assert!(note.contains("backbone pull qwen3.5-4b:q4_k_m"), "{note}");
        let e = choice(5120, 5).unwrap_err();
        assert!(e.contains("Close other programs") && e.contains("backbone pull qwen3.5-"), "{e}");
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
        let c = choose(&crate::catalog(), &profile, &live, Ability::Text, |_, _| true, wanted).unwrap();
        assert_eq!(c.pick.placement, Placement::Gpu { devices: vec!["gpu0".into()] });
        assert!(c.pick.fits && c.note.unwrap().contains("will be slow"));
    }

    #[test]
    fn a_picture_model_that_needs_a_gpu_is_not_refused_for_its_memory() {
        let profile = simulated(include_str!("../../../fixtures/profiles/sim-cpu-only-64gb.json"));
        let live = LiveState { ram_available_bytes: 50 << 30, ..Default::default() };
        let catalog = crate::catalog();
        let flux = models::by_name(&catalog, "flux.2-klein-4b").unwrap().1;
        let c = |wanted| choose(&catalog, &profile, &live, Ability::Image, |_, v| v == flux, wanted);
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
        let pick =
            choose(&crate::catalog(), &profile, &live, Ability::Text, |_, _| true, wanted).unwrap().pick;
        assert_eq!(pick.placement, Placement::Gpu { devices: vec!["gpu1".into()] });
        let engine: Vec<(String, String)> =
            profile.devices.iter().enumerate().map(|(i, d)| (format!("Vulkan{i}"), d.name.clone())).collect();
        let found = engine_devices(&profile, &pick, &llama::RELEASE, || Ok(engine));
        assert_eq!(found.unwrap(), ["Vulkan1"]);
    }
}
