//! Independent review. Each of these tests showed a defect before it was fixed.

use backbone_planner::{Options, download_key, plan, plan_now, pools};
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

fn id(p: &Plan, a: Ability) -> String {
    let k = p.pick(a).unwrap();
    format!("{}:{}", k.model_id, k.variant_id)
}

const GIB: u64 = 1 << 30;

/// An AMD Ryzen AI Max with 96 GiB handed to the GPU in firmware. Nothing else is running: 28 of
/// the 31.4 GiB of ordinary RAM are free, and 110 GiB according to the driver.
#[test]
fn memory_set_aside_for_the_gpu_is_free_when_nothing_runs() {
    let p = profile("sim-shared-128gb");
    let live = LiveState {
        ram_available_bytes: 28 * GIB,
        disk_free_bytes: None,
        device_free_bytes: [("gpu0".to_string(), 110 * GIB)].into(),
    };
    let (best, now) =
        (plan(&p, &catalog(), &Options::default()), plan_now(&p, &live, &catalog(), &Options::default()));
    println!("best {}, {}", id(&best, Ability::Text), best.budget.explanation);
    println!("now  {}, {}", id(&now, Ability::Text), now.budget.explanation);
    assert_eq!(id(&now, Ability::Text), id(&best, Ability::Text));
}

/// The same computer in other states, as (free RAM, free according to the driver, most that may be
/// used) in GiB. The GPU has 96 GiB of its own and may borrow 16.
#[test]
fn memory_set_aside_for_the_gpu_counts_only_as_far_as_it_is_free() {
    let p = profile("sim-shared-128gb");
    for (ram, driver, most) in [
        // The driver's number less the slack.
        (28.0, Some(110.0), 109.25),
        // Another program holds the whole part set aside. The rest is borrowed RAM.
        (28.0, Some(14.0), 13.25),
        // Half of it is held, and other programs hold most of the RAM: 48 + 6 GiB, less 1.5.
        (6.0, Some(64.0), 52.5),
        // Without a number from the driver nobody knows, so only the free RAM counts.
        (28.0, None, 26.5),
    ] {
        let bytes = |gib: f64| (gib * GIB as f64) as u64;
        let live = LiveState {
            ram_available_bytes: bytes(ram),
            disk_free_bytes: None,
            device_free_bytes: driver.map(|d| ("gpu0".to_string(), bytes(d))).into_iter().collect(),
        };
        let gpu = pools(&p).remove(0).limited_to(&live);
        assert_eq!(gpu.total(), bytes(most), "{ram} GiB of RAM, {driver:?} on the GPU");
    }
}

/// Debug builds stop at an overflow.
#[test]
fn no_amount_of_free_memory_upsets_the_planner() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/profiles");
    for entry in fs::read_dir(dir).unwrap() {
        let p = profile(&entry.unwrap().file_name().to_string_lossy());
        for free in [0, 1, GIB, 500 * GIB, u64::MAX] {
            let live = LiveState {
                ram_available_bytes: free,
                disk_free_bytes: Some(free),
                device_free_bytes: p.devices.iter().map(|d| (d.id.clone(), free)).collect(),
            };
            for (keep_both_loaded, image_alone) in [(false, false), (true, false), (false, true)] {
                let disk_free_bytes = Some(free);
                let o = Options { keep_both_loaded, image_alone, disk_free_bytes, ..Default::default() };
                assert_eq!(plan_now(&p, &live, &catalog(), &o).picks.len(), 3);
            }
        }
    }
}

/// `nvidia-smi` answers and there is no Vulkan driver, as on many Linux servers and in containers. The
/// driver is so old that it does not name the generation of the chip, so no CUDA engine is chosen.
#[test]
fn a_card_that_no_engine_can_use_gets_no_model() {
    let mut p = profile("sim-gpu-4x96gb");
    p.devices.iter_mut().for_each(|d| (d.apis, d.cuda) = (vec!["cuda".into()], None));
    let plan = plan(&p, &catalog(), &Options::default());
    let text = plan.pick(Ability::Text).unwrap();
    println!("{} on {:?}", id(&plan, Ability::Text), text.placement);
    println!("needs {} GiB, RAM {} GiB", text.memory_bytes / GIB, p.ram.total_bytes / GIB);
    assert_eq!(text.placement, Placement::Cpu);
    let about: Vec<_> = plan.notes.iter().filter(|n| n.contains("Vulkan")).collect();
    assert_eq!(about.len(), 1, "four equal cards need one note: {:?}", plan.notes);
    assert!(about[0].starts_with(&p.devices[0].name) && !plan.notes.iter().any(|n| n.contains("too little")));
}

