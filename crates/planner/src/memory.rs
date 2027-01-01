//! How much memory models may use, and how much they need.

use crate::{Api, api, reaches};
use backbone_schemas::*;

const GIB: u64 = 1 << 30;
/// RAM left for the system and other programs. Unmeasured starting value.
const OS_RESERVE: u64 = 4 * GIB;
/// Kept free on every device. Equal to llama.cpp's own default.
const MARGIN: u64 = GIB;
/// On a GPU that shares system RAM, the driver and the engine's own copies take RAM beyond what the
/// model needs on a CPU. Measured with `catalog/measure_memory.py` on an Intel Arc integrated GPU:
/// up to 704 MiB for Qwen3.5 0.8B. [`MARGIN`] covers what larger models may add. Not measured on a Mac.
const SHARED_GPU_COST: u64 = 768 << 20;
/// Left free when starting a model in the memory that is available now. The browser with Backbone's
/// page took about 0.5 GiB more while it was used.
const LIVE_SLACK: u64 = 768 << 20;
/// RAM that the engine takes for itself while experts are in RAM. Estimated from runs that others
/// published (`research` in the project's notes), not measured.
const SPLIT_RAM_COST: u64 = 768 << 20;
/// Layers are whole, so a model split over several cards cannot fill each one exactly.
const SPLIT_EFFICIENCY: f64 = 0.95;

/// Bytes of weights that shared or system memory delivers per second while generating.
///
/// This is the lower of two measurements on one laptop: a
/// 1.36 GB model ran at 19.4 tokens per second on the integrated GPU and 24 on the CPU. Other
/// machines will differ. `backbone tune` replaces the guess with a measurement.
const SHARED_MEMORY_THROUGHPUT: f64 = 26e9;

/// The same for the GPUs of Apple's chips, by the last word of the name. Not measured by Backbone:
/// each is the slowest chip of its class in https://github.com/ggml-org/llama.cpp/discussions/4167
/// (read on 24 December 2026), as tokens per second times the 3.56 GiB of Llama 7B Q4_0. The chips are
/// M1 with 14.15 tokens per second, M3 Pro 30.65, M1 Max 54.61 and M1 Ultra 74.93.
fn apple_throughput(gpu: &str) -> f64 {
    match gpu.rsplit(' ').next() {
        Some("Ultra") => 286e9,
        Some("Max") => 208e9,
        Some("Pro") => 117e9,
        _ => 54e9,
    }
}

/// Whether Backbone uses this device for a kind of work.
pub fn usable(d: &Device, p: &Profile, ability: Ability) -> bool {
    let api = if d.kind == DeviceKind::Discrete { api(p, ability) } else { Api::Vulkan };
    reaches(api, d, &p.os, ability)
}

/// Memory that models can share: one or more GPUs, or system RAM.
#[derive(Debug, Clone, PartialEq)]
pub struct Pool {
    /// Device ids with their capacity after reserves, largest first. Empty for the CPU.
    pub devices: Vec<(String, u64)>,
    /// Those of them that the engine for pictures cannot use.
    without_pictures: Vec<String>,
    ram: u64,
    /// Has its own memory, so speed is not the limit for models that fit.
    pub fast: bool,
    /// For a GPU that shares RAM: the part of its memory that firmware took out of the RAM, and the
    /// part it borrows.
    set_aside: u64,
    borrowed: u64,
    /// Bytes of weights per second, for a pool that is not `fast`.
    pub throughput: f64,
    /// In memory that other programs use too, half of it. A model that reads a table from the drive is
    /// only recommended up to here: the rest keeps the table at hand, and a computer in use has it free.
    pub comfortable: u64,
    pub explanation: String,
}

