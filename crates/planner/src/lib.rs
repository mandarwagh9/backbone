//! Chooses one text, one vision and one image model for a machine.
//!
//! [`plan`] is a pure function of a profile, a catalog and options. It reads no files, asks the
//! system nothing and does not know the time, so any machine can be tested from a saved profile.
//!
//! Text and vision always share one language model. Loading two would waste memory, and every
//! language model in the catalog reads images.

mod api;
mod memory;
mod pace;
mod table;

pub use api::{Api, NEVER_ON_NVIDIA, api, nvidia_notes, reaches};
pub use memory::{Pool, language_bytes, pools, usable};
pub use pace::{Pace, pace};
pub use table::{Column, LENGTHS, what_fits};

use backbone_schemas::*;
use std::collections::BTreeMap;

/// Slowest text generation that still feels usable, in tokens per second.
const SPEED_FLOOR: f64 = 8.0;

/// Context sizes to offer, best first. The last one is the least a chat can live with.
const CONTEXTS: [u32; 4] = [32_768, 16_384, 8_192, 4_096];
/// A model is only chosen when this much context fits beside it.
const WANTED_CONTEXT: u32 = 8_192;
/// A more precise file of the same model is only worth it when a long context still fits.
const CONTEXT_FOR_UPGRADE: u32 = 32_768;

/// Language models from this rank up are good enough to stay on a dedicated GPU, even when
/// system RAM could hold a larger and much slower one.
const GOOD_ENOUGH_RANK: u32 = 30;

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Insist that the language and image models stay loaded at the same time.
    pub keep_both_loaded: bool,
    /// Plan the image model as if no language model were running.
    pub image_alone: bool,
    /// Free space on the drive for models. [`DISK_RESERVE`] of it stays free, and models that do not
    /// fit in the rest are skipped.
    pub disk_free_bytes: Option<u64>,
    /// Bytes still to download, by [`download_key`]. A variant that is not listed needs all its files.
    pub missing_bytes: BTreeMap<String, u64>,
    /// Allow language models that are expected to write slowly.
    pub any_speed: bool,
}

impl Options {
    fn missing(&self, m: &Model, v: &Variant) -> u64 {
        self.missing_bytes.get(&download_key(m, v)).copied().unwrap_or_else(|| v.total_bytes())
    }
}

/// Names a variant in [`Options::missing_bytes`].
pub fn download_key(m: &Model, v: &Variant) -> String {
    format!("{}:{}", m.id, v.id)
}

/// A model variant with its memory need on one pool.
#[derive(Debug, Clone, Copy)]
struct Choice<'a> {
    model: &'a Model,
    variant: &'a Variant,
    bytes: u64,
    /// `None` for image models.
    context: Option<u32>,
}

impl Choice<'_> {
    /// Preference order: better model first, then the more precise variant.
    fn score(&self) -> (u32, u64) {
        (self.model.quality.rank, self.variant.total_bytes())
    }
}

enum Rejection {
    Memory(u64),
    Speed(f64),
    Disk,
    CpuTooSlow,
}

/// Somewhere the image model could run.
#[derive(Clone, Copy)]
struct Spot<'p> {
    pool: &'p Pool,
    limit: u64,
    residency: Residency,
    /// In memory that the language model does not use, such as a graphics card for pictures alone.
    apart: bool,
}

/// The best set for the machine, with other programs closed.
pub fn plan(profile: &Profile, catalog: &Catalog, options: &Options) -> Plan {
    plan_in(&pools(profile), profile, catalog, options)
}

/// The best set for the memory that is free at this moment.
pub fn plan_now(profile: &Profile, live: &LiveState, catalog: &Catalog, options: &Options) -> Plan {
    let pools: Vec<_> = pools(profile).into_iter().map(|p| p.limited_to(live)).collect();
    plan_in(&pools, profile, catalog, options)
}

