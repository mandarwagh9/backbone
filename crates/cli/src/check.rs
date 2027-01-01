//! `backbone check`: tries everything once and writes a report that a tester can read and pass on.
//! Nothing is sent anywhere.

use crate::{doctor, engine, guard, images, models, paths, peak, questions, recommend, run, tune::today};
use backbone_engines::llama;
use backbone_planner::plan;
use backbone_schemas::*;
use backbone_store::Store;
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    fs,
    io::{IsTerminal, stdin},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};

const PICTURE: &[u8] = include_bytes!("../assets/check.png");

/// Set by `packaging/make.py`, so that a report names the exact code.
const BUILD: &str = match option_env!("BACKBONE_BUILD") {
    Some(build) => build,
    None => "local build",
};

#[derive(clap::Args)]
pub struct Check {
    /// Try the recommended models, which can be large. Without it, the two smallest (1.33 GiB)
    #[arg(long)]
    recommended: bool,
    /// Try the model that `backbone plan` lists under "Also possible", with a part of it in RAM. Large
    #[arg(long, conflicts_with = "recommended")]
    also_possible: bool,
    /// Try this model of `backbone list`, for example to compare two on your computer
    #[arg(long, value_name = "NAME", conflicts_with_all = ["recommended", "also_possible"])]
    model: Option<String>,
    /// Do not ask before downloading
    #[arg(long)]
    yes: bool,
    /// Where to write the report
    #[arg(long, default_value = "backbone-report.txt", value_name = "FILE")]
    output: PathBuf,
}

struct Report {
    file: PathBuf,
    text: String,
    problems: u32,
}

impl Report {
    /// Written after every step, so that a crash leaves the steps before it.
    fn add(&mut self, title: &str, body: &str) -> Result<(), String> {
        let body = scrub(body.trim_end(), &home_dir());
        // It can be anywhere, and folder names can be private too.
        let body = without(&body, &paths::home().display().to_string(), "(Backbone's folder)");
        let _ = writeln!(self.text, "== {title} ==\n{body}\n");
        fs::write(&self.file, &self.text).map_err(|e| format!("could not write {}: {e}", self.file.display()))
    }

    fn step(&mut self, title: &str, result: Result<String, String>) -> Result<(), String> {
        match result {
            Ok(body) => {
                eprintln!("  worked");
                self.add(title, &format!("Result: worked\n{body}"))
            }
            Err(e) => {
                self.problems += 1;
                eprintln!("  PROBLEM: {e}");
                self.add(title, &format!("Result: PROBLEM\n{e}"))
            }
        }
    }
}

