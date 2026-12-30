//! Rules that hold for every computer, tried on thousands of made-up ones. The numbers are not random:
//! each run makes the same computers, so a failure can be repeated.

use backbone_planner::{Options, plan, plan_now, pools, what_fits};
use backbone_schemas::*;

const GIB: u64 = 1 << 30;
const COMPUTERS: u64 = 4000;

fn catalog() -> Catalog {
    Catalog::from_json(include_str!("../../../catalog/catalog.json")).unwrap()
}

/// Numbers that look random and depend only on the start (xorshift).
struct Dice(u64);

impl Dice {
    fn new(start: u64) -> Dice {
        Dice(start.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u64) as usize]
    }

    /// Ordinary sizes, odd ones, and what a broken driver could say.
    fn bytes(&mut self) -> u64 {
        match self.below(10) {
            0 => self.one(&[0, 1, 4096, 100 << 20, GIB - 1]),
            1 => self.below(2 * GIB),
            2 => self.below(400 * GIB),
            _ => self.one(&[2, 4, 6, 8, 10, 12, 16, 24, 32, 48, 64, 80, 96, 128, 256, 512]) * GIB,
        }
    }

    fn device(&mut self, id: usize) -> Device {
        let integrated = self.below(3) == 0;
        let vendor = self.one(&[
            Vendor::Nvidia,
            Vendor::Amd,
            Vendor::Intel,
            Vendor::Apple,
            Vendor::Qualcomm,
            Vendor::Other,
        ]);
        let bytes = self.bytes();
        let cuda = (vendor == Vendor::Nvidia && self.below(2) == 0).then(|| Cuda {
            driver: self.one(&["610.12", "580.10", "530.00", "470.1", "", "x.y"]).into(),
            generation: self.one(&["12.0", "8.9", "7.5", "5.2", "3.0", "", "9"]).into(),
            bus: format!("0000:0{id}:00.0"),
        });
        Device {
            id: format!("gpu{id}"),
            name: self.one(&["Card", "Apple M4 Max", ""]).into(),
            vendor,
            kind: if integrated { DeviceKind::Integrated } else { DeviceKind::Discrete },
            pci: None,
            driver: None,
            memory: DeviceMemory {
                shared_with_ram: integrated,
                usable_bytes: (self.below(12) > 0).then_some(bytes),
                set_aside_bytes: if integrated { self.one(&[0, GIB / 8, 2 * GIB, 96 * GIB]) } else { 0 },
                basis: None,
                observations: vec![],
            },
            apis: self
                .one(&[&["vulkan"][..], &["vulkan"], &["vulkan", "cuda"], &["metal"], &["cuda"], &[]])
                .iter()
                .map(|a| a.to_string())
                .collect(),
            cuda,
        }
    }

    fn profile(&mut self) -> Profile {
        let cards = self.one(&[0, 1, 1, 1, 2, 2, 3, 4, 8]);
        Profile {
            schema: Profile::SCHEMA.into(),
            origin: Origin::Simulated { note: "made up".into() },
            os: Os {
                family: self.one(&[OsFamily::Windows, OsFamily::Linux, OsFamily::Macos, OsFamily::Other]),
                version: None,
                arch: self.one(&["x86_64", "aarch64", ""]).into(),
                glibc: self.one(&[None, Some("2.31"), Some("2.39"), Some("?")]).map(String::from),
            },
            cpu: Cpu {
                name: "CPU".into(),
                physical_cores: None,
                logical_cores: 1,
                performance_cores: None,
                features: vec![],
            },
            ram: Ram { total_bytes: self.bytes() },
            devices: (0..cards).map(|i| self.device(i)).collect(),
            warnings: vec![],
        }
    }

    fn options(&mut self) -> Options {
        Options {
            keep_both_loaded: self.below(3) == 0,
            image_alone: self.below(5) == 0,
            any_speed: self.below(5) == 0,
            disk_free_bytes: (self.below(3) == 0).then(|| self.bytes()),
            context: (self.below(3) == 0).then(|| self.one(&[4_096, 50_000, 131_072, 262_144, 999_999])),
            ..Default::default()
        }
    }

    fn live(&mut self, p: &Profile) -> LiveState {
        let free = p.devices.iter().map(|d| (d.id.clone(), self.bytes())).collect();
        LiveState { ram_available_bytes: self.bytes(), disk_free_bytes: None, device_free_bytes: free }
    }
}

/// All memory that a place has, before anything is taken off for safety.
fn memory(p: &Profile, place: &Placement) -> u64 {
    match place {
        Placement::Cpu => p.ram.total_bytes,
        Placement::Gpu { devices } => {
            assert!(!devices.is_empty());
            devices
                .iter()
                .map(|id| p.devices.iter().find(|d| d.id == *id).expect("a device of this computer"))
                .map(|d| d.memory.usable_bytes.expect("a device with a known size"))
                .sum()
        }
    }
}

