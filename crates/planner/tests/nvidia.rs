//! Which engine NVIDIA cards get. All of it is worked out from documentation, none on a real card.

use backbone_planner::{Api, NEW_ON_NVIDIA, Options, api, nvidia_notes, plan};
use backbone_schemas::*;
use std::{fs, path::PathBuf};

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap()
}

fn profile(name: &str) -> Profile {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/profiles")
        .join(name)
        .with_extension("json");
    Profile::from_json(&fs::read_to_string(file).unwrap()).unwrap()
}

/// One card on Linux or Windows.
fn card(windows: bool, driver: &str, generation: &str, vulkan: bool) -> Profile {
    let mut p = profile("sim-gpu-24gb");
    p.os.family = if windows { OsFamily::Windows } else { OsFamily::Linux };
    let d = &mut p.devices[0];
    d.cuda = Some(Cuda { driver: driver.into(), generation: generation.into(), bus: "0000:01:00.0".into() });
    d.apis = if vulkan { vec!["vulkan".into(), "cuda".into()] } else { vec!["cuda".into()] };
    p
}

#[test]
fn each_card_and_driver_gets_an_engine_that_fits() {
    for (windows, driver, generation, text, image) in [
        // RTX 4090 and RTX 3090: finished code in both engines.
        (true, "581.29", "8.9", Api::Cuda13, Api::Cuda12),
        (true, "560.94", "8.6", Api::Cuda12, Api::Cuda12),
        (true, "527.56", "8.6", Api::Vulkan, Api::Vulkan),
        (false, "580.95.05", "8.9", Api::Cuda13, Api::Vulkan),
        (false, "535.183.01", "8.6", Api::Cuda12, Api::Vulkan),
        // RTX 2080, A100 and H100: the driver finishes the code, which needs a newer one.
        (false, "620.10", "7.5", Api::Cuda13, Api::Vulkan),
        (false, "580.95.05", "8.0", Api::Cuda12, Api::Vulkan),
        (false, "570.26", "9.0", Api::Cuda12, Api::Vulkan),
        (false, "550.54.14", "9.0", Api::Vulkan, Api::Vulkan),
        (true, "551.61", "7.5", Api::Cuda12, Api::Cuda12),
        // GTX 1080, which CUDA 13 no longer supports.
        (true, "576.80", "6.1", Api::Cuda12, Api::Cuda12),
        // GTX 980: no code for pictures.
        (true, "576.80", "5.2", Api::Cuda12, Api::Vulkan),
        // Blackwell.
        (false, "580.95.05", "12.0", Api::Cuda13, Api::Vulkan),
        (false, "570.133.20", "12.0", Api::Cuda12, Api::Vulkan),
        // Nonsense from the driver.
        (true, "[N/A]", "8.9", Api::Vulkan, Api::Vulkan),
        (true, "581.29", "?", Api::Vulkan, Api::Vulkan),
    ] {
        let p = card(windows, driver, generation, true);
        let found = (api(&p, Ability::Text), api(&p, Ability::Image));
        assert_eq!(found, (text, image), "{driver} {generation}");
        assert_eq!(api(&p, Ability::Vision), text);
    }
    let mut arm = card(true, "581.29", "8.9", true);
    arm.os.arch = "aarch64".into();
    assert_eq!((api(&arm, Ability::Text), api(&arm, Ability::Image)), (Api::Cuda13, Api::Vulkan));
}

/// Many servers run Ubuntu 22.04, and the CUDA engines for Linux need 24.04.
#[test]
fn an_older_linux_uses_vulkan_or_says_what_it_needs() {
    for (vulkan, glibc, expected) in [(true, "2.35", Api::Vulkan), (true, "2.39", Api::Cuda13)] {
        let mut p = card(false, "580.95.05", "8.9", vulkan);
        p.os.glibc = Some(glibc.into());
        assert_eq!(api(&p, Ability::Text), expected);
    }
    let mut p = card(false, "580.95.05", "8.9", false);
    p.os.glibc = Some("2.35".into());
    let notes = nvidia_notes(&p).join(" ");
    assert!(notes.contains("glibc 2.38 as in Ubuntu 24.04"), "{notes}");
    p.os.glibc = Some("2.39".into());
    assert!(!nvidia_notes(&p).join(" ").contains("glibc"));
}

#[test]
fn a_computer_without_nvidia_cards_uses_vulkan() {
    for name in ["laptop-core-ultra-5-125h", "sim-shared-128gb", "sim-mac-m4-16gb", "sim-cpu-only-16gb"] {
        let p = profile(name);
        assert_eq!((api(&p, Ability::Text), api(&p, Ability::Image)), (Api::Vulkan, Api::Vulkan), "{name}");
        assert!(nvidia_notes(&p).is_empty(), "{name}");
    }
}