pub fn check(catalog: &Catalog, options: Check) -> Result<(), String> {
    let picture = options.output.with_extension("png");
    if picture == options.output {
        return Err("the report is a text file, and the picture gets the ending .png. Choose another ending with --output".into());
    }
    if let Some(there) = [&options.output, &picture].into_iter().find(|f| f.exists()) {
        return Err(format!(
            "{} already exists. Move it away, or choose another name with --output",
            there.display()
        ));
    }
    let store = Store::new(paths::models());
    let found = backbone_probe::detect(store.dir());
    let profile = &found.profile;
    let best = plan(profile, catalog, &models::drive(&store, catalog, profile, &found.live));
    // A language model that was asked for. The picture beside it is made by the smallest one.
    let asked = match (&best.offer, &options.model) {
        (_, Some(name)) => {
            let (model, variant) = models::by_name(catalog, name)?;
            if model.abilities.contains(&Ability::Image) {
                return Err(format!("{} makes pictures. Name one that writes text", model.name));
            }
            Some(format!("{}:{}", model.id, variant.id))
        }
        (None, _) if options.also_possible => {
            return Err("`backbone plan` lists nothing under \"Also possible\" for this computer".into());
        }
        (offer, _) => offer
            .as_ref()
            .filter(|_| options.also_possible)
            .map(|o| format!("{}:{}", o.model_id, o.variant_id)),
    };
    let name = |a: Ability| {
        if let (Some(asked), true) = (&asked, a != Ability::Image) {
            return asked.clone();
        }
        let pick = best.pick(a).expect("a plan names a model for every ability");
        match (options.recommended, a) {
            (true, _) => format!("{}:{}", pick.model_id, pick.variant_id),
            (false, Ability::Image) => "sdxs-512:q8_0".into(),
            (false, _) => "qwen3.5-0.8b:q4_k_m".into(),
        }
    };
    let blocked = |a: Ability| run::engine_for(a).runs_on(&profile.os).err();
    let mut names: Vec<_> = Ability::ALL.into_iter().filter(|a| blocked(*a).is_none()).map(name).collect();
    names.dedup();
    if names.is_empty() {
        return Err("none of the engines runs on this system".into());
    }

    let (mut missing, mut engines) = (0, 0);
    for n in &names {
        let (model, variant) = models::by_name(catalog, n)?;
        missing += store.missing_bytes(variant);
        // On an NVIDIA card the Vulkan engine is tried as well.
        let best = engine::for_model(profile, catalog, model, variant);
        let also = run::engine_for(model.abilities[0]);
        engines += best.missing_bytes(&paths::engines());
        if best.cuda {
            engines += also.missing_bytes(&paths::engines());
        }
    }
    eprintln!("This tries text, pictures and questions about pictures on this computer, with:");
    names.iter().for_each(|n| eprintln!("  {n}"));
    eprintln!("Close other large programs first. The report stays here until you send it to someone.");
    if missing + engines > 0 {
        eprintln!("It downloads {} of models and {} of engines.", doctor::gib(missing), doctor::gib(engines));
    }
    if !options.yes && !agreed()? {
        return Err("stopped. Nothing was downloaded".into());
    }

    let mut report = Report { file: options.output.clone(), text: String::new(), problems: 0 };
    report.add(
        "Backbone check",
        &format!(
            "Version {} ({BUILD}), {}\n\
             This file holds your hardware, driver versions, free memory, and what the test models answered.\n\
             It holds no name, address, serial number or file of yours. Please read it before you send it.",
            env!("CARGO_PKG_VERSION"),
            today()
        ),
    )?;
    let models_dir = paths::display(store.dir());
    report.add("Hardware", &doctor::report(profile, &found.live, &models_dir))?;
    report.add("Recommendation", &recommend::report(profile, catalog, &best, None))?;

    for n in &names {
        eprintln!("\nDownloading {n}");
        let start = Instant::now();
        let result = models::pull(catalog, n);
        report.step(
            &format!("Download {n}"),
            result.map(|()| format!("{:.0} s", start.elapsed().as_secs_f64())),
        )?;
    }

    let text = name(Ability::Text);
    for (way, title) in
        [(Way::Best, "Text"), (Way::Vulkan, "Text with the Vulkan engine"), (Way::Cpu, "Text on the CPU")]
    {
        if way == Way::Cpu && asked.is_some() {
            // Large, and what matters is the card.
            continue;
        }
        match text_step(catalog, &store, &text, way, title).transpose() {
            Some(result) => report.step(title, result)?,
            None if way == Way::Cpu => eprintln!("  already done, there is no GPU to compare with"),
            None => {}
        }
    }
    eprintln!("\nQuestion about a picture");
    let result = vision_step(catalog, &store, &name(Ability::Vision));
    report.step("Question about a picture", result)?;
    // The smallest model gets few of them right anywhere, and takes its time for it.
    if options.recommended || asked.is_some() {
        eprintln!("\n30 questions with answers that a program can check");
        let result = questions_step(catalog, &store, &name(Ability::Vision));
        report.step("30 questions", result)?;
    }
    eprintln!("\nPicture");
    if let Some(why) = blocked(Ability::Image) {
        eprintln!("  not on this system: {why}");
        report.add("Picture", &format!("Result: not on this system\n{why}"))?;
    } else {
        for (way, title) in [(Way::Best, "Picture"), (Way::Vulkan, "Picture with the Vulkan engine")] {
            let result = image_step(catalog, &store, &name(Ability::Image), &picture, way);
            if let Some(result) = result.transpose() {
                report.step(title, result)?;
            }
        }
    }

    report.add("Hardware profile", &profile.to_json())?;
    report.add(
        "Your notes (please fill in)",
        "What confused you or went wrong?\n\n\nDid you expect a different recommendation?\n\n\nWhat would you use this for?\n\n",
    )?;
    println!(
        "\n{}\nReport: {}",
        match report.problems {
            0 => "Everything worked.".to_string(),
            1 => "One step had a problem. That is useful to know.".into(),
            n => format!("{n} steps had a problem. That is useful to know."),
        },
        report.file.display()
    );
    if picture.is_file() {
        println!("Picture: {}", picture.display());
    }
    println!(
        "Nothing has been sent. Please read the report, add your notes at the end, and send it yourself."
    );
    Ok(())
}

