//! The text of `backbone plan`.

use crate::{doctor::gib, models, run};
use backbone_planner::{LENGTHS, NEVER_ON_A_REAL_MAC, NEW_ON_NVIDIA, what_fits};
use backbone_schemas::*;
use std::fmt::Write;

/// `now` is the plan for the memory that is free at this moment, for a live computer.
pub fn report(profile: &Profile, catalog: &Catalog, best: &Plan, now: Option<&Plan>) -> String {
    let mut out = String::new();
    // Writing to a String cannot fail.
    let _ = write(&mut out, profile, catalog, best, now);
    out
}

fn write(
    o: &mut String,
    profile: &Profile,
    catalog: &Catalog,
    best: &Plan,
    now: Option<&Plan>,
) -> std::fmt::Result {
    para(o, if best.simulated { "Simulated      " } else { "This computer  " }, &machine(profile))?;
    para(o, "For models     ", &best.budget.explanation)?;
    fitting(o, catalog, best)?;

    writeln!(o, "\nRecommended")?;
    let names: Vec<String> = best.picks.iter().map(|p| name(catalog, &p.model_id, &p.variant_id)).collect();
    let width = names.iter().map(String::len).max().unwrap_or(0);
    let mut shown: Vec<&Pick> = Vec::new();
    for (pick, name) in best.picks.iter().zip(&names) {
        let label = label(pick.ability);
        if shown.iter().any(|s| s.model_id == pick.model_id) {
            writeln!(o, "  {label:<8} {name:<width$}  the same model, no extra download")?;
            continue;
        }
        shown.push(pick);
        if let Err(why) = run::engine_for(pick.ability).runs_on(&profile.os) {
            para(o, &format!("  {label:<8} "), &format!("not on this system: {why}"))?;
            continue;
        }
        let about = format!(
            "{name:<width$}  {} download, uses {} on {}{}",
            gib(download(catalog, pick)),
            gib(pick.memory_bytes),
            short_place(&pick.placement, profile),
            if pick.experimental { ", experimental" } else { "" }
        );
        para(o, &format!("  {label:<8} "), &about)?;
        if let Some(m) = &pick.measured {
            para(o, "           ", &format!("Measured: {}", models::speed(m)))?;
        }
    }
    if shown.iter().all(|p| p.measured.is_none()) {
        writeln!(o, "  Speed    unmeasured on this computer")?;
    }

    if let Some(offer) = &best.offer {
        also(o, catalog, profile, offer)?;
    }

    writeln!(o, "\nWhy")?;
    for pick in &best.picks {
        let mut why = pick.reason.clone();
        if let Some(r) = pick.runner_up.as_ref().filter(|_| pick.ability != Ability::Vision) {
            why +=
                &format!(" The next step up, {}, {}.", name(catalog, &r.model_id, &r.variant_id), r.why_not);
        }
        para(o, &format!("  {:<8} ", label(pick.ability)), &why)?;
        let tested = catalog.model(&pick.model_id).filter(|m| m.quality.test.is_some());
        if let Some(m) = tested.filter(|_| pick.ability != Ability::Vision) {
            grounds(o, "           ", m, &pick.variant_id)?;
        }
    }
    para(
        o,
        "  Order    ",
        "Where no public test is named, which model is better is Backbone's own judgement, from size and \
         generation.",
    )?;

    if !best.notes.is_empty() {
        writeln!(o, "\nWorth knowing")?;
        for n in &best.notes {
            para(o, "  - ", n)?;
        }
    }
    if let Some(now) = now {
        right_now(o, &profile.os, catalog, best, now, true)?;
        writeln!(o, "\nGet these models and open the page for chat and pictures: backbone start")?;
    }
    Ok(())
}

/// The public test that speaks for a model, with its address on a line of its own.
fn grounds(o: &mut String, indent: &str, m: &Model, variant: &str) -> std::fmt::Result {
    para(o, indent, &m.quality.grounds(variant))?;
    m.quality.test.as_ref().map_or(Ok(()), |t| writeln!(o, "{indent}{}", t.url))
}

