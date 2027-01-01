mod agent;
mod check;
mod doctor;
mod downloads;
mod engine;
mod files;
mod guard;
mod images;
mod incoming;
mod install;
mod models;
mod paths;
mod peak;
mod progress;
mod questions;
mod recommend;
mod run;
mod serve;
mod start;
mod trust;
mod tune;
mod window;

use backbone_planner::{Options, plan, plan_now};
use backbone_schemas::{Ability, Catalog, Document, Measurement, Pick, Plan, Profile};
use backbone_store::Store;
use clap::{Parser, Subcommand};
use std::{path::PathBuf, process::ExitCode};

/// Finds the best local AI models for this computer and runs them.
#[derive(Parser)]
#[command(name = "backbone", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Get the recommended models and open the page for chat and pictures. Start here
    Start(start::Start),
    /// Recommend a text, a vision and an image model (the default)
    Plan(PlanArgs),
    /// Download a model: `text`, `vision`, `image` or `all` for the recommended ones, or a name
    Pull {
        /// For example `text`, `qwen3.5-4b` or `qwen3.5-4b:q6_k`
        model: String,
    },
    /// Run a downloaded model
    Run {
        #[command(subcommand)]
        what: run::Run,
    },
    /// Make and use agents: a model with your instructions that can read one folder
    Agent {
        #[command(subcommand)]
        command: agent::Command,
    },
    /// Answer other programs on this computer, in the form of the OpenAI API
    Serve(serve::Serve),
    /// Measure which settings run a downloaded language model fastest here, and keep them
    Tune {
        /// A downloaded model, for example `qwen3.5-4b`. Without it, the one `backbone run text` uses.
        model: Option<String>,
    },
    /// List the models in the catalog and which are downloaded
    List,
    /// Add this program to the menu of the system, for you alone. Asks for no administrator
    Install,
    /// Remove what `install` added. Asks before it deletes models
    Uninstall(install::Uninstall),
    /// Try everything once and write a report, for testers. Nothing is sent
    Check(check::Check),
    /// Show what Backbone found on this computer, and what each source said
    Doctor {
        /// Print the hardware profile as JSON. It holds no user name, computer name, serial number or path.
        #[arg(long)]
        json: bool,
        /// Write the hardware profile to a file, for a bug report or `backbone plan --profile`
        #[arg(long, value_name = "FILE")]
        save: Option<PathBuf>,
    },
}

#[derive(clap::Args, Default)]
struct PlanArgs {
    /// Plan for a saved hardware profile instead of this computer
    #[arg(long, value_name = "FILE")]
    profile: Option<PathBuf>,
    /// Only suggest models that can stay loaded at the same time
    #[arg(long)]
    keep_both_loaded: bool,
    /// Tokens of text that the language model has to hold, for example 65536
    #[arg(long, value_name = "TOKENS", value_parser = models::context_range())]
    context: Option<u32>,
    /// Print the plan as JSON
    #[arg(long)]
    json: bool,
}

fn main() -> ExitCode {
    // Must run before anything else: detection starts this program again as a helper.
    backbone_probe::init();
    backbone_engines::no_message_boxes();
    end_with_the_reader();
    let mut cli = Cli::parse();
    let own_window = window::own();
    if own_window && cli.command.is_none() {
        match window::welcome() {
            Ok(true) => cli.command = Some(Command::Start(start::Start::in_window())),
            Ok(false) => return ExitCode::SUCCESS,
            Err(message) => return failed(&message, true),
        }
    }
    let (wait, wait_after_success) = match &mut cli.command {
        Some(Command::Start(options)) => {
            options.window |= own_window;
            (options.window, false)
        }
        Some(Command::Install) => (own_window, true),
        Some(Command::Uninstall(options)) => (own_window && options.asks(), true),
        _ => (false, false),
    };
    match run(cli) {
        Ok(()) => {
            if wait && wait_after_success {
                window::wait();
            }
            ExitCode::SUCCESS
        }
        Err(message) => failed(&message, wait),
    }
}