/// Places a model could run, fastest first. The CPU is always last.
pub fn pools(p: &Profile) -> Vec<Pool> {
    // Small machines cannot spare the full reserve.
    let reserve = OS_RESERVE.min(p.ram.total_bytes / 5 * 2);
    let ram = p.ram.total_bytes - reserve;
    let mut out = Vec::new();

    let usable = |d: &&Device| usable(d, p, Ability::Text) && d.memory.usable_bytes.is_some();
    let without_pictures = || {
        let blind = p.devices.iter().filter(|d| !self::usable(d, p, Ability::Image));
        blind.map(|d| d.id.clone()).collect()
    };
    let with_margin = |bytes: u64| bytes - MARGIN.min(bytes / 8);
    let mut cards: Vec<(String, u64)> = p
        .devices
        .iter()
        .filter(usable)
        .filter(|d| d.kind == DeviceKind::Discrete)
        .map(|d| (d.id.clone(), with_margin(d.memory.usable_bytes.unwrap_or(0))))
        .collect();
    cards.sort_by_key(|c| std::cmp::Reverse(c.1));
    if !cards.is_empty() {
        let mut pool = Pool {
            devices: cards,
            without_pictures: without_pictures(),
            ram,
            fast: true,
            set_aside: 0,
            borrowed: 0,
            throughput: SHARED_MEMORY_THROUGHPUT,
            comfortable: u64::MAX,
            explanation: String::new(),
        };
        let total = gib(pool.total());
        pool.explanation = match pool.cards_for(pool.total()) {
            1 => format!("{total} on the graphics card, after a safety margin"),
            n => format!("{total} across {n} graphics cards, after a safety margin on each"),
        };
        out.push(pool);
    }

    if let Some(d) = p.devices.iter().filter(usable).find(|d| d.kind == DeviceKind::Integrated) {
        let (all, set_aside) = (d.memory.usable_bytes.unwrap_or(0), d.memory.set_aside_bytes);
        let limit = all.min(set_aside.saturating_add(ram));
        let bytes = with_margin(limit).saturating_sub(SHARED_GPU_COST);
        out.push(Pool {
            devices: vec![(d.id.clone(), bytes)],
            without_pictures: without_pictures(),
            ram,
            fast: false,
            set_aside,
            borrowed: all.saturating_sub(set_aside),
            throughput: match d.vendor {
                Vendor::Apple => apple_throughput(&d.name),
                _ => SHARED_MEMORY_THROUGHPUT,
            },
            comfortable: p.ram.total_bytes.saturating_add(set_aside) / 2,
            explanation: format!(
                "{} of the {} that the GPU shares with the system, with room kept for the driver and other programs",
                gib(bytes),
                gib(p.ram.total_bytes.saturating_add(d.memory.set_aside_bytes))
            ),
        });
    }

    let bytes = with_margin(ram);
    out.push(Pool {
        devices: vec![],
        without_pictures: vec![],
        ram: bytes,
        fast: false,
        set_aside: 0,
        borrowed: 0,
        throughput: SHARED_MEMORY_THROUGHPUT,
        comfortable: p.ram.total_bytes / 2,
        explanation: format!("{} of RAM, with room kept for other programs", gib(bytes)),
    });
    out
}

impl Pool {
    /// The same pool, holding no more than what is free right now.
    pub fn limited_to(mut self, live: &LiveState) -> Pool {
        let free_ram = live.ram_available_bytes.saturating_sub(LIVE_SLACK);
        for (id, bytes) in &mut self.devices {
            let free = live.device_free_bytes.get(id);
            if let Some(free) = free {
                *bytes = (*bytes).min(free.saturating_sub(LIVE_SLACK));
            }
            if !self.fast {
                // The driver counts RAM that other programs hold, so check that as well. The part
                // set aside for the GPU is not in the free RAM. The driver gives one number for
                // both parts, so only what the borrowed part cannot explain is surely free there.
                let own = free.map_or(0, |f| f.saturating_sub(self.borrowed).min(self.set_aside));
                *bytes = (*bytes).min(free_ram.saturating_add(own).saturating_sub(SHARED_GPU_COST));
            }
        }
        self.devices.sort_by_key(|d| std::cmp::Reverse(d.1));
        self.ram = self.ram.min(free_ram);
        self.explanation = format!("{} that is free right now", gib(self.total()));
        self
    }

    /// The most one model may use here.
    pub fn total(&self) -> u64 {
        match self.devices.len() {
            0 => self.ram,
            // A small card beside a large one adds less than splitting the model costs.
            n => (1..=n).map(|n| self.capacity_of(n)).max().unwrap_or(0),
        }
    }

    fn capacity_of(&self, cards: usize) -> u64 {
        let sum = self.devices[..cards].iter().fold(0u64, |sum, d| sum.saturating_add(d.1));
        if cards > 1 { (sum as f64 * SPLIT_EFFICIENCY) as u64 } else { sum }
    }

    /// Fewest cards that hold `bytes`. One card is faster than two when the model fits.
    pub fn cards_for(&self, bytes: u64) -> usize {
        (1..=self.devices.len()).find(|n| bytes <= self.capacity_of(*n)).unwrap_or(self.devices.len())
    }

    /// Room on the largest card.
    pub fn largest_card(&self) -> u64 {
        self.devices.first().map_or(0, |d| d.1)
    }

    pub fn one_card(&self) -> Placement {
        self.placement_for(0)
    }

    fn makes_pictures(&self, id: &str) -> bool {
        !self.without_pictures.iter().any(|d| d == id)
    }

    /// Capacity of the biggest device for an image model. Those are never split. 0 when the engine
    /// for pictures can use none of the devices.
    pub fn largest_device(&self) -> u64 {
        if self.devices.is_empty() {
            return self.ram;
        }
        self.devices.iter().find(|d| self.makes_pictures(&d.0)).map_or(0, |d| d.1)
    }