/// A better model that runs only when it is asked for.
fn also(o: &mut String, catalog: &Catalog, profile: &Profile, offer: &Pick) -> std::fmt::Result {
    writeln!(o, "\nAlso possible, when you name it")?;
    let ram = match offer.ram_bytes {
        0 => String::new(),
        bytes => format!(" and {} of RAM", gib(bytes)),
    };
    let about = format!(
        "{}  {} download, uses {} on {}{ram}. {}",
        name(catalog, &offer.model_id, &offer.variant_id),
        gib(download(catalog, offer)),
        gib(offer.memory_bytes),
        short_place(&offer.placement, profile),
        offer.reason
    );
    para(o, "  Text     ", &about)?;
    let model = catalog.model(&offer.model_id);
    if let Some(m) = model.filter(|m| m.quality.test.is_some()) {
        grounds(o, "             ", m, &offer.variant_id)?;
    }
    if let Some((m, rules)) = model.and_then(|m| Some((m, m.licence.usage_policy.as_ref()?))) {
        writeln!(o, "             {} has rules for its use:\n             {rules}", m.publisher)?;
    }
    let id = format!("{}:{}", offer.model_id, offer.variant_id);
    writeln!(o, "             backbone pull {id}\n             backbone run text --model {id}")
}

/// The computer and the picks in a few lines.
pub fn short(profile: &Profile, catalog: &Catalog, best: &Plan) -> String {
    let mut o = String::new();
    let _ = para(&mut o, "This computer  ", &machine(profile));
    let _ = writeln!(o, "For models     {}\n\nRecommended", gib(best.budget.bytes));
    for p in &best.picks {
        if let Err(why) = run::engine_for(p.ability).runs_on(&profile.os) {
            // Said once for the model that does both.
            if p.ability != Ability::Vision {
                let what = if p.ability == Ability::Image { "pictures" } else { "text" };
                let _ = para(&mut o, "  ", &format!("No {what}: {why}"));
            }
            continue;
        }
        let what = match p.ability {
            Ability::Text => "writes text",
            Ability::Vision => "reads pictures",
            Ability::Image => "makes pictures",
        };
        let speed = p.measured.as_ref().filter(|_| p.ability != Ability::Vision);
        let speed = speed.map_or(String::new(), |m| match m.unit {
            SpeedUnit::TokensPerSecond => format!(", {:.1} tokens per second here", m.value),
            SpeedUnit::SecondsPerImage => format!(", {:.0} seconds for one here", m.value),
        });
        let _ = para(&mut o, "  ", &format!("{} {what}{speed}", name(catalog, &p.model_id, &p.variant_id)));
    }
    if profile.os.family == OsFamily::Macos {
        let _ = writeln!(o);
        let _ = para(&mut o, "", NEVER_ON_A_REAL_MAC);
    }
    if best.notes.iter().any(|n| n == NEW_ON_NVIDIA) {
        let _ = writeln!(o);
        let _ = para(&mut o, "", NEW_ON_NVIDIA);
    }
    o
}

/// Width of the usual terminal window.
const WIDTH: usize = 80;
/// More columns do not fit in [`WIDTH`].
const MOST_COLUMNS: usize = 11;