fn agreed() -> Result<bool, String> {
    if !stdin().is_terminal() {
        return Err("there is nobody to ask. Run it again with --yes".into());
    }
    eprint!("\nStart? Type y and press Enter: ");
    let mut line = String::new();
    stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(["y", "yes"].contains(&line.trim().to_lowercase().as_str()))
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Best,
    /// The Vulkan engine, where the best one is the CUDA engine. Shows which one is faster, and whether
    /// the other works when one does not.
    Vulkan,
    Cpu,
}

/// Whether the Vulkan engine can be compared with the CUDA engine.
fn two_engines(profile: &Profile, pick: &Pick) -> bool {
    engine::on(profile, pick.ability, &pick.placement).cuda && engine::has_vulkan(profile, &pick.placement)
}

/// What was started before, as the name of the model and its place. The first start is slower, because
/// the driver prepares its programs and the files come from the drive.
static STARTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Started {
    server: llama::Server,
    on_gpu: bool,
    /// Memory where it runs, and RAM beside a card.
    planned: (u64, u64),
    /// Whether the plan is about memory that a card has of its own.
    own_memory: bool,
    /// Where it runs, how long it took to load, and what Backbone remarked.
    about: String,
}

/// `None` when the CPU was asked for and the model runs there anyway, or when there is only one engine.
fn start(
    catalog: &Catalog,
    store: &Store,
    name: &str,
    ability: Ability,
    way: Way,
    title: Option<&str>,
) -> Result<Option<Started>, String> {
    let found = backbone_probe::detect(store.dir());
    let choice = run::choose(catalog, &found.profile, &found.live, ability, |_, v| store.has(v), Some(name))?;
    if way == Way::Vulkan && !two_engines(&found.profile, &choice.pick) {
        return Ok(None);
    }
    title.iter().for_each(|t| eprintln!("\n{t}"));
    let pick = &choice.pick;
    let (planned, own_memory) = ((pick.memory_bytes, pick.ram_bytes), on_a_card(&found.profile, pick));
    let (engine, mut settings) =
        run::prepare(catalog, store, &found.profile, &choice.pick, way != Way::Vulkan)?;
    if let Some(trouble) = engine.trouble {
        // The model would run with the other engine. This is the place to hear about it.
        return Err(trouble);
    }
    if way == Way::Cpu {
        if settings.devices.is_empty() {
            return Ok(None);
        }
        settings.devices.clear();
    }
    let place = match settings.devices.is_empty() {
        true => "the CPU".into(),
        false => {
            format!(
                "{} ({})",
                recommend::place(&choice.pick.placement, &found.profile),
                settings.devices.join(", ")
            )
        }
    };
    let seen: Vec<String> = match llama::devices(&engine.program) {
        Ok(list) => list.into_iter().map(|(id, name)| format!("{id} {name}")).collect(),
        Err(e) => vec![e],
    };
    let this = format!("{name} {} {place}", engine.release.version);
    let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    let when = if started.contains(&this) { "again" } else { "for the first time here" };
    started.push(this);
    let start = Instant::now();
    let server = llama::Server::start(&engine.program, &settings, &paths::logs().join("llama-server.log"))
        .map_err(|e| format!("on {place}: {e}"))?;
    let mut about = format!(
        "{name} on {place}, context {}\nEngine: {} {}\nFree RAM before: {}\nGPUs the engine sees: {}\nLoading {when}: {:.1} s\n",
        settings.context_tokens,
        engine.release.name,
        engine.release.version,
        doctor::gib(found.live.ram_available_bytes),
        if seen.is_empty() { "none".into() } else { seen.join("; ") },
        start.elapsed().as_secs_f64()
    );
    if let Some(note) = choice.note {
        about += &format!("Note: {note}\n");
    }
    Ok(Some(Started { server, on_gpu: !settings.devices.is_empty(), planned, own_memory, about }))
}

/// Whether a pick runs in memory that a graphics card has of its own.
fn on_a_card(profile: &Profile, pick: &Pick) -> bool {
    matches!(pick.placement, Placement::Gpu { .. })
        && !guard::holds_ram(profile, &Pick { ram_bytes: 0, ..pick.clone() })
}