/// The Intel GPU works, and the card beside it has no Vulkan driver yet.
#[test]
fn a_card_that_cannot_be_used_yet_leaves_the_other_gpu_in_use() {
    let mut p = profile("laptop-core-ultra-5-125h");
    let alone = plan(&p, &catalog(), &Options::default());
    let mut card = profile("sim-gpu-24gb").devices.remove(0);
    card.id = "gpu1".into();
    card.apis = vec!["cuda".into()];
    card.cuda = None;
    p.devices.push(card);
    let both = plan(&p, &catalog(), &Options::default());
    assert_eq!(both.picks, alone.picks);
    assert_eq!(both.notes.len(), alone.notes.len() + 1, "{:?}", both.notes);
}

/// 9.4 GB are free at first. The text model takes 3.4 GB of them.
#[test]
fn a_download_does_not_change_the_recommendation() {
    let laptop = profile("laptop-core-ultra-5-125h");
    let c = catalog();
    for total in [3_000_000_000, 5_000_000_000, 7_000_000_000, 9_400_000_000, 11_000_000_000] {
        // What `backbone pull` leaves behind: less free space, and fewer bytes to fetch.
        let with = |there: &[(&Model, &Variant, u64)]| {
            let options = Options {
                disk_free_bytes: Some(total - there.iter().map(|t| t.2).sum::<u64>()),
                missing_bytes: there
                    .iter()
                    .map(|(m, v, have)| (download_key(m, v), v.total_bytes() - have))
                    .collect(),
                ..Default::default()
            };
            plan(&laptop, &c, &options)
        };
        let before = with(&[]);
        let found = |a| {
            let pick = before.pick(a).unwrap();
            let model = c.model(&pick.model_id).unwrap();
            (model, model.variant(&pick.variant_id).unwrap())
        };
        let ((tm, tv), (im, iv)) = (found(Ability::Text), found(Ability::Image));
        let (text, image) = (tv.total_bytes(), iv.total_bytes());
        for there in [
            vec![(tm, tv, text)],
            vec![(im, iv, image)],
            vec![(tm, tv, text), (im, iv, image)],
            vec![(tm, tv, text / 2)],
            vec![(tm, tv, text), (im, iv, image / 3)],
        ] {
            let after = with(&there);
            assert_eq!(id(&before, Ability::Text), id(&after, Ability::Text), "{total}");
            assert_eq!(id(&before, Ability::Image), id(&after, Ability::Image), "{total}");
            let have: u64 = there.iter().map(|t| t.2).sum();
            assert_eq!(after.download_bytes, before.download_bytes - have);
        }
    }
}

/// `backbone pull` keeps 1 GiB of the drive free.
#[test]
fn a_recommended_download_leaves_the_space_that_the_store_keeps() {
    let laptop = profile("laptop-core-ultra-5-125h");
    let free = 9_400_000_000;
    let p = plan(&laptop, &catalog(), &Options { disk_free_bytes: Some(free), ..Default::default() });
    assert!(p.download_bytes + GIB <= free, "{} + 1 GiB of {free}", p.download_bytes);
}

/// Splitting a model costs 5%, which was more than the second card adds. The plan then named 22.7 GiB for
/// a card that alone has 23.
#[test]
fn a_small_second_card_takes_nothing_away() {
    let mut p = profile("sim-gpu-24gb");
    let one = plan(&p, &catalog(), &Options::default());
    let mut small = p.devices[0].clone();
    small.id = "gpu1".into();
    small.memory.usable_bytes = Some(GIB);
    p.devices.push(small);
    let two = plan(&p, &catalog(), &Options::default());
    assert_eq!(two.budget, one.budget);
    assert_eq!(two.pick(Ability::Text).unwrap().placement, one.pick(Ability::Text).unwrap().placement);
}
