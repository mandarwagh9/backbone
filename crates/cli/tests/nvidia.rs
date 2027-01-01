//! A rehearsal with an NVIDIA card that is not there: `nvidia-smi` and the engines are stand-ins.
//! It shows that the parts fit together, and nothing about a real card.
#![cfg(not(target_os = "macos"))]

use backbone_engines::{Release, diffusion, llama};
use backbone_schemas::{Catalog, Document};
use backbone_store::Store;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::OnceLock,
};

const CARD: &str = "NVIDIA GeForce RTX 4090";

fn stand_in() -> PathBuf {
    // Cargo builds examples by itself only when all tests run.
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        let mut c = Command::new(env!("CARGO"));
        c.args(["build", "-q", "-p", "backbone-cli", "--example", "stand_in_engine"]);
        assert!(c.status().unwrap().success());
    });
    let debug = Path::new(env!("CARGO_BIN_EXE_backbone")).parent().unwrap();
    debug.join("examples").join(format!("stand_in_engine{}", env::consts::EXE_SUFFIX))
}

struct Rehearsal {
    dir: PathBuf,
}

impl Rehearsal {
    /// `engines` are the ones that are installed. Nothing may be downloaded.
    fn new(name: &str, engines: &[&Release]) -> Rehearsal {
        let dir = env::temp_dir().join(format!("backbone-nvidia-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let program = |folder: PathBuf, name: &str| {
            fs::create_dir_all(&folder).unwrap();
            fs::copy(stand_in(), folder.join(format!("{name}{}", env::consts::EXE_SUFFIX))).unwrap();
        };
        program(dir.join("bin"), "nvidia-smi");
        for r in engines {
            program(dir.join("home/engines").join(format!("{}-{}", r.name, r.version)), r.program);
        }
        let catalog = Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap();
        let store = Store::new(dir.join("home/models"));
        for (model, variant) in [("qwen3.5-0.8b", "q4_k_m"), ("sdxs-512", "q8_0")] {
            for f in &catalog.model(model).unwrap().variant(variant).unwrap().files {
                let path = store.path(f);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                let file = fs::File::create(&path).unwrap();
                if cfg!(windows) {
                    let _ = Command::new("fsutil").args(["sparse", "setflag"]).arg(&path).output();
                }
                file.set_len(f.bytes).unwrap();
            }
        }
        Rehearsal { dir }
    }

    fn run(&self, args: &[&str], engine_sees: Option<&str>) -> Output {
        let device = engine_sees.map(|card| ("STAND_IN_DEVICE", card));
        self.run_with(args, device.as_slice())
    }

    fn run_with(&self, args: &[&str], variables: &[(&str, &str)]) -> Output {
        let old = env::var_os("PATH").unwrap_or_default();
        let paths = [self.dir.join("bin")].into_iter().chain(env::split_paths(&old));
        let mut c = Command::new(env!("CARGO_BIN_EXE_backbone"));
        c.args(args)
            .env("PATH", env::join_paths(paths).unwrap())
            .env("BACKBONE_HOME", self.dir.join("home"))
            .env("STAND_IN_LOG", self.dir.join("events.txt"))
            .env_remove("BACKBONE_NO_CUDA")
            .envs(variables.iter().copied())
            .stdin(Stdio::null());
        c.output().unwrap()
    }

    fn events(&self) -> String {
        fs::read_to_string(self.dir.join("events.txt")).unwrap_or_default()
    }
}

impl Drop for Rehearsal {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn a_card_is_found_labelled_and_given_the_cuda_engine() {
    let r = Rehearsal::new("works", &[&llama::CUDA13, &diffusion::RELEASE, &diffusion::CUDA12]);
    let doctor = text(&r.run(&["doctor"], None));
    assert!(doctor.contains(CARD) && doctor.contains("driver 620.10, chip generation 8.9"), "{doctor}");
    assert!(doctor.contains("run on two NVIDIA cards so far"), "{doctor}");
    let plan = text(&r.run(&["plan"], None));
    assert!(plan.contains("experimental") && plan.contains("run on two NVIDIA cards so far"), "{plan}");

    let answer = text(&r.run(&["run", "text", "hi"], Some(CARD)));
    assert!(answer.contains("hello"), "{answer}");
    assert!(r.events().contains("started on CUDA0"), "{}\n{answer}", r.events());

    let picture = r.dir.join("fox.png");
    let made = text(&r.run(&["run", "image", "a fox", "--output", picture.to_str().unwrap()], Some(CARD)));
    assert!(picture.is_file(), "{made}");
    // Only Windows has a CUDA engine for pictures.
    let place = if cfg!(all(windows, target_arch = "x86_64")) { "image on CUDA0" } else { "image on cpu" };
    assert!(r.events().contains(place), "{}\n{made}", r.events());
}

/// The real CUDA engine for pictures does not start when a part of the driver is missing.
#[test]
fn an_engine_that_does_not_start_is_replaced_by_the_other_one() {
    let r = Rehearsal::new("broken", &[&llama::CUDA13, &llama::RELEASE]);
    let answer = text(&r.run_with(&["run", "text", "hi"], &[("STAND_IN_BROKEN", "1")]));
    assert!(answer.contains("hello"), "{answer}");
    assert!(answer.contains("could not start") && answer.contains("The other engine is used"), "{answer}");
    assert!(answer.contains("runs on the CPU") && r.events().contains("started on none"), "{answer}");
}

/// The driver answers, and CUDA does not work, for example because a part of it is missing.
#[test]
fn an_engine_that_does_not_see_the_card_leaves_the_model_to_the_processor() {
    let r = Rehearsal::new("blind", &[&llama::CUDA13]);
    let answer = text(&r.run(&["run", "text", "hi"], None));
    assert!(answer.contains("hello") && answer.contains("runs on the CPU"), "{answer}");
    assert!(r.events().contains("started on none"), "{}", r.events());
}

/// The engine starts, says that all is well and writes one sign over and over on the card.
#[test]
fn a_card_that_gives_nonsense_is_replaced_by_the_processor() {
    let r = Rehearsal::new("garbled", &[&llama::CUDA13, &llama::RELEASE]);
    let variables = [("STAND_IN_DEVICE", CARD), ("STAND_IN_GARBLED", "CUDA0")];
    let answer = text(&r.run_with(&["run", "text", "hi"], &variables));
    assert!(answer.contains("hello") && answer.contains("Trying it on the CPU"), "{answer}");
    let events = r.events();
    assert!(events.contains("started on CUDA0") && events.contains("started on none"), "{events}");
}