fn ask(server: &mut llama::Server, message: Value, limit: u32) -> Result<(String, String), String> {
    let start = Instant::now();
    let limit = server.thinking().room_for(limit);
    let r = server.chat(&[message], Some(limit), &mut |_| {})?;
    let line = format!(
        "{} tokens at {:.1} per second, {:.1} s to read {} tokens, {:.1} s in all",
        r.tokens,
        r.tokens_per_second,
        r.prompt_seconds,
        r.prompt_tokens,
        start.elapsed().as_secs_f64()
    );
    Ok((r.text.trim().to_string(), line))
}

/// About 4,000 tokens to read, like a long file or the instructions of a coding agent.
fn logbook() -> String {
    let mut text = String::from("This is the logbook of a lighthouse. A question follows at the end.\n");
    for day in 1..=160 {
        let (wind, ships) = (day * 7 % 60, day * 13 % 30);
        let lamp = if day == 97 { "went out" } else { "was lit" };
        let _ = writeln!(text, "Day {day}: wind {wind} km/h, {ships} ships passed, the lamp {lamp}.");
    }
    text + "On which day did the lamp go out? Answer with the number."
}

fn text_step(
    catalog: &Catalog,
    store: &Store,
    name: &str,
    way: Way,
    title: &str,
) -> Result<Option<String>, String> {
    let Some(mut s) = start(catalog, store, name, Ability::Text, way, Some(title))? else { return Ok(None) };
    let mut out = s.about;
    // Short to see that it makes sense, then twice longer for the speed. The first run is slower.
    let mut questions = vec![
        ("What is the capital of France? Answer in one word.".to_string(), 32),
        ("Write a long story about a lighthouse keeper.".into(), 128),
        ("Describe in detail how bread is made, from the field to the table.".into(), 128),
    ];
    if s.on_gpu {
        questions.push((logbook(), 32));
    }
    for (question, limit) in questions {
        let (answer, speed) = ask(&mut s.server, json!({ "role": "user", "content": question }), limit)
            .map_err(|e| format!("{out}{e}"))?;
        let question = match question.char_indices().nth(120) {
            Some((at, _)) => format!("{} ...", &question[..at]),
            None => question,
        };
        if answer.is_empty() {
            return Err(format!("{out}The answer to {question:?} was empty."));
        }
        let shown: String = answer.chars().take(200).collect();
        let _ = write!(out, "\nQ: {question}\nA: {shown}\n{speed}\n");
    }
    Ok(Some(out))
}

fn vision_step(catalog: &Catalog, store: &Store, name: &str) -> Result<String, String> {
    let mut s = start(catalog, store, name, Ability::Vision, Way::Best, None)?
        .expect("only the others can be skipped");
    let question = "Which shapes and colours do you see, and what does the text say?";
    let message = llama::image_message(PICTURE, question)?;
    let (answer, speed) = ask(&mut s.server, message, 200).map_err(|e| format!("{}{e}", s.about))?;
    let out = format!("{}\nQ: {question}\nA: {answer}\n{speed}\n", s.about);
    match saw_the_picture(&answer) {
        true => Ok(out),
        false => Err(format!(
            "{out}The answer does not fit the picture: a red circle, a blue square, a green triangle and an invoice."
        )),
    }
}

/// Shows how good a model is at short work, and how much memory it takes for text, pictures and tools.
fn questions_step(catalog: &Catalog, store: &Store, name: &str) -> Result<String, String> {
    let watch = peak::Watch::start();
    let mut s = start(catalog, store, name, Ability::Vision, Way::Best, None)?
        .expect("only the others can be skipped");
    s.server.seed = Some(1);
    let result = questions::ask(&mut s.server).map_err(|e| format!("{}{e}", s.about))?;
    let memory = peak::line(watch.end(), s.planned, s.own_memory);
    let out = format!("{}{memory}{}", s.about, result.text);
    if result.plain == 0 {
        return Err(format!("{out}None of the plain questions was answered right, so something is broken."));
    }
    Ok(out)
}

/// Small models get details wrong. This only tells an answer about the picture from nonsense.
fn saw_the_picture(answer: &str) -> bool {
    let answer = answer.to_lowercase();
    ["red", "blue", "green", "circle", "triangle", "4827"].iter().filter(|w| answer.contains(*w)).count() >= 3
}