fn plan_in(pools: &[Pool], profile: &Profile, catalog: &Catalog, options: &Options) -> Plan {
    let mac = profile.os.family == OsFamily::Macos;
    let language: Vec<_> = candidates(catalog, Ability::Text).collect();
    let image: Vec<_> = candidates(catalog, Ability::Image).collect();
    let mut notes = Vec::new();

    // Keep space on the drive for at least the smallest image model.
    let disk = options.disk_free_bytes.map_or(u64::MAX, |free| free.saturating_sub(DISK_RESERVE));
    let smallest_image = image.iter().map(|(m, v)| options.missing(m, v)).min().unwrap_or(0);
    let language_disk = disk.saturating_sub(smallest_image);

    let (pool, best) = choose_language(pools, &language, language_disk, options);
    let text_fits = best.is_some();
    let best = best.unwrap_or_else(|| {
        notes.push(too_little("language"));
        smallest(&language, |m, v| language_bytes(m, v, CONTEXTS[3]), Some(CONTEXTS[3]))
    });

    // The language model may have to shrink when both models must stay loaded.
    let mut sizes = vec![best];
    if options.keep_both_loaded {
        let here = |m, v| check_language(m, v, pool, language_disk, options).ok();
        sizes.extend(language.iter().filter_map(|(m, v)| here(m, v)));
        sizes.retain(|c| c.score() <= best.score());
        sizes.sort_by_key(|c| std::cmp::Reverse(c.score()));
    }
    let set = |keep: bool| {
        sizes.iter().find_map(|text| {
            let disk_left = disk.saturating_sub(options.missing(text.model, text.variant));
            let spots = match options.image_alone {
                true => spots_alone(pools),
                false => image_spots(pools, pool, text, keep),
            };
            let (picture, spot) = choose_image(&image, &spots, disk_left, options)?;
            Some((*text, picture, spot))
        })
    };
    let wants_both = set(options.keep_both_loaded);
    if options.keep_both_loaded && wants_both.is_none() {
        notes.push("No set was found that can stay loaded together, so the models take turns.".into());
    }
    let found = wants_both.or_else(|| set(false));
    let image_fits = found.is_some();
    let (text, picture, spot) = found.unwrap_or_else(|| {
        notes.push(too_little("image"));
        let spot = Spot { pool, limit: 0, residency: Residency::TakeTurns, apart: false };
        (best, smallest(&image, image_bytes, None), spot)
    });

    // Spend what is left on a longer context.
    let shares_memory = spot.residency == Residency::Together && !spot.apart;
    let text = longer_context(text, if shares_memory { picture.bytes } else { 0 }, pool);
    let disk_left = disk.saturating_sub(options.missing(text.model, text.variant));

    if spot.residency == Residency::TakeTurns {
        let mut note = "The language and image models take turns in memory, so switching between them means waiting for a reload.".to_string();
        let beside = choose_image(&image, &image_spots(pools, pool, &text, true), disk_left, options);
        if let Some((other, _)) = beside.filter(|_| !options.keep_both_loaded) {
            let (other, text) = (&other.model.name, &text.model.name);
            note += &format!(" {other} is less capable but could stay loaded beside {text}.");
        }
        notes.push(note);
    }
    let (ready, not_ready): (Vec<_>, Vec<_>) =
        profile.devices.iter().partition(|d| usable(d, profile, Ability::Text));
    if pool.devices.is_empty() && !spot.apart && !ready.is_empty() {
        notes
            .push("The GPU is not used, because it has too little memory or the amount is not known.".into());
    }
    if mac {
        notes.push(NEVER_ON_A_REAL_MAC.into());
    }
    notes.extend(nvidia_notes(profile));
    // The notes above explain the others.
    let mut names: Vec<&str> =
        not_ready.iter().filter(|d| d.cuda.is_none()).map(|d| d.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        notes.push(if mac {
            format!("{name} is not used, because it lacks matrix operations that the engines need. Models run on the processor.")
        } else {
            format!("{name} is not used yet, because its driver does not offer Vulkan, which the engines run on. A graphics driver with Vulkan changes that.")
        });
    }
    let on_nvidia = |place: &Placement| match place {
        Placement::Gpu { devices } => {
            profile.devices.iter().any(|d| d.vendor == Vendor::Nvidia && devices.contains(&d.id))
        }
        Placement::Cpu => false,
    };
    let untested: Vec<String> = [&text, &picture]
        .iter()
        .filter(|c| c.variant.load_tested.is_none())
        .map(|c| format!("{} ({})", c.model.name, c.variant.id))
        .collect();
    if !untested.is_empty() {
        notes.push(format!("Not yet test-loaded by Backbone's makers: {}.", untested.join(", ")));
    }

    let text_runner_up =
        runner_up(&language, &text, |m, v| check_language(m, v, pool, language_disk, options));
    let language_pick = |ability| Pick {
        ability,
        model_id: text.model.id.clone(),
        variant_id: text.variant.id.clone(),
        engine: text.model.engine,
        placement: pool.placement_for(text.bytes),
        fits: text_fits,
        memory_bytes: text.bytes,
        context_tokens: text.context,
        reason: match ability {
            Ability::Vision => format!("{} also reads images, so it needs no second model.", text.model.name),
            _ => language_reason(pool),
        },
        runner_up: text_runner_up.clone(),
        measured: None,
        experimental: mac || pool.cards_for(text.bytes) > 1 || on_nvidia(&pool.placement_for(text.bytes)),
    };
    let image_place = if shares_memory { pool.placement_beside(text.bytes) } else { spot.pool.one_device() };
    let image_pick = Pick {
        ability: Ability::Image,
        model_id: picture.model.id.clone(),
        variant_id: picture.variant.id.clone(),
        engine: picture.model.engine,
        experimental: mac || on_nvidia(&image_place),
        placement: image_place,
        fits: image_fits,
        memory_bytes: picture.bytes,
        context_tokens: None,
        reason: match (spot.apart, spot.residency) {
            (true, _) if spot.pool.devices.is_empty() => {
                "The best image model for the processor. The engine for pictures cannot use the graphics card here."
            }
            (true, _) => "The best image model for the graphics card, which the language model does not use.",
            (_, Residency::Together) => "The best image model that fits beside the language model.",
            (_, Residency::TakeTurns) => "The best image model that fits when it has the memory to itself.",
        }
        .into(),
        runner_up: runner_up(&image, &picture, |m, v| check_image(m, v, &spot, disk_left, options)),
        measured: None,
    };

    Plan {
        schema: Plan::SCHEMA.into(),
        simulated: matches!(profile.origin, Origin::Simulated { .. }),
        budget: Budget { bytes: pool.total(), explanation: pool.explanation.clone() },
        picks: vec![language_pick(Ability::Text), language_pick(Ability::Vision), image_pick],
        residency: spot.residency,
        download_bytes: options.missing(text.model, text.variant)
            + options.missing(picture.model, picture.variant),
        notes,
    }
}