/// Servers, containers and WSL often have no Vulkan.
#[test]
fn a_card_without_vulkan_runs_text_and_leaves_pictures_to_the_processor() {
    let p = card(false, "580.95.05", "8.9", false);
    let plan = plan(&p, &catalog(), &Options::default());
    let pick = |a| plan.pick(a).unwrap();
    let gpu = Placement::Gpu { devices: vec!["gpu0".into()] };
    assert_eq!((&pick(Ability::Text).placement, &pick(Ability::Vision).placement), (&gpu, &gpu));
    let image = pick(Ability::Image);
    assert!(image.placement == Placement::Cpu && image.fits, "{image:?}");
    assert_eq!(plan.residency, Residency::Together);
    assert!(pick(Ability::Text).experimental && !image.experimental);
    assert!(image.reason.contains("for the processor"), "{}", image.reason);
    assert!(plan.notes.iter().any(|n| n == NEW_ON_NVIDIA));
    assert!(plan.notes.iter().any(|n| n.starts_with("Pictures cannot use")), "{:?}", plan.notes);
    // On Windows there is a CUDA engine for pictures.
    let windows = card(true, "581.29", "8.9", false);
    let picture = backbone_planner::plan(&windows, &catalog(), &Options::default());
    assert_eq!(picture.pick(Ability::Image).unwrap().placement, gpu);
}

#[test]
fn an_old_driver_is_named_with_the_one_that_is_needed() {
    let note = |windows, driver, generation| {
        let p = card(windows, driver, generation, false);
        let plan = plan(&p, &catalog(), &Options::default());
        assert_eq!(plan.pick(Ability::Text).unwrap().placement, Placement::Cpu);
        let notes: Vec<_> = plan.notes.into_iter().filter(|n| n.contains(&p.devices[0].name)).collect();
        assert_eq!(notes.len(), 1, "{notes:?}");
        notes[0].clone()
    };
    let old = note(false, "515.105.01", "8.6");
    assert!(old.contains("driver 515.105.01 is too old") && old.contains("from 526 on"), "{old}");
    assert!(note(false, "550.54.14", "9.0").contains("from 571 on"));
    assert!(note(true, "390.12", "3.5").contains("a chip this old"));
}

#[test]
fn one_engine_serves_all_cards_and_reaches_the_most_memory() {
    let two = |second: Device| {
        let mut p = card(false, "580.95.05", "8.9", true);
        p.devices.push(Device { id: "gpu1".into(), ..second });
        p
    };
    // An AMD card beside it: only Vulkan reaches both.
    let first = card(false, "", "", true).devices.remove(0);
    let amd = Device { name: "AMD".into(), vendor: Vendor::Amd, cuda: None, ..first.clone() };
    assert_eq!(api(&two(amd.clone()), Ability::Text), Api::Vulkan);
    // An older NVIDIA card: CUDA 12 reaches both.
    let old = card(false, "580.95.05", "6.1", true).devices.remove(0);
    assert_eq!(api(&two(old), Ability::Text), Api::Cuda12);
    // An AMD card, and the larger NVIDIA card has no Vulkan.
    let mut p = two(amd);
    p.devices[0].apis = vec!["cuda".into()];
    p.devices[1].memory.usable_bytes = Some(8 << 30);
    assert_eq!(api(&p, Ability::Text), Api::Cuda13);
    // The other way round, the NVIDIA card stays unused, and one note says why.
    p.devices[1].memory.usable_bytes = Some(48 << 30);
    assert_eq!(api(&p, Ability::Text), Api::Vulkan);
    let notes = nvidia_notes(&p);
    assert!(notes.len() == 1 && notes[0].contains("no single engine"), "{notes:?}");
}

#[test]
fn a_profile_saved_before_cuda_was_known_still_works() {
    let mut p = profile("sim-gpu-24gb");
    p.devices[0].cuda = None;
    let text = p.to_json();
    assert!(!text.contains("generation"));
    let plan = plan(&Profile::from_json(&text).unwrap(), &catalog(), &Options::default());
    assert_eq!(plan.pick(Ability::Text).unwrap().placement, Placement::Gpu { devices: vec!["gpu0".into()] });
}

/// The reason for not using a card should lead its owner to the right place.
#[test]
fn the_reason_for_not_using_a_card_is_the_real_one() {
    let notes = |p: &Profile| plan(p, &catalog(), &Options::default()).notes.join(" ");
    let odd = notes(&card(false, "nvdriver-0.3", "6.1", false));
    assert!(odd.contains("cannot read the version") && !odd.contains("too old"), "{odd}");

    let mut unknown = card(false, "580.95.05", "6.1", false);
    unknown.devices[0].cuda = None;
    let unknown = notes(&unknown);
    assert!(unknown.contains("generation of the chip") && !unknown.contains("graphics driver"), "{unknown}");

    let mut hidden = card(false, "580.178.04", "6.1", false);
    let mut second = Device { id: "gpu1".into(), name: "Hidden".into(), ..hidden.devices[0].clone() };
    (second.apis, second.cuda, second.memory.usable_bytes) = (vec![], None, None);
    hidden.devices.push(second);
    let hidden = notes(&hidden);
    assert!(hidden.contains("Hidden is not used, because NVIDIA's driver did not list it"), "{hidden}");
}
