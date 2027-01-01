//! `backbone start`: from nothing to a page in the browser with one command.

use crate::{doctor::gib, engine, live_plan, models, paths, recommend, run, serve, tune};
use backbone_engines::Release;
use backbone_schemas::*;
use backbone_store::Store;
use std::{
    io::{IsTerminal, Read, Write, stderr, stdin},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    process::{Command, Stdio},
    time::Duration,
};

/// The smallest models, for a first try or a slow connection.
pub const SMALL: [&str; 2] = ["qwen3.5-0.8b:q4_k_m", "sdxs-512:q8_0"];

#[derive(clap::Args)]
pub struct Start {
    /// Download the recommended models without asking
    #[arg(long)]
    yes: bool,
    /// Use the two smallest models, for a first try
    #[arg(long)]
    small: bool,
    /// Measure first which settings are fastest here. Takes some minutes
    #[arg(long)]
    tune: bool,
    /// Do not open the page in the browser
    #[arg(long)]
    no_browser: bool,
    /// The window belongs to Backbone alone, as when it is started from a menu
    #[arg(long, hide = true)]
    pub window: bool,
    #[command(flatten)]
    serve: serve::Serve,
}

impl Start {
    /// `backbone start` without further words, in a window of its own.
    pub fn in_window() -> Start {
        #[derive(clap::Parser)]
        struct Alone {
            #[command(flatten)]
            start: Start,
        }
        let Alone { start } = clap::Parser::parse_from(["backbone", "--window"]);
        start
    }
}

#[derive(Debug, PartialEq)]
enum Answer {
    Recommended,
    /// The best that start with the memory that is free now.
    Now,
    Small,
    Stop,
}

pub fn start(catalog: Catalog, options: Start) -> Result<(), String> {
    options.serve.settle();
    let page = options.serve.page();
    if answers(options.serve.port()) {
        eprintln!("Backbone is already running. Its page is {page}");
        if !options.no_browser {
            open(&page);
        }
        return Ok(());
    }
    // Before gigabytes are downloaded.
    options.serve.check()?;

    eprintln!("Looking at this computer ...\n");
    let store = Store::new(paths::models());
    let (best, now, profile) = live_plan(&catalog, false);
    let able = |a: Ability| run::engine_for(a).runs_on(&profile.os).is_ok();
    let recommended = names(&best, able);
    let starts_now = starting_now(&best, &now, able);
    let mut small = SMALL.map(String::from).to_vec();
    small.retain(|n| models::by_name(&catalog, n).is_ok_and(|(m, _)| m.abilities.iter().any(|a| able(*a))));
    // One engine for text and questions about pictures, one that makes pictures.
    let engines = |names: &[String]| -> Result<Vec<&'static Release>, String> {
        let mut out: Vec<&'static Release> = Vec::new();
        for n in names {
            let (model, variant) = models::by_name(&catalog, n)?;
            let engine = engine::for_model(&profile, &catalog, model, variant);
            if !out.iter().any(|e| (e.name, e.version) == (engine.name, engine.version)) {
                out.push(engine);
            }
        }
        Ok(out)
    };
    let to_go = |names: &[String]| -> Result<u64, String> {
        let engines: u64 = engines(names)?.iter().map(|e| e.missing_bytes(&paths::engines())).sum();
        names
            .iter()
            .try_fold(engines, |sum, n| Ok(sum + store.missing_bytes(models::by_name(&catalog, n)?.1)))
    };
    let (all, least) = (to_go(&recommended)?, to_go(&small)?);
    eprint!("{}", recommend::short(&profile, &catalog, &best));
    eprint!("{}", recommend::too_little_now(&profile.os, &catalog, &best, &now));

    if small.is_empty() {
        return Err("none of the engines runs on this system".into());
    }

    let answer = match () {
        () if options.small => Answer::Small,
        () if all == 0 || options.yes => Answer::Recommended,
        () => {
            eprintln!("\nDownload: {}, kept in {}", gib(all), paths::display(store.dir()));
            let less = starts_now.as_ref().filter(|n| **n != small);
            if let Some(names) = less {
                eprintln!("Those that start with the memory that is free now: {}", gib(to_go(names)?));
            }
            if least < all {
                eprintln!("Smaller models for a first try, with weaker answers: {}", gib(least));
            }
            ask(less.is_some(), least < all)?
        }
    };
    let chosen = match answer {
        Answer::Recommended => recommended,
        Answer::Now => starts_now.expect("only offered when there are some"),
        Answer::Small => small,
        Answer::Stop => return Err("stopped. Nothing was downloaded".into()),
    };
    // First, because without them the models are of no use.
    for engine in engines(&chosen)? {
        run::engine(engine)?;
    }
    for name in chosen.iter().filter(|n| models::by_name(&catalog, n).is_ok_and(|(_, v)| !store.has(v))) {
        eprintln!();
        models::pull(&catalog, name)?;
    }
    if options.tune {
        println!();
        // Without its result everything still works.
        if let Err(e) = tune::tune_model(&catalog, Some(&chosen[0])) {
            eprintln!("The settings could not be measured: {e}");
        }
    }
    eprintln!();
    serve::serve_and(catalog, options.serve, || {
        if options.window {
            eprintln!("\nKeep this window open while you use Backbone. Closing it stops Backbone.");
        }
        if !options.no_browser {
            open(&page);
        }
    })
}