/// Shown wherever a Mac gets a recommendation.
pub const NEVER_ON_A_REAL_MAC: &str = "Backbone has never run on a real Mac, only on a virtual one without a usable GPU. A model may fail to load.";

fn too_little(kind: &str) -> String {
    format!(
        "Memory or drive space is very low. The smallest {kind} model is suggested, and it may fail to load."
    )
}

/// Every place for an image model that has the computer to itself. The fastest comes last, because
/// the last one wins a tie.
fn spots_alone(pools: &[Pool]) -> Vec<Spot<'_>> {
    pools
        .iter()
        .rev()
        .map(|pool| Spot {
            pool,
            limit: pool.largest_device(),
            residency: Residency::TakeTurns,
            apart: false,
        })
        .collect()
}

/// Every place the image model could go, given where the language model is.
fn image_spots<'p>(pools: &'p [Pool], pool: &'p Pool, text: &Choice, keep_both: bool) -> Vec<Spot<'p>> {
    let beside = pool.left_on_one_device(text.bytes);
    let mut spots = vec![Spot { pool, limit: beside, residency: Residency::Together, apart: false }];
    if let Some(card) = pools.iter().find(|p| p.fast && !pool.fast) {
        let limit = card.largest_device();
        spots.push(Spot { pool: card, limit, residency: Residency::Together, apart: true });
    }
    if pool.fast && pool.largest_device() == 0 {
        // The engine for pictures cannot use these cards. The fastest place comes last and wins a tie.
        spots.extend(pools.iter().filter(|p| !p.fast).rev().map(|pool| Spot {
            pool,
            limit: pool.largest_device(),
            residency: Residency::Together,
            apart: true,
        }));
    }
    if !keep_both {
        // The CPU needs less memory than a GPU that shares RAM. Listed first, so the GPU wins a tie.
        if let Some(cpu) = pools.last().filter(|_| !pool.fast && !pool.devices.is_empty()) {
            let limit = cpu.total();
            spots.push(Spot { pool: cpu, limit, residency: Residency::TakeTurns, apart: false });
        }
        let limit = pool.largest_device();
        spots.push(Spot { pool, limit, residency: Residency::TakeTurns, apart: false });
    }
    spots
}