/// The table of what fits. Its filled part has another outline on every computer.
fn fitting(o: &mut String, catalog: &Catalog, best: &Plan) -> std::fmt::Result {
    let all = what_fits(best, catalog);
    // Without a pick that fits there is nothing to show.
    if !all.iter().any(|c| c.picked.is_some()) {
        return Ok(());
    }
    let columns = &all[all.len().saturating_sub(MOST_COLUMNS)..];
    writeln!(o, "\nText models that fit, in GiB. Blank: does not fit. In brackets: recommended.")?;
    writeln!(o, "\n  Tokens of text")?;
    for (i, length) in LENGTHS.iter().enumerate().rev() {
        let mut line = format!("  {:>5}k", length / 1024);
        for c in columns {
            let number = c.cells[i].map_or(String::new(), |b| {
                let gib = b as f64 / (1u64 << 30) as f64;
                if gib < 99.95 { format!("{gib:.1}") } else { format!("{gib:.0}") }
            });
            line += &if c.picked == Some(i) {
                format!("{:>6}", format!("[{number}]"))
            } else {
                format!("{number:>5} ")
            };
        }
        writeln!(o, "{}", line.trim_end())?;
    }

    let (mut bits, mut sizes, mut families) = (String::new(), String::new(), String::new());
    let mut last = "";
    for (i, c) in columns.iter().enumerate() {
        let (family, size) = family_and_size(&c.model.name);
        let number = c.variant.id.trim_start_matches(|x: char| !x.is_ascii_digit());
        let end = number.find(|x: char| !x.is_ascii_digit() && x != '.').unwrap_or(number.len());
        bits += &format!("{:>5} ", &number[..end]);
        sizes += &format!("{size:>5} ");
        if family != last {
            // Starts at the first column of the family. A long name at the right edge moves left.
            let start = (i * 6 + 1).min(72_usize.saturating_sub(family.len()));
            // The long name before it loses its last words.
            while let Some(space) = families.rfind(' ').filter(|_| families.len() >= start) {
                families.truncate(space);
            }
            let start = start.max(if families.is_empty() { 0 } else { families.len() + 1 });
            families = format!("{families:<start$}{family}");
            last = family;
        }
    }
    writeln!(o, "\n  Bits  {}", bits.trim_end())?;
    writeln!(o, "  Size  {}", sizes.trim_end())?;
    writeln!(o, "  Name  {families}")?;
    match all.len() - columns.len() {
        0 => {}
        1 => writeln!(o, "\n  One smaller file fits too.")?,
        n => writeln!(o, "\n  {n} smaller files fit too.")?,
    }
    Ok(())
}

/// "Muse Glimmer 1.5 30B" is a "Muse Glimmer 1.5" of size "30B". Some have no size in their name.
fn family_and_size(name: &str) -> (&str, &str) {
    let is_size = |w: &&str| w.ends_with('B') && w.starts_with(|c: char| c.is_ascii_digit());
    let Some(size) = name.split(' ').find(is_size) else { return (name, "") };
    (name.split(size).next().unwrap_or(name).trim_end(), size)
}

/// What to know before the recommended models are downloaded. Empty when they would start now.
pub fn too_little_now(os: &Os, catalog: &Catalog, best: &Plan, now: &Plan) -> String {
    let mut o = String::new();
    let _ = right_now(&mut o, os, catalog, best, now, false);
    o
}

/// Says what to do when the recommended models need more memory than is free.
fn right_now(
    o: &mut String,
    os: &Os,
    catalog: &Catalog,
    best: &Plan,
    now: &Plan,
    commands: bool,
) -> std::fmt::Result {
    let mut lines = Vec::new();
    // More free memory changes nothing for an engine that does not run here.
    let able = |a: &Ability| run::engine_for(*a).runs_on(os).is_ok();
    for ability in [Ability::Text, Ability::Image].into_iter().filter(able) {
        let (Some(want), Some(have)) = (best.pick(ability), now.pick(ability)) else { continue };
        if (&want.model_id, &want.variant_id) == (&have.model_id, &have.variant_id) && have.fits {
            continue;
        }
        let wanted =
            format!("{} needs {}", name(catalog, &want.model_id, &want.variant_id), gib(want.memory_bytes));
        let label = label(ability);
        lines.push(match have.fits {
            true => {
                let other = name(catalog, &have.model_id, &have.variant_id);
                let command = format!("backbone pull {}:{}", have.model_id, have.variant_id);
                let end = if commands { ":" } else { "." };
                (label, format!("{wanted}. {other} would start now{end}"), commands.then_some(command))
            }
            false => (label, format!("{wanted}. No model is small enough to start now."), None),
        });
    }
    if lines.is_empty() {
        return Ok(());
    }
    writeln!(o)?;
    let free = gib(now.budget.bytes);
    para(
        o,
        "",
        &format!("Right now only {free} is free for models. Close other programs, or start smaller:"),
    )?;
    for (label, text, command) in lines {
        para(o, &format!("  {label:<8} "), &text)?;
        if let Some(command) = command {
            writeln!(o, "             {command}")?;
        }
    }
    Ok(())
}