/// The files to download, each once, the text model first.
fn names(plan: &Plan, able: impl Fn(Ability) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for pick in plan.picks.iter().filter(|p| able(p.ability)) {
        let name = format!("{}:{}", pick.model_id, pick.variant_id);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// What to download to begin at once, when a recommended model needs more memory than is free now.
/// `None` when all of them start, and when nothing that writes text would.
fn starting_now(best: &Plan, now: &Plan, able: impl Fn(Ability) -> bool) -> Option<Vec<String>> {
    let fits = |a: Ability| now.pick(a).is_some_and(|p| p.fits);
    let mut less = now.clone();
    less.picks.retain(|p| p.fits);
    let less = names(&less, &able);
    (fits(Ability::Text) && less != names(best, able)).then_some(less)
}

fn ask(offer_now: bool, offer_small: bool) -> Result<Answer, String> {
    if !stdin().is_terminal() {
        return Err("there is nobody to ask. Run it again with --yes or --small".into());
    }
    let now = if offer_now { ", f for those that fit now" } else { "" };
    let small = if offer_small { ", s for the smaller models" } else { "" };
    loop {
        let question = format!("\nStart? Press Enter to download{now}{small}, n to stop: ");
        let Some(line) = line(&question) else {
            return Ok(Answer::Stop);
        };
        if let Some(answer) = understand(&line, offer_now, offer_small) {
            return Ok(answer);
        }
    }
}

/// One line from the person, or `None` when nobody is there.
pub fn line(question: &str) -> Option<String> {
    eprint!("{question}");
    let _ = stderr().flush();
    let mut line = String::new();
    stdin().read_line(&mut line).is_ok_and(|bytes| bytes > 0).then_some(line)
}

/// Only a clear yes counts.
pub fn yes(question: &str) -> bool {
    stdin().is_terminal()
        && line(question).is_some_and(|l| ["y", "yes"].contains(&l.trim().to_lowercase().as_str()))
}

/// Whether a Backbone answers on the usual port.
pub fn runs() -> bool {
    answers(serve::PORT)
}

fn understand(line: &str, offer_now: bool, offer_small: bool) -> Option<Answer> {
    match line.trim().to_lowercase().as_str() {
        "" | "y" | "yes" => Some(Answer::Recommended),
        "f" if offer_now => Some(Answer::Now),
        "s" | "small" if offer_small => Some(Answer::Small),
        "n" | "no" | "q" => Some(Answer::Stop),
        _ => None,
    }
}

/// Whether a Backbone listens there already.
fn answers(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let limit = Duration::from_secs(2);
    let ask = || -> std::io::Result<String> {
        let mut s = TcpStream::connect_timeout(&address, limit)?;
        s.set_read_timeout(Some(limit))?;
        write!(s, "GET /backbone/status HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n")?;
        let mut text = String::new();
        s.take(1 << 16).read_to_string(&mut text)?;
        Ok(text)
    };
    // Another program on this port knows nothing of this path or of chats. A Backbone with a key says
    // only its name.
    ask().is_ok_and(|a| {
        (a.starts_with("HTTP/1.1 200") && a.contains("\"chats\""))
            || (a.starts_with("HTTP/1.1 401") && a.contains(serve::CHALLENGE))
    })
}

/// Shows a page in the person's own browser. The address was printed, so a failure is no problem.
fn open(url: &str) {
    let (program, first): (&str, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    let quiet = Stdio::null;
    let _ = Command::new(program).args(first).arg(url).stdin(quiet()).stdout(quiet()).stderr(quiet()).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_means_yes_and_unclear_words_are_asked_again() {
        assert_eq!(understand("\r\n", true, true), Some(Answer::Recommended));
        assert_eq!(understand(" Y\n", true, true), Some(Answer::Recommended));
        assert_eq!(understand("s\n", false, true), Some(Answer::Small));
        assert_eq!(understand("s\n", true, false), None);
        assert_eq!(understand("f\n", true, false), Some(Answer::Now));
        assert_eq!(understand("f\n", false, true), None);
        assert_eq!(understand("No\n", true, true), Some(Answer::Stop));
        assert_eq!(understand("what?\n", true, true), None);
    }

    /// With many programs open on the reference laptop.
    #[test]
    fn a_model_that_would_not_start_is_told_before_the_download() {
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let (profile, catalog) = (Profile::from_json(laptop).unwrap(), crate::catalog());
        let best = backbone_planner::plan(&profile, &catalog, &Default::default());
        let with_free = |gib: u64| {
            let live = LiveState { ram_available_bytes: gib << 30, ..Default::default() };
            let now = backbone_planner::plan_now(&profile, &live, &catalog, &Default::default());
            let text = recommend::too_little_now(&profile.os, &catalog, &best, &now);
            (starting_now(&best, &now, |_| true), text.split_whitespace().collect::<Vec<_>>().join(" "))
        };
        assert_eq!(with_free(14), (None, String::new()));
        let (names, text) = with_free(4);
        assert_eq!(names.unwrap()[0], "qwen3.5-2b:q4_k_m");
        assert!(text.contains("Right now only 3.25 GiB is free"), "{text}");
        assert!(text.contains("(q4_k_m) would start now.") && !text.contains("backbone pull"), "{text}");
        let (names, text) = with_free(1);
        assert!(names.is_none() && text.contains("No model is small enough to start now."), "{text}");
    }

    #[test]
    fn the_small_models_exist_and_cover_all_kinds_of_work() {
        let catalog = crate::catalog();
        let small = SMALL.map(|n| models::by_name(&catalog, n).unwrap().0);
        assert!(Ability::ALL.iter().all(|a| small.iter().any(|m| m.abilities.contains(a))));
    }

    #[test]
    fn a_model_for_two_kinds_of_work_is_downloaded_once() {
        let laptop = include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json");
        let profile = Profile::from_json(laptop).unwrap();
        let plan = backbone_planner::plan(&profile, &crate::catalog(), &Default::default());
        assert_eq!(names(&plan, |_| true), ["qwen3.5-4b:q4_k_m", "flux.2-klein-4b:q4_k_m"]);
        // As on a Mac that is too old for the engine for pictures.
        assert_eq!(names(&plan, |a| a != Ability::Image), ["qwen3.5-4b:q4_k_m"]);
    }

    #[test]
    fn another_program_on_the_port_is_not_taken_for_backbone() {
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = other.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = other.accept().unwrap();
            let _ = s.read(&mut [0; 1024]);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nhello");
        });
        assert!(!answers(port));
        assert!(!answers(1));
    }
}