fn image_step(
    catalog: &Catalog,
    store: &Store,
    name: &str,
    keep: &Path,
    way: Way,
) -> Result<Option<String>, String> {
    let mut out = String::new();
    let mut first: Option<Vec<u8>> = None;
    for number in 1..=2 {
        let found = backbone_probe::detect(store.dir());
        let choice = run::choose(
            catalog,
            &found.profile,
            &found.live,
            Ability::Image,
            |_, v| store.has(v),
            Some(name),
        )?;
        if way == Way::Vulkan && !two_engines(&found.profile, &choice.pick) {
            return Ok(None);
        }
        if number == 1 {
            let place = recommend::place(&choice.pick.placement, &found.profile);
            let _ = writeln!(out, "{name}, planned for {place}");
            let _ = writeln!(out, "Free RAM before: {}", doctor::gib(found.live.ram_available_bytes));
            choice.note.iter().for_each(|n| out += &format!("Note: {n}\n"));
        }
        let file = paths::home().join(format!("check-{}.png", std::process::id()));
        let made = images::make(
            catalog,
            store,
            &found.profile,
            &choice.pick,
            "a red fox sitting in a snowy forest".into(),
            &file,
            5,
            way != Way::Vulkan,
            &mut |_, _, _| true,
        );
        let bytes = fs::read(&file);
        let _ = fs::remove_file(&file);
        let made = made.map_err(|e| format!("{out}{e}"))?;
        if let Some(trouble) = made.trouble {
            return Err(format!("{out}{trouble}"));
        }
        if number == 1 {
            let _ = writeln!(out, "Engine: {} {}", made.engine.name, made.engine.version);
        }
        let took = made.times;
        let bytes = bytes.map_err(|e| format!("{out}the picture could not be read: {e}"))?;
        let _ = writeln!(
            out,
            "Picture {number}: {:.1} s (loading {:.1}, drawing {:.1}, finishing {:.1})",
            took.total().as_secs_f64(),
            took.loading.as_secs_f64(),
            took.drawing.as_secs_f64(),
            took.finishing.as_secs_f64()
        );
        match &first {
            None => {
                // The one from the best engine is kept.
                if way == Way::Best || !keep.exists() {
                    fs::write(keep, &bytes).map_err(|e| format!("{out}{}: {e}", keep.display()))?;
                }
                first = Some(bytes);
            }
            // The same seed has to give the same picture. This once gave away damaged ones.
            Some(f) if *f != bytes => {
                return Err(format!("{out}The two pictures differ, although the seed is the same."));
            }
            Some(_) => out += "Both pictures are identical, as they should be.\n",
        }
    }
    Ok(Some(out))
}

fn home_dir() -> String {
    std::env::home_dir().map(|h| h.display().to_string()).unwrap_or_default()
}

/// Engine messages hold paths, and those hold the user's name, also outside the home folder.
fn scrub(text: &str, home: &str) -> String {
    let text = without(text, home, "~");
    let name = home.rsplit(['/', '\\']).next().unwrap_or_default();
    if name.is_empty() {
        return text;
    }
    let mut out = String::new();
    let mut rest = text.as_str();
    // Only as a part of a path, because a name can also be an ordinary word.
    while let Some(at) = rest.find(['/', '\\']) {
        let after = &rest[at + 1..];
        out += &rest[..=at];
        rest = match after_name(after, name) {
            Some(rest) => {
                out += "(name)";
                rest
            }
            None => after,
        };
    }
    out + rest
}

/// What follows the name at the start of a text. Programs that do not use Unicode damage accents and
/// other letters, so any such letters or question marks count as the ones in the name.
fn after_name<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = text;
    let mut name = name.chars().peekable();
    while let Some(c) = name.next() {
        if c.is_ascii() {
            rest = rest.strip_prefix(|t: char| t.eq_ignore_ascii_case(&c))?;
        } else {
            while name.next_if(|c| !c.is_ascii()).is_some() {}
            let after = rest.trim_start_matches(|t: char| !t.is_ascii() || t == '?');
            if after.len() == rest.len() {
                return None;
            }
            rest = after;
        }
    }
    (!rest.starts_with(char::is_alphanumeric)).then_some(rest)
}

