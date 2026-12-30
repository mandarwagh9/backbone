//! `backbone run image`, and how long images take on this computer.

use crate::{
    engine::{self, Ready},
    paths, progress, recommend, run,
    tune::today,
};
use backbone_engines::{
    Release,
    diffusion::{self, Stage, Times},
};
use backbone_schemas::*;
use backbone_store::Store;
use backbone_tuner::{ImageRecord, ImageRun, Records, key};
use std::{path::PathBuf, time::Duration};

pub fn image(
    catalog: &Catalog,
    prompt: String,
    output: Option<PathBuf>,
    seed: Option<u32>,
    wanted: Option<&str>,
) -> Result<(), String> {
    if prompt.trim().is_empty() {
        return Err("the description is empty".into());
    }
    let seed = seed.unwrap_or_else(rand_seed);
    let output = output.unwrap_or_else(|| format!("backbone-{seed}.png").into());
    let ending = output.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    if !["png", "jpg", "jpeg", "webp"].contains(&ending.as_str()) {
        return Err(format!("{}: the name has to end in .png, .jpg or .webp", output.display()));
    }
    if output.exists() {
        return Err(format!("{} already exists. Choose another name with --output", output.display()));
    }
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty() && !d.is_dir()) {
        return Err(format!("there is no folder {}", dir.display()));
    }

    let store = Store::new(paths::models());
    let found = backbone_probe::detect(store.dir());
    let choice =
        run::choose(catalog, &found.profile, &found.live, Ability::Image, |_, v| store.has(v), wanted)?;
    if let Some(note) = &choice.note {
        eprintln!("{note}");
    }
    let (profile, pick) = (&found.profile, &choice.pick);
    let made = make(catalog, &store, profile, pick, prompt, &output, seed, true, &mut |_, _, _| true)?;
    println!("{}", output.display());
    eprintln!("[{:.1} s including loading, seed {seed}]", made.times.total().as_secs_f64());
    Ok(())
}

pub struct Made {
    pub times: Times,
    pub engine: &'static Release,
    /// Why the CUDA engine did not make it, when it should have.
    pub trouble: Option<String>,
}

/// Makes one image with the picked model and remembers how long it took. Calls `on_progress` with
/// the stage, the time so far and the time left if known, and stops when it returns false. Without
/// `cuda` the engine for NVIDIA cards is left out.
#[allow(clippy::too_many_arguments)]
pub fn make(
    catalog: &Catalog,
    store: &Store,
    profile: &Profile,
    pick: &Pick,
    prompt: String,
    output: &std::path::Path,
    seed: u32,
    cuda: bool,
    on_progress: &mut dyn FnMut(Stage, Duration, Option<Duration>) -> bool,
) -> Result<Made, String> {
    let mut wanted = true;
    let (made, trouble) = engine::with_second_try(profile, pick, |allowed| {
        let engine = match engine::ready(profile, pick, cuda && allowed, diffusion::devices) {
            Ok(engine) => engine,
            Err(e) => return (false, Err(e)),
        };
        let mut watch = |stage, total, left| {
            wanted = on_progress(stage, total, left);
            wanted
        };
        let times = make_on(&engine, catalog, store, profile, pick, prompt.clone(), output, seed, &mut watch);
        let made = times.map(|times| Made { times, engine: engine.release, trouble: engine.trouble });
        // What somebody stopped is not tried again.
        (engine.release.cuda && wanted, made)
    });
    made.map(|m| Made { trouble: trouble.or(m.trouble.clone()), ..m })
}

#[allow(clippy::too_many_arguments)]
fn make_on(
    engine: &Ready,
    catalog: &Catalog,
    store: &Store,
    profile: &Profile,
    pick: &Pick,
    prompt: String,
    output: &std::path::Path,
    seed: u32,
    on_progress: &mut dyn FnMut(Stage, Duration, Option<Duration>) -> bool,
) -> Result<Times, String> {
    let model = catalog.model(&pick.model_id).expect("picks name catalog models");
    let variant = model.variant(&pick.variant_id).expect("picks name catalog variants");
    let Sizing::Diffusion { width, height, steps, guidance, .. } = model.sizing else {
        return Err(format!("{} does not make images", model.name));
    };
    let placement = run::placed(pick, &engine.devices);
    let place = recommend::place(&placement, profile);
    let name = recommend::name(catalog, &pick.model_id, &pick.variant_id);
    let key = times_key(profile, model, &pick.variant_id, &placement, engine.release);
    let mut records = Records::<ImageRecord>::load(&paths::image_times());
    let mut record = records.get(&key).cloned().unwrap_or_default();
    let usual = record.typical().map(times);
    let expected = match &usual {
        Some(t) => format!("usually {} here", progress::words(progress::rounded(t.total()))),
        None => "not timed on this computer yet".into(),
    };
    progress::say(format_args!("Making a {width}x{height} image with {name} on {place}, {expected} ..."));
    let file = |role| variant.files.iter().find(|f| f.role == role).map(|f| store.path(f));
    let job = diffusion::Job {
        model: file(FileRole::Weights),
        diffusion_model: file(FileRole::DiffusionModel),
        text_encoder: file(FileRole::TextEncoder),
        vae: file(FileRole::Vae),
        device: engine.devices.first().cloned(),
        width,
        height,
        steps,
        guidance,
        seed,
        prompt,
        output: output.into(),
    };
    let mut display = progress::Display::new(usual);
    let took =
        diffusion::generate(&engine.program, &job, &paths::logs().join("sd-cli.log"), &mut |stage, total| {
            let left = display.show(stage, total);
            on_progress(stage, total, left)
        });
    display.finish();
    let took = took?;

    record.add(ImageRun {
        loading_seconds: took.loading.as_secs_f64(),
        drawing_seconds: took.drawing.as_secs_f64(),
        finishing_seconds: took.finishing.as_secs_f64(),
        date: today(),
    });
    let file = paths::image_times();
    // The image is made. A time that could not be saved is not worth failing for.
    if let Err(e) = records.save(&file, key, record) {
        progress::say(format_args!("The time could not be saved in {}: {e}", file.display()));
    }
    Ok(took)
}