/// Writes `first` and then `text`, in lines of at most [`WIDTH`] characters. Further lines start
/// below the start of `text`. Spaces inside a line stay as they are.
fn para(o: &mut String, first: &str, text: &str) -> std::fmt::Result {
    let room = WIDTH - first.len();
    let (mut start, mut rest) = (first.to_string(), text);
    while rest.chars().count() > room {
        let end = rest.char_indices().nth(room + 1).map_or(rest.len(), |(i, _)| i);
        // A single word that is too long stays whole.
        let Some(space) = rest[..end].rfind(' ').or_else(|| rest.find(' ')) else { break };
        writeln!(o, "{start}{}", rest[..space].trim_end())?;
        start = " ".repeat(first.len());
        rest = rest[space..].trim_start();
    }
    writeln!(o, "{start}{rest}")
}

fn label(a: Ability) -> &'static str {
    match a {
        Ability::Text => "Text",
        Ability::Vision => "Vision",
        Ability::Image => "Image",
    }
}

pub fn name(catalog: &Catalog, model: &str, variant: &str) -> String {
    format!("{} ({variant})", catalog.model(model).map_or(model, |m| m.name.as_str()))
}

fn download(catalog: &Catalog, pick: &Pick) -> u64 {
    let variant = catalog.model(&pick.model_id).and_then(|m| m.variant(&pick.variant_id));
    variant.map_or(0, Variant::total_bytes)
}

pub fn place(p: &Placement, profile: &Profile) -> String {
    match p {
        Placement::Cpu => "the CPU".into(),
        Placement::Gpu { devices } => match &devices[..] {
            [one] => profile.devices.iter().find(|d| d.id == *one).map_or(one.clone(), |d| plain(&d.name)),
            many => format!("{} GPUs", many.len()),
        },
    }
}

/// Like [`place`], for text that names the hardware already.
fn short_place(p: &Placement, profile: &Profile) -> String {
    let same = profile.devices.windows(2).all(|d| d[0].name == d[1].name);
    match p {
        Placement::Gpu { devices } if same && devices.len() == 1 => {
            if profile.devices.len() == 1 { "the GPU" } else { "one GPU" }.into()
        }
        _ => place(p, profile),
    }
}

/// A hardware name without the marks for trademarks, which only make it longer.
fn plain(name: &str) -> String {
    name.replace("(R)", "").replace("(TM)", "")
}