/// Puts something else in the place of a folder, however its path is written.
fn without(text: &str, folder: &str, instead: &str) -> String {
    if folder.len() < 4 {
        return text.into();
    }
    let forms = [folder.replace('\\', "\\\\"), folder.replace('\\', "/"), folder.to_string()];
    forms.iter().fold(text.to_string(), |text, form| {
        // Windows does not care about upper and lower case in paths. Only ASCII letters are folded,
        // so positions stay the same.
        let (lower, form) = (text.to_ascii_lowercase(), form.to_ascii_lowercase());
        let mut out = String::new();
        let mut from = 0;
        for (at, _) in lower.match_indices(&form) {
            out += &text[from..at];
            out += instead;
            from = at + form.len();
        }
        out + &text[from..]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_does_not_hold_the_users_name() {
        let home = r"C:\Users\Jane Doe";
        let text = r#"loading C:\Users\Jane Doe\a.gguf, c:/users/jane doe/b, {"p": "C:\\Users\\Jane Doe\\c"}, é C:\USERS\JANE DOE"#;
        assert_eq!(scrub(text, home), r#"loading ~\a.gguf, ~/b, {"p": "~\\c"}, é ~"#);
        assert_eq!(scrub("/ is not a home", "/"), "/ is not a home");
    }

    #[test]
    fn nonsense_is_told_from_an_answer() {
        assert!(saw_the_picture("A red circle, a blue square and a green triangle. Invoice 4827."));
        assert!(!saw_the_picture("!!!!!!!!!!"));
        assert!(!saw_the_picture("I see a red car."));
    }

    #[test]
    fn a_problem_is_written_down_and_counted() {
        let file = std::env::temp_dir().join(format!("backbone-check-{}.txt", std::process::id()));
        let mut r = Report { file: file.clone(), text: String::new(), problems: 0 };
        r.step("One", Ok("fine".into())).unwrap();
        r.step("Two", Err("broken".into())).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        fs::remove_file(file).unwrap();
        assert_eq!(r.problems, 1);
        assert!(text.contains("== Two ==\nResult: PROBLEM\nbroken") && text.contains("Result: worked\nfine"));
    }

    #[test]
    fn a_name_in_another_folder_is_removed_too() {
        let home = r"C:\Users\Jane Doe";
        // LOCALAPPDATA or BACKBONE_HOME on another drive.
        let moved = r"failed to open D:\Profiles\Jane Doe\AppData\Local\Backbone\models\a.gguf";
        assert!(!scrub(moved, home).contains("Jane Doe"), "{}", scrub(moved, home));
    }

    /// Programs that do not use Unicode write the name in the system's own character set.
    #[test]
    fn a_name_with_accents_is_removed_too() {
        let log = String::from_utf8_lossy(b"loading C:\\Users\\Jos\xe9 Doe\\a.gguf").into_owned();
        assert!(!scrub(&log, "C:\\Users\\Jos\u{e9} Doe").contains("Doe"), "{log}");
        assert_eq!(scrub("D:/????/x", "C:\\Users\\\u{92e}\u{902}\u{926}\u{93e}\u{930}"), "D:/(name)/x");
    }

    #[test]
    fn a_name_that_is_also_a_word_does_not_spoil_the_report() {
        let home = "/home/model";
        assert_eq!(scrub("the model is in /data/models/a", home), "the model is in /data/models/a");
        assert_eq!(scrub("/mnt/Model/a and /mnt/model", home), "/mnt/(name)/a and /mnt/(name)");
        assert_eq!(without("in D:\\Work\\models", "D:\\Work", "(there)"), "in (there)\\models");
    }

    #[test]
    fn a_picture_that_is_already_there_is_not_written_over() {
        let dir = std::env::temp_dir().join(format!("backbone-review-photo-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("photo.png"), "mine").unwrap();
        let refused = |output: &str| {
            let output = dir.join(output);
            let options = Check { recommended: false, also_possible: false, model: None, yes: false, output };
            check(&crate::catalog(), options).unwrap_err()
        };
        let (beside, same) = (refused("photo.txt"), refused("other.png"));
        let _ = fs::remove_dir_all(&dir);
        assert!(beside.contains("photo.png already exists"), "{beside}");
        assert!(same.contains("Choose another ending"), "{same}");
    }
}