/// The size and step count are part of the key, because a catalog update can change them.
fn times_key(profile: &Profile, model: &Model, variant: &str, place: &Placement, engine: &Release) -> String {
    let work = match model.sizing {
        Sizing::Diffusion { width, height, steps, .. } => format!("{width}x{height}, {steps} steps"),
        _ => String::new(),
    };
    let engine = format!("{} {}, {work}", engine.name, engine.version);
    key(profile, place, 0, &engine, &model.id, variant)
}

fn times(run: &ImageRun) -> Times {
    let time = |s: f64| Duration::try_from_secs_f64(s).unwrap_or_default();
    Times {
        loading: time(run.loading_seconds),
        drawing: time(run.drawing_seconds),
        finishing: time(run.finishing_seconds),
    }
}

/// How long images with this pick took here, when any were made.
pub fn measured(catalog: &Catalog, profile: &Profile, pick: &Pick) -> Option<Measurement> {
    let model = catalog.model(&pick.model_id).filter(|_| pick.ability == Ability::Image)?;
    let gpu = matches!(pick.placement, Placement::Gpu { .. });
    let records = Records::<ImageRecord>::load(&paths::image_times());
    let engine = engine::on(profile, Ability::Image, &pick.placement);
    let key = times_key(profile, model, &pick.variant_id, &pick.placement, engine);
    measurement(model, gpu, engine, records.get(&key)?)
}

fn measurement(model: &Model, gpu: bool, engine: &Release, record: &ImageRecord) -> Option<Measurement> {
    let Sizing::Diffusion { width, height, steps, .. } = model.sizing else { return None };
    let typical = record.typical()?;
    let word = if steps == 1 { "step" } else { "steps" };
    let place = if gpu { "GPU" } else { "CPU" };
    let (engine, version) = (engine.name, engine.version);
    Some(Measurement {
        value: typical.seconds(),
        unit: SpeedUnit::SecondsPerImage,
        runs: record.runs.len() as u32,
        date: record.runs.last()?.date.clone(),
        conditions: format!(
            "on {place}, {engine} {version}, {width}x{height}, {steps} {word}, with loading, in normal use"
        ),
    })
}

/// Any number will do. The hasher's keys are random for each one made.
pub fn rand_seed() -> u32 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(0) as u32 >> 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_on_the_cpu_and_gpu_are_kept_apart() {
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let (catalog, laptop) = (crate::catalog(), Profile::from_json(laptop).unwrap());
        let model = catalog.model("sdxs-512").unwrap();
        let k = |place| times_key(&laptop, model, "q8_0", &place, &diffusion::RELEASE);
        let (gpu, cpu) = (k(Placement::Gpu { devices: vec!["gpu0".into()] }), k(Placement::Cpu));
        assert_ne!(gpu, cpu);
        assert!(gpu.contains("512x512, 1 steps | on Intel(R) Arc(TM) Graphics |"), "{gpu}");
    }

    #[test]
    fn a_measured_time_says_how_it_was_taken() {
        let catalog = crate::catalog();
        let model = catalog.model("sdxs-512").unwrap();
        assert_eq!(measurement(model, true, &diffusion::RELEASE, &ImageRecord::default()), None);
        let mut record = ImageRecord::default();
        record.add(ImageRun {
            loading_seconds: 0.5,
            drawing_seconds: 1.0,
            finishing_seconds: 0.5,
            date: "2026-12-23".into(),
        });
        let m = measurement(model, true, &diffusion::RELEASE, &record).unwrap();
        assert_eq!((m.value, m.runs, m.unit), (2.0, 1, SpeedUnit::SecondsPerImage));
        assert!(m.conditions.contains("with loading, in normal use"));
    }

    /// A laptop with an NVIDIA card and an Intel GPU. The card is used by a game for a while.
    #[test]
    fn times_on_two_different_gpus_are_kept_apart() {
        let card = include_str!("../../../fixtures/profiles/sim-gpu-8gb.json");
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let (catalog, mut both) = (crate::catalog(), Profile::from_json(card).unwrap());
        let mut second = Profile::from_json(laptop).unwrap().devices.remove(0);
        second.id = "gpu1".into();
        both.ram.total_bytes = 32 << 30;
        both.devices.push(second);
        let picked = |free_on_card: u64| {
            let live = LiveState {
                ram_available_bytes: 24 << 30,
                disk_free_bytes: None,
                device_free_bytes: [("gpu0".to_string(), free_on_card)].into(),
            };
            let wanted = Some("flux.2-klein-4b:q4_k_m");
            run::choose(&catalog, &both, &live, Ability::Image, |_, _| true, wanted).unwrap().pick
        };
        let (busy, free) = (picked(1 << 30), picked(8 << 30));
        println!("busy: {:?}, free: {:?}", busy.placement, free.placement);
        assert_ne!(busy.placement, free.placement);
        let model = catalog.model("flux.2-klein-4b").unwrap();
        let k = |p: &Pick| times_key(&both, model, &p.variant_id, &p.placement, &diffusion::RELEASE);
        assert_ne!(k(&busy), k(&free));
    }
}
