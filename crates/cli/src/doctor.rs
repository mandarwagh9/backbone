//! The text of `backbone doctor`.

use backbone_schemas::*;
use std::fmt::Write;

pub fn gib(bytes: u64) -> String {
    let n = bytes as f64 / (1u64 << 30) as f64;
    if n < 10.0 { format!("{n:.2} GiB") } else { format!("{n:.1} GiB") }
}

pub fn report(p: &Profile, live: &LiveState, model_dir: &str) -> String {
    let mut out = String::new();
    // Writing to a String cannot fail.
    let _ = write(&mut out, p, live, model_dir);
    out
}

fn write(o: &mut String, p: &Profile, live: &LiveState, model_dir: &str) -> std::fmt::Result {
    writeln!(o, "This computer")?;
    writeln!(o, "  System  {}", system(&p.os))?;
    writeln!(o, "  CPU     {}", cpu(&p.cpu))?;
    writeln!(o, "  RAM     {}, {} free now", gib(p.ram.total_bytes), gib(live.ram_available_bytes))?;
    if let Some(free) = live.disk_free_bytes {
        writeln!(o, "  Disk    {} free for models in {model_dir}", gib(free))?;
    }

    writeln!(o)?;
    if p.devices.is_empty() {
        writeln!(o, "No GPU found. Models will run on the CPU.")?;
    }
    for (i, d) in p.devices.iter().enumerate() {
        if i > 0 {
            writeln!(o)?;
        }
        device(o, d, live)?;
    }

    let notes = notes(p, live);
    if !notes.is_empty() {
        writeln!(o, "\nWorth knowing")?;
        for n in notes {
            writeln!(o, "  - {n}")?;
        }
    }
    Ok(())
}

fn device(o: &mut String, d: &Device, live: &LiveState) -> std::fmt::Result {
    let kind = match d.kind {
        DeviceKind::Integrated => "built in, uses the computer's RAM",
        DeviceKind::Discrete => "separate card with its own memory",
    };
    writeln!(o, "GPU {}: {}", d.id, d.name)?;
    writeln!(o, "  Type    {kind}")?;
    let memory = d.memory.usable_bytes.map_or("unknown".into(), gib);
    match live.device_free_bytes.get(&d.id) {
        Some(free) => writeln!(o, "  Memory  {memory}, {} free according to the driver", gib(*free))?,
        None => writeln!(o, "  Memory  {memory}")?,
    }
    if let Some(driver) = &d.driver {
        writeln!(o, "  Driver  {driver}")?;
    }
    writeln!(o, "  Offers  {}", if d.apis.is_empty() { "nothing usable".into() } else { d.apis.join(", ") })?;

    if let Some(cuda) = &d.cuda {
        writeln!(o, "  CUDA    driver {}, chip generation {}", cuda.driver, cuda.generation)?;
    }

    writeln!(o, "  Memory according to each source")?;
    let width = d.memory.observations.iter().map(|s| s.source.len()).max().unwrap_or(0);
    for s in &d.memory.observations {
        let verdict = if d.memory.basis.as_ref() == Some(&s.source) {
            "used"
        } else {
            match s.trust {
                Trust::Trusted => "second opinion",
                Trust::CrossCheck => "for comparison only",
                Trust::Rejected => "not believed",
            }
        };
        let note = s.note.as_ref().map(|n| format!(": {n}")).unwrap_or_default();
        writeln!(o, "    {:width$}  {:>9}  {verdict}{note}", s.source, gib(s.bytes))?;
    }
    Ok(())
}