/// A better model is worth taking turns for. A more precise file of the same model is not.
fn choose_image<'a, 'p>(
    image: &[(&'a Model, &'a Variant)],
    spots: &[Spot<'p>],
    disk: u64,
    options: &Options,
) -> Option<(Choice<'a>, Spot<'p>)> {
    spots
        .iter()
        .flat_map(|s| {
            image.iter().filter_map(move |(m, v)| Some((check_image(m, v, s, disk, options).ok()?, *s)))
        })
        .max_by_key(|(c, s)| {
            let (rank, bytes) = c.score();
            (rank, s.residency == Residency::Together, s.apart, bytes)
        })
}

/// Default picks must allow commercial use.
fn candidates(catalog: &Catalog, ability: Ability) -> impl Iterator<Item = (&Model, &Variant)> {
    catalog
        .models
        .iter()
        .filter(move |m| m.abilities.contains(&ability) && m.licence.commercial_use == CommercialUse::Yes)
        .filter(move |m| ability != Ability::Text || m.abilities.contains(&Ability::Vision))
        .flat_map(|m| m.variants.iter().map(move |v| (m, v)))
}

/// Picks where to run and what. Pools come fastest first. A slower pool wins only when the
/// faster ones hold nothing good enough.
fn choose_language<'a, 'p>(
    pools: &'p [Pool],
    language: &[(&'a Model, &'a Variant)],
    disk: u64,
    options: &Options,
) -> (&'p Pool, Option<Choice<'a>>) {
    let mut best: Option<(&Pool, Choice)> = None;
    for pool in pools {
        let here = language
            .iter()
            .filter_map(|(m, v)| check_language(m, v, pool, disk, options).ok())
            .max_by_key(Choice::score);
        let Some(here) = here else { continue };
        if best.as_ref().is_none_or(|(_, b)| here.model.quality.rank > b.model.quality.rank) {
            best = Some((pool, here));
        }
        if best.as_ref().is_some_and(|(p, b)| p.fast && b.model.quality.rank >= GOOD_ENOUGH_RANK) {
            break;
        }
    }
    match best {
        Some((pool, choice)) => (pool, Some(choice)),
        None => (pools.last().expect("there is always a CPU pool"), None),
    }
}

fn check_language<'a>(
    m: &'a Model,
    v: &'a Variant,
    pool: &Pool,
    disk: u64,
    options: &Options,
) -> Result<Choice<'a>, Rejection> {
    let bytes = language_bytes(m, v, WANTED_CONTEXT);
    let is_upgrade = m.variants.first() != Some(v);
    let must_fit = if is_upgrade { language_bytes(m, v, CONTEXT_FOR_UPGRADE) } else { bytes };
    if must_fit > pool.total() {
        return Err(Rejection::Memory(must_fit));
    }
    if options.missing(m, v) > disk {
        return Err(Rejection::Disk);
    }
    if !pool.fast && !options.any_speed {
        let speed = speed_in(pool, m, v);
        if too_slow(speed) {
            return Err(Rejection::Speed(speed));
        }
    }
    Ok(Choice { model: m, variant: v, bytes, context: Some(WANTED_CONTEXT) })
}

/// A guess in tokens per second for a model outside a graphics card with its own memory.
pub fn expected_speed(profile: &Profile, placement: &Placement, m: &Model, v: &Variant) -> f64 {
    let on_cpu = *placement == Placement::Cpu;
    let pools = pools(profile);
    pools.iter().find(|p| !p.fast && p.devices.is_empty() == on_cpu).map_or(0.0, |p| speed_in(p, m, v))
}