/// A computer in one line.
pub fn machine(p: &Profile) -> String {
    let mut parts = vec![plain(&p.cpu.name), format!("{} RAM", gib(p.ram.total_bytes))];
    let mut counted: Vec<(&str, usize)> = Vec::new();
    for d in &p.devices {
        match counted.iter_mut().find(|c| c.0 == d.name) {
            Some(c) => c.1 += 1,
            None => counted.push((&d.name, 1)),
        }
    }
    parts.extend(
        counted
            .iter()
            .map(|(n, count)| if *count > 1 { format!("{count} x {}", plain(n)) } else { plain(n) }),
    );
    if counted.is_empty() {
        parts.push("no GPU".into());
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use backbone_planner::{Options, plan, plan_now};

    fn laptop() -> Profile {
        Profile::from_json(include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json")).unwrap()
    }

    fn text_with_free_ram(gib: u64) -> String {
        let (p, c, o) = (laptop(), crate::catalog(), Options::default());
        let live = LiveState { ram_available_bytes: gib << 30, ..Default::default() };
        report(&p, &c, &plan(&p, &c, &o), Some(&plan_now(&p, &live, &c, &o)))
    }

    #[test]
    fn the_report_names_three_picks_and_does_not_invent_a_speed() {
        let text = text_with_free_ram(14);
        for part in
            ["Text ", "Vision ", "Image ", "the same model, no extra download", "unmeasured on this computer"]
        {
            assert!(text.contains(part), "missing {part:?} in\n{text}");
        }
        assert!(!text.contains("Right now"), "{text}");
    }

    /// A Mac with macOS 15 was told that 8.91 GiB is too little for a picture model of 1.01 GiB.
    #[test]
    fn an_engine_that_does_not_run_here_is_no_question_of_memory() {
        let (mut p, c, o) = (laptop(), crate::catalog(), Options::default());
        (p.os.family, p.os.version) = (OsFamily::Macos, Some("15.8.3".into()));
        let live = LiveState { ram_available_bytes: 14 << 30, ..Default::default() };
        let (mut best, mut now) = (plan(&p, &c, &o), plan_now(&p, &live, &c, &o));
        run::mark_blocked(&mut best, &p.os);
        run::mark_blocked(&mut now, &p.os);
        let text = report(&p, &c, &best, Some(&now));
        assert!(text.contains("not on this system") && !text.contains("Right now"), "{text}");
        assert!(short(&p, &c, &best).contains("No pictures: stable-diffusion.cpp needs macOS 26"));
    }

    #[test]
    fn the_table_agrees_with_the_plan_on_every_computer() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/profiles");
        let mut computers = 0;
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let p = Profile::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let (c, name) = (crate::catalog(), path.display());
            let best = plan(&p, &c, &Options::default());
            let all = what_fits(&best, &c);
            let picked: Vec<u64> = all.iter().filter_map(|c| c.cells[c.picked?]).collect();
            assert_eq!(picked, [best.pick(Ability::Text).unwrap().memory_bytes], "{name}");

            let mut text = String::new();
            fitting(&mut text, &c, &best).unwrap();
            assert_eq!(
                text.lines().filter(|l| l.contains("k ") && l.contains('[')).count(),
                1,
                "{name}\n{text}"
            );
            let text = report(&p, &c, &best, Some(&best));
            // An address stays in one piece, so that it can be opened.
            let short = |l: &str| l.len() <= WIDTH || l.trim_start().starts_with("https://");
            assert!(text.lines().all(|l| short(l) && l.is_ascii()), "{name}\n{text}");
            // More text never needs less memory, so the filled part has no holes.
            for c in &all {
                assert!(c.cells.windows(2).all(|w| w[1].is_none() || w[0] < w[1]), "{name}");
            }
            computers += 1;
        }
        assert!(computers >= 13);
    }

    #[test]
    fn there_is_no_table_when_nothing_fits() {
        let mut p = laptop();
        p.devices.clear();
        p.ram.total_bytes = 1 << 30;
        let c = crate::catalog();
        let text = report(&p, &c, &plan(&p, &c, &Options::default()), None);
        assert!(!text.contains("Blank:"), "{text}");
    }

    #[test]
    fn low_memory_leads_to_a_smaller_start() {
        let text = text_with_free_ram(4);
        // On the CPU, where no driver takes a share. The GPU's 2.5 GiB would only hold the 0.8B.
        assert!(text.contains("Right now only 3.25 GiB is free"), "{text}");
        assert!(text.contains("backbone pull qwen3.5-2b:q4_k_m"), "{text}");
        // The words stand on two lines.
        let words = text_with_free_ram(1).split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("No model is small enough to start now."), "{words}");
    }
}