fn notes(p: &Profile, live: &LiveState) -> Vec<String> {
    let mut notes: Vec<String> = p.warnings.iter().map(|w| w.message.clone()).collect();
    // The driver counts memory it could claim, even when other programs are using that RAM.
    let borrows = p.devices.iter().find(|d| {
        d.memory.shared_with_ram
            && live.device_free_bytes.get(&d.id).is_some_and(|free| *free > live.ram_available_bytes)
    });
    if let Some(d) = borrows {
        notes.push(format!(
            "{} shares RAM with everything else, and {} is free right now. Closing programs leaves more for models.",
            d.name,
            gib(live.ram_available_bytes)
        ));
    }
    // A card that nothing can run on does not count.
    let ready = p.devices.iter().filter(|d| d.kind == DeviceKind::Discrete && !d.apis.is_empty());
    if ready.count() > 1 {
        notes.push(
            "Support for several GPUs is experimental and has never been tested on real hardware.".into(),
        );
    }
    if p.os.family == OsFamily::Macos {
        notes.push(backbone_planner::NEVER_ON_A_REAL_MAC.into());
    }
    notes.extend(backbone_planner::nvidia_notes(p));
    if let Origin::Simulated { note } = &p.origin {
        notes
            .push(format!("This profile was written by hand and does not come from a real computer. {note}"));
    }
    notes
}

fn system(os: &Os) -> String {
    let version = os.version.as_deref().unwrap_or("unknown version");
    let name = match os.family {
        OsFamily::Windows => {
            // Windows 11 still calls itself 10.0. Builds from 22000 on are Windows 11.
            let build: Option<u32> = version.rsplit('.').next().and_then(|b| b.parse().ok());
            match build {
                Some(b) if version.starts_with("10.0.") => {
                    format!("Windows {} (build {b})", if b >= 22000 { 11 } else { 10 })
                }
                _ => format!("Windows {version}"),
            }
        }
        OsFamily::Linux => format!("Linux {version}"),
        OsFamily::Macos => format!("macOS {version}"),
        OsFamily::Other => version.into(),
    };
    let glibc = os.glibc.as_ref().map_or(String::new(), |v| format!(", glibc {v}"));
    format!("{name}, {}{glibc}", os.arch)
}

fn cpu(c: &Cpu) -> String {
    let cores = match (c.physical_cores, c.performance_cores) {
        (Some(all), Some(fast)) => format!("{all} cores ({fast} fast), "),
        (Some(all), None) => format!("{all} cores, "),
        _ => String::new(),
    };
    format!("{}, {cores}{} threads", c.name, c.logical_cores)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laptop() -> Profile {
        Profile::from_json(include_str!("../../../fixtures/profiles/laptop-core-ultra-5-125h.json")).unwrap()
    }

    fn live(ram_gib: u64) -> LiveState {
        LiveState {
            ram_available_bytes: ram_gib << 30,
            disk_free_bytes: Some(100 << 30),
            device_free_bytes: [("gpu0".to_string(), 8 << 30)].into(),
        }
    }

    #[test]
    fn the_laptop_report_names_the_gpu_and_shows_rejected_readings() {
        let text = report(&laptop(), &live(2), "~/models");
        assert!(text.contains("Windows 11 (build 26300)"), "{text}");
        assert!(text.contains("14 cores (4 fast), 18 threads"), "{text}");
        assert!(text.contains("Memory  8.90 GiB, 8.00 GiB free according to the driver"), "{text}");
        assert!(text.contains("2.00 GiB  not believed"), "{text}");
    }

    #[test]
    fn low_ram_is_explained_only_when_it_is_the_limit() {
        assert!(report(&laptop(), &live(2), "").contains("2.00 GiB is free right now"));
        assert!(!report(&laptop(), &live(12), "").contains("Worth knowing"));
    }

    #[test]
    fn a_computer_without_a_gpu_is_told_what_happens_next() {
        let mut p = laptop();
        p.devices.clear();
        assert!(report(&p, &live(2), "").contains("No GPU found. Models will run on the CPU."));
    }

    #[test]
    fn several_gpus_are_labelled_experimental() {
        let mut p = laptop();
        p.devices[0].kind = DeviceKind::Discrete;
        p.devices.push(p.devices[0].clone());
        assert!(report(&p, &live(2), "").contains("experimental"));
    }
}
