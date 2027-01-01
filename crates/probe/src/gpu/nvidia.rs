//! `nvidia-smi`, which ships with every NVIDIA driver.

use super::{NvidiaGpu, isolate};
use std::{env, process::Command, thread};

/// With this set, Backbone uses NVIDIA cards as before it knew CUDA, through Vulkan.
const NO_CUDA: &str = "BACKBONE_NO_CUDA";

pub fn read() -> Result<Vec<NvidiaGpu>, String> {
    let query = |fields: &str| {
        let mut command = Command::new("nvidia-smi");
        command.args([&format!("--query-gpu={fields}"), "--format=csv,noheader,nounits"]);
        isolate::run(&mut command, isolate::TIME_LIMIT)
    };
    let (cards, generations) = thread::scope(|s| {
        // A question of its own, because a driver that does not know a field answers nothing at all.
        let generations = s.spawn(|| query("pci.bus_id,compute_cap"));
        (query("name,pci.device_id,pci.bus_id,driver_version,memory.total,memory.free"), generations.join())
    });
    let mut cards = parse(&cards?);
    if env::var_os(NO_CUDA).is_none_or(|v| v.is_empty()) {
        add_generations(&mut cards, &generations.ok().and_then(Result::ok).unwrap_or_default());
    }
    Ok(cards)
}

/// The memory in use on each card now, in the order of the cards.
pub fn memory_used() -> Option<Vec<u64>> {
    let mut command = Command::new("nvidia-smi");
    command.args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"]);
    let out = isolate::run(&mut command, isolate::TIME_LIMIT).ok()?;
    let used: Vec<u64> =
        out.lines().filter_map(|l| l.trim().parse::<u64>().ok()?.checked_mul(1 << 20)).collect();
    (!used.is_empty()).then_some(used)
}

fn add_generations(cards: &mut [NvidiaGpu], out: &str) {
    for (bus, generation) in out.lines().filter_map(|l| l.split_once(',')) {
        let (bus, generation) = (normal_bus(bus.trim()), generation.trim());
        let number = generation
            .split_once('.')
            .is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok());
        if let Some(card) = cards.iter_mut().find(|c| number && c.bus == bus) {
            card.generation = Some(generation.into());
        }
    }
}

fn parse(out: &str) -> Vec<NvidiaGpu> {
    out.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<NvidiaGpu> {
    let fields: Vec<&str> = line.split(',').map(str::trim).collect();
    let [name, id, bus, driver, total, free] = fields[..] else { return None };
    // The device id holds the device in the high half and the vendor in the low half.
    let id = u32::from_str_radix(id.trim_start_matches("0x"), 16).ok()?;
    // Unified-memory boards answer "[N/A]" for memory.
    let mib = |s: &str| s.parse::<u64>().ok()?.checked_mul(1 << 20);
    Some(NvidiaGpu {
        name: name.into(),
        device_id: id >> 16,
        bus: normal_bus(bus),
        driver: driver.into(),
        total_bytes: mib(total),
        free_bytes: mib(free),
        generation: None,
    })
}

/// `nvidia-smi` pads the PCI domain to eight digits, Vulkan and Linux use four.
fn normal_bus(bus: &str) -> String {
    let bus = bus.to_ascii_lowercase();
    match bus.split_once(':') {
        Some((domain, rest)) if domain.len() == 8 && domain.is_ascii() => format!("{}:{rest}", &domain[4..]),
        _ => bus,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Written by hand from the documented CSV format. No NVIDIA machine was available.
    #[test]
    fn csv_lines_are_parsed() {
        let out = "NVIDIA GeForce RTX 4090, 0x268410DE, 00000000:01:00.0, 580.10, 24564, 23100\n\
                   NVIDIA GH200, 0x234210DE, 00000009:01:00.0, 580.10, [N/A], [N/A]\n\
                   No devices were found\n";
        let gpus = parse(out);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].device_id, 0x2684);
        assert_eq!(gpus[0].bus, "0000:01:00.0");
        assert_eq!(gpus[0].total_bytes, Some(24564 << 20));
        assert_eq!(gpus[1].total_bytes, None);
    }

    #[test]
    fn odd_lines_are_skipped_or_read_as_unknown() {
        assert_eq!(normal_bus("\u{20ac}\u{20ac}ab:01"), "\u{20ac}\u{20ac}ab:01");
        let huge = format!("A, 0x268410DE, x, 1, {}, 1", u64::MAX);
        assert_eq!(parse(&huge)[0].total_bytes, None);
        for line in ["", ",,,,,", "A, zz, b, c, 1, 1", "A, 0x268410DE, b, c, 1"] {
            assert_eq!(parse(line), [], "{line}");
        }
    }

    #[test]
    fn the_generation_goes_to_the_card_at_the_same_address() {
        let mut gpus = parse(
            "A, 0x268410DE, 00000000:01:00.0, 580.10, 1, 1\nB, 0x268410DE, 00000000:C1:00.0, 580.10, 1, 1\n",
        );
        add_generations(
            &mut gpus,
            "00000000:C1:00.0, 12.0\n00000000:01:00.0, [N/A]\n00000000:09:00.0, 8.9\n",
        );
        let found: Vec<_> = gpus.iter().map(|g| g.generation.as_deref()).collect();
        assert_eq!(found, [None, Some("12.0")]);
        // What a driver prints that does not know the field.
        add_generations(&mut gpus, "Field \"compute_cap\" is not a valid field to query.\n");
        assert_eq!(gpus[0].generation, None);
    }
}