fn too_slow(tokens_per_second: f64) -> bool {
    tokens_per_second < SPEED_FLOOR
}

fn speed_in(pool: &Pool, m: &Model, v: &Variant) -> f64 {
    let Sizing::Language { active_fraction, .. } = m.sizing else { return 0.0 };
    pool.throughput / (memory::weight_bytes(v) as f64 * active_fraction)
}

/// All files of a model for pictures, and its working buffers.
pub fn image_bytes(m: &Model, v: &Variant) -> u64 {
    let Sizing::Diffusion { overhead_bytes, .. } = m.sizing else { return u64::MAX };
    v.total_bytes() + overhead_bytes
}

fn check_image<'a>(
    m: &'a Model,
    v: &'a Variant,
    spot: &Spot,
    disk: u64,
    options: &Options,
) -> Result<Choice<'a>, Rejection> {
    let bytes = image_bytes(m, v);
    let suits_cpu = matches!(m.sizing, Sizing::Diffusion { suits_cpu: true, .. });
    if spot.pool.devices.is_empty() && !suits_cpu {
        return Err(Rejection::CpuTooSlow);
    }
    if bytes > spot.limit {
        return Err(Rejection::Memory(bytes));
    }
    if options.missing(m, v) > disk {
        return Err(Rejection::Disk);
    }
    Ok(Choice { model: m, variant: v, bytes, context: None })
}

fn smallest<'a>(
    all: &[(&'a Model, &'a Variant)],
    need: impl Fn(&Model, &Variant) -> u64,
    context: Option<u32>,
) -> Choice<'a> {
    let (model, variant) =
        *all.iter().min_by_key(|(_, v)| v.total_bytes()).expect("the catalog covers every ability");
    Choice { model, variant, bytes: need(model, variant), context }
}

/// The longest context that still leaves `image` bytes free on one device.
fn longer_context<'a>(c: Choice<'a>, image: u64, pool: &Pool) -> Choice<'a> {
    let Sizing::Language { max_context_tokens, .. } = c.model.sizing else { return c };
    CONTEXTS
        .into_iter()
        .filter(|n| *n <= max_context_tokens && Some(*n) > c.context)
        .map(|n| Choice { bytes: language_bytes(c.model, c.variant, n), context: Some(n), ..c })
        .filter(|n| n.bytes <= pool.total() && pool.left_on_one_device(n.bytes) >= image)
        // A longer context must not push the model onto another card.
        .find(|n| pool.cards_for(n.bytes) == pool.cards_for(c.bytes))
        .unwrap_or(c)
}

/// The next better model or variant, with the reason it was passed over.
fn runner_up<'a>(
    all: &[(&'a Model, &'a Variant)],
    chosen: &Choice,
    check: impl Fn(&'a Model, &'a Variant) -> Result<Choice<'a>, Rejection>,
) -> Option<RunnerUp> {
    let (m, v) = all
        .iter()
        .filter(|(m, v)| (m.quality.rank, v.total_bytes()) > chosen.score())
        .min_by_key(|(m, v)| (m.quality.rank, v.total_bytes()))?;
    let why_not = match check(m, v) {
        Err(Rejection::Memory(need)) => format!("needs about {}", gib_up(need)),
        Err(Rejection::Speed(s)) => format!("would write only about {s:.0} tokens per second (estimate)"),
        Err(Rejection::Disk) => "does not fit on the drive".into(),
        Err(Rejection::CpuTooSlow) => "would take too long without a GPU".into(),
        Ok(_) => "would not leave room for the other model".into(),
    };
    Some(RunnerUp { model_id: m.id.clone(), variant_id: v.id.clone(), why_not })
}

fn language_reason(pool: &Pool) -> String {
    let limit = if pool.fast { "" } else { " and should still answer at a usable speed" };
    format!("The best language model that fits in {}{limit}.", gib(pool.total()))
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
}

/// Rounds up, so that a need never reads as equal to a budget it does not fit.
fn gib_up(bytes: u64) -> String {
    format!("{:.1} GiB", (bytes as f64 / (1u64 << 30) as f64 * 10.0).ceil() / 10.0)
}