    /// What each device for image models has left once a language model of `bytes` is loaded.
    fn left(&self, bytes: u64) -> Vec<(&str, u64)> {
        let n = self.cards_for(bytes);
        let sum = self.devices[..n].iter().fold(0u64, |sum, d| sum.saturating_add(d.1));
        self.devices
            .iter()
            .enumerate()
            .map(|(i, (id, capacity))| {
                // The engine spreads layers in proportion to each card's memory.
                let share = if i < n { (bytes as f64 * *capacity as f64 / sum as f64) as u64 } else { 0 };
                (id.as_str(), capacity.saturating_sub(share))
            })
            .filter(|(id, _)| self.makes_pictures(id))
            .collect()
    }

    /// The most room for an image model on any one device beside a language model of `bytes`.
    pub fn left_on_one_device(&self, bytes: u64) -> u64 {
        if self.devices.is_empty() {
            return self.ram.saturating_sub(bytes);
        }
        self.left(bytes).into_iter().map(|d| d.1).max().unwrap_or(0)
    }

    /// What a language model takes here.
    pub fn need(&self, m: &Model, v: &Variant, context: u32) -> u64 {
        need(m, v, context, self.fast)
    }

    pub fn placement_for(&self, bytes: u64) -> Placement {
        if self.devices.is_empty() {
            return Placement::Cpu;
        }
        let n = self.cards_for(bytes);
        Placement::Gpu { devices: self.devices[..n].iter().map(|d| d.0.clone()).collect() }
    }

    /// The device with the most room beside a language model of `bytes`.
    pub fn placement_beside(&self, bytes: u64) -> Placement {
        // On a tie the last one wins, which keeps the image model away from the first card.
        match self.left(bytes).into_iter().max_by_key(|d| d.1) {
            Some((id, _)) => Placement::Gpu { devices: vec![id.into()] },
            None => Placement::Cpu,
        }
    }

    /// The biggest device for an image model.
    pub fn one_device(&self) -> Placement {
        match self.devices.iter().find(|d| self.makes_pictures(&d.0)) {
            Some((id, _)) => Placement::Gpu { devices: vec![id.clone()] },
            None => Placement::Cpu,
        }
    }
}

/// Weights, vision projector, key-value cache and working buffers.
pub fn language_bytes(m: &Model, v: &Variant, context: u32) -> u64 {
    let Sizing::Language { kv_bytes_per_token, overhead_bytes, .. } = m.sizing else { return u64::MAX };
    v.loaded_bytes() + kv_bytes_per_token * context as u64 + overhead_bytes
}

/// What a language model takes where it runs. On graphics cards with memory of their own, the engine
/// keeps the table for reading words in RAM.
pub fn need(m: &Model, v: &Variant, context: u32, on_cards: bool) -> u64 {
    let aside = if on_cards { v.always_in_ram() } else { 0 };
    language_bytes(m, v, context).saturating_sub(aside)
}

/// A model that takes `whole` on a graphics card, with the part that reads pictures in RAM: the bytes on
/// the card and those in RAM. Its working buffers still count on the card, as nobody measured their share.
pub fn without_pictures(v: &Variant, whole: u64) -> Option<(u64, u64)> {
    let part = v.file(FileRole::VisionProjector)?.bytes;
    Some((whole.saturating_sub(part), part + v.always_in_ram() + SPLIT_RAM_COST))
}

/// A mixture-of-experts model on one graphics card, with the experts of some layers in RAM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub layers_in_ram: u32,
    pub card_bytes: u64,
    pub ram_bytes: u64,
    /// Bytes of experts that are read from RAM for each token.
    pub read_from_ram: u64,
}

/// The split with the fewest layers in RAM that leaves at most `card` bytes on the card. `None` for
/// models without experts, and when even the rest is too large. The engine takes the first layers. They
/// can be smaller than the others, so what leaves the card counts low and what arrives in RAM high.
pub fn split(m: &Model, v: &Variant, context: u32, card: u64) -> Option<Split> {
    let p = v.parts.as_ref()?;
    let whole = need(m, v, context, true);
    let gone = |layers: u32| match layers == p.expert_layers {
        true => p.expert_bytes,
        false => p.smallest_expert_layer_bytes * u64::from(layers),
    };
    let layers = (1..=p.expert_layers).find(|n| whole.saturating_sub(gone(*n)) <= card)?;
    let in_ram = p.expert_bytes - gone(p.expert_layers - layers).min(p.expert_bytes);
    let in_ram = if layers == p.expert_layers { p.expert_bytes } else { in_ram };
    Some(Split {
        layers_in_ram: layers,
        card_bytes: whole - gone(layers),
        ram_bytes: in_ram + p.embedding_bytes + SPLIT_RAM_COST,
        read_from_ram: p.used(in_ram),
    })
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / GIB as f64)
}