fn check(p: &Profile, plan: &Plan, options: &Options, catalog: &Catalog) {
    let [text, vision, image] = &plan.picks[..] else { panic!("three picks") };
    assert_eq!((text.memory_bytes, &text.model_id), (vision.memory_bytes, &vision.model_id));
    if text.fits {
        assert!(text.memory_bytes <= plan.budget.bytes, "{text:?} {:?}", plan.budget);
    }
    for pick in [text, image].into_iter().filter(|p| p.fits) {
        assert!(pick.memory_bytes <= memory(p, &pick.placement), "{pick:?}");
    }
    let together = text.fits && image.fits && plan.residency == Residency::Together && !options.image_alone;
    if together && text.placement == image.placement {
        assert!(text.memory_bytes + image.memory_bytes <= memory(p, &text.placement), "{plan:?}");
        assert!(text.memory_bytes + image.memory_bytes <= plan.budget.bytes, "{plan:?}");
    }
    let _ = what_fits(plan, catalog);
}

#[test]
fn a_plan_fits_the_budget_it_names_and_is_always_the_same() {
    let catalog = catalog();
    for n in 0..COMPUTERS {
        let mut dice = Dice::new(n);
        let (p, options) = (dice.profile(), dice.options());
        let live = dice.live(&p);
        println!("computer {n}: {} {options:?}", p.to_json());
        let best = plan(&p, &catalog, &options);
        check(&p, &best, &options, &catalog);
        assert_eq!(best, plan(&p, &catalog, &options));
        let now = plan_now(&p, &live, &catalog, &options);
        check(&p, &now, &options, &catalog);
        assert_eq!(now, plan_now(&p, &live, &catalog, &options));
    }
}

/// The most that one model may use anywhere in the computer.
fn most(p: &Profile) -> u64 {
    pools(p).iter().map(|p| p.total()).max().unwrap()
}

#[test]
fn more_memory_never_means_less_for_models() {
    let catalog = catalog();
    let rank = |p: &Profile| {
        let plan = plan(p, &catalog, &Options::default());
        let text = plan.pick(Ability::Text).unwrap();
        (text.fits, catalog.model(&text.model_id).unwrap().quality.rank)
    };
    for n in 0..COMPUTERS {
        let mut dice = Dice::new(n);
        let p = dice.profile();
        let mut larger = vec![("RAM", p.clone())];
        larger[0].1.ram.total_bytes += dice.bytes();
        for i in 0..p.devices.len() {
            let mut q = p.clone();
            if let Some(bytes) = &mut q.devices[i].memory.usable_bytes {
                *bytes += dice.bytes();
            }
            larger.push(("a card", q));
        }
        let mut q = p.clone();
        let mut card = q.devices.iter().find(|d| d.kind == DeviceKind::Discrete).cloned();
        if let Some(card) = &mut card {
            card.id = "gpu9".into();
            card.memory.usable_bytes = Some(dice.bytes());
            q.devices.push(card.clone());
            larger.push(("another card", q));
        }
        for (what, q) in larger {
            println!("computer {n}, {what}: {}\n{}", p.to_json(), q.to_json());
            assert!(most(&q) >= most(&p), "{} and then {}", most(&p), most(&q));
            // A larger card can stand in for a better and slower model in RAM, so only for RAM.
            if what == "RAM" {
                assert!(rank(&q) >= rank(&p), "{:?} and then {:?}", rank(&p), rank(&q));
            }
        }
    }
}

/// Numbers that only a broken driver or a damaged file can hold.
#[test]
fn absurd_numbers_do_not_end_the_program() {
    let catalog = catalog();
    let odd = [0, 1, 7, u64::MAX / 2, u64::MAX - 1, u64::MAX];
    for n in 0..COMPUTERS {
        let mut dice = Dice::new(n);
        let mut p = dice.profile();
        p.ram.total_bytes = dice.one(&odd);
        for d in &mut p.devices {
            d.memory.usable_bytes = Some(dice.one(&odd));
            d.memory.set_aside_bytes = dice.one(&odd);
        }
        let mut live = dice.live(&p);
        live.ram_available_bytes = dice.one(&odd);
        live.device_free_bytes.values_mut().for_each(|b| *b = dice.one(&odd));
        let options = Options { disk_free_bytes: Some(dice.one(&odd)), ..dice.options() };
        let best = plan(&p, &catalog, &options);
        let _ = what_fits(&best, &catalog);
        let _ = plan_now(&p, &live, &catalog, &options);
    }
}