/// `backbone list | head` closes the pipe early, and Rust reports that as a crash. A full drive under
/// `backbone list > file` still is one.
fn end_with_the_reader() {
    let codes: &[&str] =
        if cfg!(windows) { &["(os error 232)", "(os error 109)"] } else { &["(os error 32)"] };
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let text = info.payload_as_str().unwrap_or_default();
        if text.starts_with("failed printing to stdout") && codes.iter().any(|c| text.ends_with(c)) {
            std::process::exit(0);
        }
        usual(info);
    }));
}

fn failed(message: &str, wait: bool) -> ExitCode {
    eprintln!("backbone: {message}");
    if wait {
        window::wait();
    }
    ExitCode::FAILURE
}

fn run(cli: Cli) -> Result<(), String> {
    match cli.command.unwrap_or(Command::Plan(PlanArgs::default())) {
        Command::Start(options) => start::start(catalog(), options),
        Command::Plan(args) => show_plan(args),
        Command::Pull { model } => models::pull(&catalog(), &model),
        Command::Run { what } => run::run(&catalog(), what),
        Command::Agent { command } => agent::agent(&catalog(), command),
        Command::Serve(options) => serve::serve(catalog(), options),
        Command::Tune { model } => tune::tune_model(&catalog(), model.as_deref()),
        Command::Install => install::install().map(drop),
        Command::Uninstall(options) => install::uninstall(&options),
        Command::Check(options) => check::check(&catalog(), options),
        Command::List => models::list(&catalog()),
        Command::Doctor { json, save } => {
            let models = paths::models();
            let found = backbone_probe::detect(&models);
            if let Some(file) = &save {
                std::fs::write(file, found.profile.to_json() + "\n")
                    .map_err(|e| format!("could not write {}: {e}", file.display()))?;
            }
            if json {
                println!("{}", found.profile.to_json());
            } else {
                print!("{}", doctor::report(&found.profile, &found.live, &paths::display(&models)));
            }
            if let Some(file) = &save {
                eprintln!("Profile saved to {}", file.display());
            }
            Ok(())
        }
    }
}

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../../../catalog/catalog.json")).expect("the built-in catalog is tested")
}

/// The plan for this computer, with the speeds measured on it.
fn live_plan(catalog: &Catalog, keep_both_loaded: bool) -> (Plan, Plan, Profile) {
    let store = Store::new(paths::models());
    let found = backbone_probe::detect(store.dir());
    let (profile, live) = (found.profile, found.live);
    let options = Options { keep_both_loaded, ..models::drive(&store, catalog, &profile, &live) };
    let mut best = plan(&profile, catalog, &options);
    for pick in &mut best.picks {
        pick.measured = measured(catalog, &profile, pick);
    }
    let mut now = plan_now(&profile, &live, catalog, &options);
    run::mark_blocked(&mut best, &profile.os);
    run::mark_blocked(&mut now, &profile.os);
    (best, now, profile)
}

/// The speed of a pick as it was measured on this computer.
fn measured(catalog: &Catalog, profile: &Profile, pick: &Pick) -> Option<Measurement> {
    if pick.ability == Ability::Image {
        return images::measured(catalog, profile, pick);
    }
    let engine = engine::on(profile, pick.ability, &pick.placement);
    tune::record(profile, &pick.placement, pick, engine).map(|r| tune::measurement(&r, engine))
}

fn show_plan(args: PlanArgs) -> Result<(), String> {
    let catalog = catalog();
    models::set_context(args.context);
    let (best, now, profile) = match &args.profile {
        Some(file) => {
            let text =
                files::read_text(file).map_err(|e| format!("could not read {}: {e}", file.display()))?;
            let profile = Profile::from_json(&text).map_err(|e| format!("{}: {e}", file.display()))?;
            let options = Options {
                keep_both_loaded: args.keep_both_loaded,
                context: args.context,
                ..Default::default()
            };
            let mut best = plan(&profile, &catalog, &options);
            run::mark_blocked(&mut best, &profile.os);
            (best, None, profile)
        }
        None => {
            let (best, now, profile) = live_plan(&catalog, args.keep_both_loaded);
            (best, Some(now), profile)
        }
    };
    if args.json {
        println!("{}", best.to_json());
        return Ok(());
    }
    print!("{}", recommend::report(&profile, &catalog, &best, now.as_ref()));
    Ok(())
}
