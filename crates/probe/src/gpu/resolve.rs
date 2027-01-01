//! Merges the sources into one device list. No system calls, so any machine can be tested from
//! its readings.

use super::{
    DxAdapter, MetalDevice, NvidiaGpu, PciCard, Readings, RegistryAdapter, VulkanDevice, VulkanKind,
};
use crate::warning;
use backbone_schemas::{Cuda, Device, DeviceKind, DeviceMemory, Observation, PciId, Trust, Vendor, Warning};
use std::{cmp::Reverse, collections::BTreeMap};

#[derive(Debug, Clone, Default)]
pub struct Found {
    pub devices: Vec<Device>,
    pub free_bytes: BTreeMap<String, u64>,
    pub warnings: Vec<Warning>,
}

const NVIDIA: u32 = 0x10de;

/// Trusted readings further apart than this are reported to the user.
const DISAGREEMENT: f64 = 0.10;

/// What each source said about one physical GPU.
#[derive(Default)]
struct Group<'a> {
    dx: Option<&'a DxAdapter>,
    vulkan: Option<&'a VulkanDevice>,
    registry: Option<&'a RegistryAdapter>,
    nvidia: Option<&'a NvidiaGpu>,
    pci: Option<&'a PciCard>,
}

impl Group<'_> {
    fn ids(&self) -> (u32, u32) {
        self.dx
            .map(|d| (d.vendor_id, d.device_id))
            .or(self.vulkan.map(|v| (v.vendor_id, v.device_id)))
            .or(self.nvidia.map(|n| (NVIDIA, n.device_id)))
            .or(self.pci.map(|p| (p.vendor_id, p.device_id)))
            .unwrap_or_default()
    }

    fn bus(&self) -> Option<&str> {
        self.vulkan.and_then(|v| v.bus.as_deref()).or(self.nvidia.map(|n| n.bus.as_str()))
    }
}

pub fn resolve(r: &Readings) -> Found {
    let mut found = Found::default();
    for f in &r.failures {
        found.warnings.push(warning("source_failed", format!("One hardware check did not work. {f}")));
    }

    let mut entries: Vec<_> =
        group(r).iter().filter_map(|g| describe(g, !r.nvidia.is_empty(), &mut found.warnings)).collect();
    for m in &r.metal {
        if !m.fast_matrices {
            found.warnings.push(warning(
                "gpu_without_compute",
                format!("{}: this GPU lacks matrix operations that the engines need, so models run on the processor.", m.name),
            ));
        }
        entries.push((from_metal(m), None));
    }
    // Discrete cards first, largest first. The sort is stable, so equal cards keep their order.
    entries.sort_by_key(|(d, _)| (d.kind == DeviceKind::Integrated, Reverse(d.memory.usable_bytes)));
    for (i, (mut device, free)) in entries.into_iter().enumerate() {
        device.id = format!("gpu{i}");
        if let Some(free) = free {
            found.free_bytes.insert(device.id.clone(), free);
        }
        found.devices.push(device);
    }
    found
}

/// Puts readings about the same card together.
fn group(r: &Readings) -> Vec<Group<'_>> {
    let mut groups: Vec<Group> =
        r.dx.iter().filter(|d| !d.software).map(|d| Group { dx: Some(d), ..Default::default() }).collect();

    for v in r.vulkan.iter().filter(|v| v.kind != VulkanKind::Cpu && !v.translated) {
        // The LUID is Windows' own identifier for an adapter. Without one, equal cards are
        // interchangeable, so the next free one with the same ids will do.
        let same_luid = |g: &Group| v.luid.is_some() && g.dx.map(|d| d.luid) == v.luid;
        let same_ids = |g: &Group| v.luid.is_none() && g.ids() == (v.vendor_id, v.device_id);
        let free = groups.iter_mut().find(|g| g.vulkan.is_none() && (same_luid(g) || same_ids(g)));
        match free {
            Some(g) => g.vulkan = Some(v),
            None => {
                // Two Vulkan drivers can be installed for one card.
                let repeat =
                    v.bus.is_some() && r.vulkan.iter().take_while(|o| *o != v).any(|o| o.bus == v.bus);
                if !repeat {
                    groups.push(Group { vulkan: Some(v), ..Default::default() });
                }
            }
        }
    }

    // Virtual display drivers can make DXGI list one GPU twice. A real second card would have
    // been listed by Vulkan as well, because all cards of one vendor share a driver.
    let confirmed: Vec<_> = groups.iter().filter(|g| g.vulkan.is_some()).map(Group::ids).collect();
    groups.retain(|g| g.vulkan.is_some() || !confirmed.contains(&g.ids()));

    for n in &r.nvidia {
        let exact = groups.iter().position(|g| g.bus() == Some(&n.bus));
        let by_id = || {
            groups
                .iter()
                .position(|g| g.nvidia.is_none() && g.bus().is_none() && g.ids() == (NVIDIA, n.device_id))
        };
        match exact.or_else(by_id) {
            Some(i) => groups[i].nvidia = Some(n),
            None => groups.push(Group { nvidia: Some(n), ..Default::default() }),
        }
    }

    for p in &r.pci {
        let ids = (p.vendor_id, p.device_id);
        let exact = groups.iter().position(|g| g.bus() == Some(&p.bus));
        let by_id = || groups.iter().position(|g| g.pci.is_none() && g.bus().is_none() && g.ids() == ids);
        match exact.or_else(by_id) {
            Some(i) => groups[i].pci = Some(p),
            None => groups.push(Group { pci: Some(p), ..Default::default() }),
        }
    }

    for g in &mut groups {
        let (vendor, device) = g.ids();
        g.registry = r.registry.iter().find(|a| (a.vendor_id, a.device_id) == (Some(vendor), Some(device)));
    }
    groups
}

/// `nvidia_answers` says that NVIDIA's driver listed at least one card.
fn describe(g: &Group, nvidia_answers: bool, warnings: &mut Vec<Warning>) -> Option<(Device, Option<u64>)> {
    let (vendor_id, device_id) = g.ids();
    let vendor = Vendor::from_pci_vendor(vendor_id);
    let mut apis = Vec::new();
    if g.vulkan.is_some() {
        apis.push("vulkan".to_string());
    }
    if g.nvidia.is_some() {
        apis.push("cuda".to_string());
    }
    if apis.is_empty() && vendor == Vendor::Other {
        return None; // A virtual display.
    }

    let name =
        g.dx.map(|d| d.name.as_str())
            .or(g.nvidia.map(|n| n.name.as_str()))
            .or(g.vulkan.map(|v| v.name.as_str()))
            .map_or_else(|| format!("{vendor:?} GPU {vendor_id:04x}:{device_id:04x}"), str::to_string);
    let integrated =
        g.dx.and_then(|d| d.integrated)
            .or(g.vulkan.map(|v| v.kind == VulkanKind::Integrated))
            // Intel has always put its built-in GPU at this address.
            .unwrap_or(vendor == Vendor::Intel && g.pci.is_some_and(|p| p.bus.ends_with(":00:02.0")));

    let mut seen = Vec::new();
    let mut add = |source: &str, bytes: Option<u64>, trust: Trust, note: &str| {
        if let Some(bytes) = bytes.filter(|b| *b > 0) {
            let note = (!note.is_empty()).then(|| note.to_string());
            seen.push(Observation { source: source.into(), bytes, trust, note });
        }
    };
    let local = g.vulkan.map(|v| v.heaps.iter().filter(|h| h.device_local).map(|h| h.bytes));
    let vram = g.pci.and_then(|p| p.vram_bytes);
    let set_aside = if integrated { g.dx.map(|d| d.dedicated_bytes).or(vram).unwrap_or(0) } else { 0 };

    // Order matters: the first trusted reading is the one used.
    if integrated {
        // Every heap is system RAM here, so they add up.
        let heaps = g.vulkan.map(|v| v.heaps.iter().map(|h| h.bytes).fold(0, u64::saturating_add));
        add("vulkan.heap", heaps, Trust::Trusted, "");
        add(
            "dxgi.dedicated_plus_shared",
            g.dx.map(|d| d.dedicated_bytes.saturating_add(d.shared_bytes)),
            Trust::Trusted,
            "the part set aside for the GPU plus the RAM it may borrow",
        );
        add(
            "sysfs.vram_plus_gtt",
            vram.zip(g.pci.and_then(|p| p.borrowed_bytes))
                .map(|(own, borrowed)| own.saturating_add(borrowed)),
            Trust::Trusted,
            "the part set aside for the GPU plus the RAM it may borrow",
        );
    } else {
        add("nvidia_smi.total", g.nvidia.and_then(|n| n.total_bytes), Trust::Trusted, "");
        // Some drivers expose a second small window into the same memory, so take the largest.
        add("vulkan.heap", local.and_then(|h| h.max()), Trust::Trusted, "");
        add("dxgi.dedicated", g.dx.map(|d| d.dedicated_bytes), Trust::Trusted, "");
        add("sysfs.vram", vram, Trust::Trusted, "");
    }
    let (qw_trust, qw_note) = match integrated {
        true => (Trust::Rejected, "describes a dedicated card, and this GPU uses system RAM"),
        false => (Trust::CrossCheck, "written by the driver when it was installed"),
    };
    add("registry.qw_memory_size", g.registry.and_then(|a| a.memory_bytes), qw_trust, qw_note);
    add(
        "registry.memory_size",
        g.registry.and_then(|a| a.memory_bytes_32bit),
        Trust::Rejected,
        "32-bit value that cannot hold 4 GB or more. Windows WMI repeats it as AdapterRAM.",
    );

    let trusted: Vec<&Observation> = seen.iter().filter(|o| o.trust == Trust::Trusted).collect();
    let chosen = trusted.first().copied().or_else(|| seen.iter().find(|o| o.trust == Trust::CrossCheck));
    // Only the list of the PCI bus has this card, although the driver answers for others.
    let no_access = vendor == Vendor::Nvidia && nvidia_answers && g.nvidia.is_none() && g.vulkan.is_none();
    if no_access {
        warnings.push(warning(
            "gpu_no_access",
            format!("{name}: NVIDIA's driver works here and did not list this card, so it is not used. It may be hidden on purpose, belong to a virtual machine, or be too old for this driver."),
        ));
    }
    match chosen {
        None if no_access => {}
        None => warnings.push(warning(
            "gpu_memory_unknown",
            format!("{name}: no source gave a memory size that can be believed, so it will not be used."),
        )),
        Some(chosen) => {
            for other in &trusted {
                let gap = other.bytes.abs_diff(chosen.bytes) as f64 / chosen.bytes as f64;
                if gap > DISAGREEMENT {
                    warnings.push(warning(
                        "memory_sources_disagree",
                        format!(
                            "{name}: {} says {:.1} GiB and {} says {:.1} GiB. The first is used.",
                            chosen.source,
                            gib(chosen.bytes),
                            other.source,
                            gib(other.bytes)
                        ),
                    ));
                }
            }
        }
    }
    let cuda = g.nvidia.and_then(|n| {
        Some(Cuda { driver: n.driver.clone(), generation: n.generation.clone()?, bus: n.bus.clone() })
    });
    // Whether an engine can use a card through CUDA depends on more than the driver. The planner says so.
    if g.vulkan.is_none() && cuda.is_none() && !no_access {
        warnings.push(warning(
            "gpu_without_compute",
            format!("{name}: the driver does not offer Vulkan, so models cannot run on it yet. Installing the vendor's current graphics driver usually fixes this."),
        ));
    }

    let free = if integrated {
        g.vulkan.and_then(|v| v.heaps.iter().try_fold(0u64, |sum, h| Some(sum.saturating_add(h.free_bytes?))))
    } else {
        let largest =
            g.vulkan.and_then(|v| v.heaps.iter().filter(|h| h.device_local).max_by_key(|h| h.bytes));
        g.nvidia.and_then(|n| n.free_bytes).or(largest.and_then(|h| h.free_bytes))
    }
    .or(g.dx.and_then(|d| d.local_free_bytes));

    let device = Device {
        id: String::new(),
        name,
        vendor,
        kind: if integrated { DeviceKind::Integrated } else { DeviceKind::Discrete },
        pci: Some(PciId { vendor: vendor_id, device: device_id }),
        driver: g
            .registry
            .and_then(|a| a.driver.clone())
            .or(g.nvidia.map(|n| n.driver.clone()))
            .or(g.vulkan.and_then(|v| v.driver.clone()))
            .or(g.pci.and_then(|p| p.driver.clone())),
        memory: DeviceMemory {
            shared_with_ram: integrated,
            usable_bytes: chosen.map(|c| c.bytes),
            set_aside_bytes: set_aside,
            basis: chosen.map(|c| c.source.clone()),
            observations: seen.clone(),
        },
        apis,
        cuda,
    };
    Some((device, free))
}

/// On a Mac there is one source, so nothing has to be compared.
fn from_metal(m: &MetalDevice) -> Device {
    let starts = |word: &str| m.name.starts_with(word);
    let source = "metal.recommended_working_set";
    let known = m.working_set_bytes > 0;
    let seen =
        Observation { source: source.into(), bytes: m.working_set_bytes, trust: Trust::Trusted, note: None };
    Device {
        id: String::new(),
        name: m.name.clone(),
        vendor: match () {
            () if starts("Apple") => Vendor::Apple,
            () if starts("AMD") => Vendor::Amd,
            () if starts("Intel") => Vendor::Intel,
            () => Vendor::Other,
        },
        kind: if m.unified { DeviceKind::Integrated } else { DeviceKind::Discrete },
        pci: None,
        driver: None,
        memory: DeviceMemory {
            shared_with_ram: m.unified,
            usable_bytes: known.then_some(m.working_set_bytes),
            set_aside_bytes: 0,
            basis: known.then(|| source.into()),
            observations: if known { vec![seen] } else { vec![] },
        },
        // Without them the engines give most of the work back to the processor. On a virtual Mac text was
        // then 8 times slower than on the processor alone, and stable-diffusion.cpp made no picture.
        apis: if m.fast_matrices { vec!["metal".into()] } else { vec![] },
        cuda: None,
    }
}

fn gib(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
}

#[cfg(test)]
mod tests {
    use super::super::Heap;
    use super::*;

    const GIB: u64 = 1 << 30;

    fn heap(bytes: u64, device_local: bool) -> Heap {
        Heap { bytes, device_local, free_bytes: Some(bytes / 2) }
    }

    fn dx(
        vendor_id: u32,
        device_id: u32,
        luid: u64,
        dedicated: u64,
        shared: u64,
        integrated: bool,
    ) -> DxAdapter {
        DxAdapter {
            name: format!("Card {device_id:x}"),
            vendor_id,
            device_id,
            luid,
            software: false,
            integrated: Some(integrated),
            dedicated_bytes: dedicated,
            shared_bytes: shared,
            local_free_bytes: Some(1),
            shared_free_bytes: None,
        }
    }

    fn vk(
        vendor_id: u32,
        device_id: u32,
        luid: Option<u64>,
        kind: VulkanKind,
        heaps: Vec<Heap>,
    ) -> VulkanDevice {
        VulkanDevice {
            name: format!("Card {device_id:x}"),
            vendor_id,
            device_id,
            kind,
            luid,
            bus: None,
            translated: false,
            driver: None,
            heaps,
        }
    }

    fn smi(device_id: u32, bus: &str, total: Option<u64>) -> NvidiaGpu {
        NvidiaGpu {
            name: "NVIDIA".into(),
            device_id,
            bus: bus.into(),
            driver: "580.10".into(),
            total_bytes: total,
            free_bytes: total,
            generation: None,
        }
    }

    /// The values read from the reference laptop on 22 December 2026.
    fn laptop() -> Readings {
        let mut basic = dx(0x1414, 0x8c, 76832, 0, 9_556_658_012, false);
        basic.software = true;
        Readings {
            dx: vec![dx(0x8086, 0x7d55, 63854, 134_217_728, 9_556_658_012, true), basic],
            vulkan: vec![vk(
                0x8086,
                0x7d55,
                Some(63854),
                VulkanKind::Integrated,
                vec![heap(9_556_658_012, true)],
            )],
            registry: vec![
                RegistryAdapter {
                    name: "Intel(R) Arc(TM) Graphics".into(),
                    vendor_id: Some(0x8086),
                    device_id: Some(0x7d55),
                    driver: Some("32.0.101.8801".into()),
                    memory_bytes: None,
                    memory_bytes_32bit: Some(2_147_479_552),
                },
                RegistryAdapter {
                    name: "spacedesk Graphics Adapter".into(),
                    vendor_id: None,
                    device_id: None,
                    driver: None,
                    memory_bytes: None,
                    memory_bytes_32bit: None,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn the_laptop_gets_one_gpu_sized_from_vulkan() {
        let f = resolve(&laptop());
        assert_eq!(f.devices.len(), 1, "software and virtual adapters are left out");
        let d = &f.devices[0];
        assert_eq!((d.kind, d.vendor), (DeviceKind::Integrated, Vendor::Intel));
        assert_eq!(d.memory.usable_bytes, Some(9_556_658_012));
        assert_eq!(d.memory.basis.as_deref(), Some("vulkan.heap"));
        let wmi = d.memory.observations.iter().find(|o| o.source == "registry.memory_size").unwrap();
        assert_eq!((wmi.bytes, wmi.trust), (2_147_479_552, Trust::Rejected), "kept, and not believed");
        assert_eq!(f.warnings, []);
    }

    #[test]
    fn without_vulkan_the_laptop_is_still_sized_but_flagged_as_unusable() {
        let mut r = laptop();
        r.vulkan.clear();
        r.failures.push("Vulkan check failed: it stopped with exit code 1".into());
        let f = resolve(&r);
        assert_eq!(f.devices[0].memory.basis.as_deref(), Some("dxgi.dedicated_plus_shared"));
        let codes: Vec<_> = f.warnings.iter().map(|w| w.code.as_str()).collect();
        assert_eq!(codes, ["source_failed", "gpu_without_compute"]);
    }

    #[test]
    fn a_24_gb_card_beside_an_integrated_gpu_comes_first() {
        let mut r = laptop();
        r.dx.push(dx(NVIDIA, 0x2684, 7, 24 * GIB, 8 * GIB, false));
        // NVIDIA also lists borrowed RAM and a small window into its own memory.
        let heaps = vec![heap(24 * GIB, true), heap(8 * GIB, false), heap(GIB / 4, true)];
        r.vulkan.push(vk(NVIDIA, 0x2684, Some(7), VulkanKind::Discrete, heaps));
        r.nvidia.push(smi(0x2684, "0000:01:00.0", Some(24 * GIB - GIB / 100)));
        let f = resolve(&r);
        assert_eq!(f.devices.len(), 2);
        assert_eq!(f.devices[0].kind, DeviceKind::Discrete);
        assert_eq!(f.devices[0].memory.basis.as_deref(), Some("nvidia_smi.total"));
        assert_eq!(f.devices[0].apis, ["vulkan", "cuda"]);
        assert!(!f.devices[0].memory.shared_with_ram);
        assert_eq!(f.devices[1].vendor, Vendor::Intel);
        assert_eq!(f.warnings, []);
    }

    #[test]
    fn four_equal_cards_stay_four() {
        let mut r = Readings::default();
        for i in 0..4 {
            let bus = format!("0000:{:02x}:00.0", i + 1);
            let mut v = vk(NVIDIA, 0x2bb1, None, VulkanKind::Discrete, vec![heap(96 * GIB, true)]);
            v.bus = Some(bus.clone());
            r.vulkan.push(v);
            r.nvidia.push(smi(0x2bb1, &bus, Some(96 * GIB)));
        }
        let ids: Vec<_> = resolve(&r).devices.into_iter().map(|d| (d.id, d.apis.len())).collect();
        assert_eq!(ids, [("gpu0".into(), 2), ("gpu1".into(), 2), ("gpu2".into(), 2), ("gpu3".into(), 2)]);
        // Servers without a Vulkan driver only have nvidia-smi.
        r.vulkan.clear();
        let f = resolve(&r);
        assert_eq!(f.devices.len(), 4);
        assert!(f.warnings.iter().all(|w| w.code == "gpu_without_compute") && f.warnings.len() == 4);
    }

    #[test]
    fn one_card_seen_twice_is_counted_once() {
        // Two Vulkan drivers for one card, as with RADV and AMDVLK on Linux.
        let mut a = vk(0x1002, 0x744c, None, VulkanKind::Discrete, vec![heap(24 * GIB, true)]);
        a.bus = Some("0000:03:00.0".into());
        let mut b = a.clone();
        b.name = "Same card, other driver".into();
        let r = Readings { vulkan: vec![a, b], ..Default::default() };
        assert_eq!(resolve(&r).devices.len(), 1);

        // A second DXGI entry for the same GPU.
        let mut r = laptop();
        let mut copy = r.dx[0].clone();
        copy.luid = 999;
        r.dx.push(copy);
        assert_eq!(resolve(&r).devices.len(), 1);
    }

    #[test]
    fn memory_set_aside_by_firmware_is_kept_apart_from_ram() {
        // An AMD APU with 96 GB handed to the GPU in firmware settings.
        let r = Readings {
            dx: vec![dx(0x1002, 0x1586, 5, 96 * GIB, 16 * GIB, true)],
            vulkan: vec![vk(
                0x1002,
                0x1586,
                Some(5),
                VulkanKind::Integrated,
                vec![heap(16 * GIB, false), heap(96 * GIB, true)],
            )],
            ..Default::default()
        };
        let m = &resolve(&r).devices[0].memory;
        assert_eq!((m.usable_bytes, m.set_aside_bytes), (Some(112 * GIB), 96 * GIB));
    }

    #[test]
    fn trusted_sources_that_disagree_are_reported() {
        let r = Readings {
            dx: vec![dx(0x1002, 0x744c, 5, 16 * GIB, 8 * GIB, false)],
            vulkan: vec![vk(0x1002, 0x744c, Some(5), VulkanKind::Discrete, vec![heap(24 * GIB, true)])],
            ..Default::default()
        };
        let f = resolve(&r);
        assert_eq!(f.devices[0].memory.usable_bytes, Some(24 * GIB));
        assert_eq!(f.warnings[0].code, "memory_sources_disagree");
        assert!(f.warnings[0].message.contains("24.0 GiB") && f.warnings[0].message.contains("16.0 GiB"));
    }

    #[test]
    fn a_card_with_no_memory_reading_is_kept_and_flagged() {
        let r = Readings { nvidia: vec![smi(0x2342, "0009:01:00.0", None)], ..Default::default() };
        let f = resolve(&r);
        assert_eq!(f.devices[0].memory.usable_bytes, None);
        assert_eq!(f.warnings[0].code, "gpu_memory_unknown");
    }

    #[test]
    fn linux_cards_are_matched_by_address_and_driverless_ones_are_reported() {
        let card = |bus: &str, vendor_id, device_id, vram: Option<u64>| PciCard {
            bus: bus.into(),
            vendor_id,
            device_id,
            driver: None,
            vram_bytes: vram,
            borrowed_bytes: vram.map(|_| 16 * GIB),
        };
        let mut v = vk(0x1002, 0x744c, None, VulkanKind::Discrete, vec![heap(24 * GIB, true)]);
        v.bus = Some("0000:03:00.0".into());
        let r = Readings {
            vulkan: vec![v],
            pci: vec![
                card("0000:00:02.0", 0x8086, 0x7d55, None),
                card("0000:03:00.0", 0x1002, 0x744c, Some(24 * GIB)),
                card("0000:05:00.0", 0x1a03, 0x2000, None), // Server management graphics.
            ],
            ..Default::default()
        };
        let f = resolve(&r);
        assert_eq!(f.devices.len(), 2, "server management graphics are left out");
        let sources: Vec<_> = f.devices[0].memory.observations.iter().map(|o| o.source.as_str()).collect();
        assert_eq!(sources, ["vulkan.heap", "sysfs.vram"]);
        assert_eq!(
            (f.devices[1].name.as_str(), f.devices[1].kind),
            ("Intel GPU 8086:7d55", DeviceKind::Integrated)
        );
        assert!(f.warnings.iter().any(|w| w.code == "gpu_without_compute"));
    }

    /// As in the first run on an NVIDIA card, on 30 December 2026: three cards, two of them hidden.
    #[test]
    fn cards_that_the_nvidia_driver_does_not_list_are_not_blamed_on_the_driver() {
        let card = |bus: &str, device_id| PciCard {
            bus: bus.into(),
            vendor_id: NVIDIA,
            device_id,
            driver: Some("nvidia".into()),
            vram_bytes: None,
            borrowed_bytes: None,
        };
        let mut seen = smi(0x1b06, "0000:41:00.0", Some(11 * GIB));
        seen.generation = Some("6.1".into());
        let pci =
            vec![card("0000:0a:00.0", 0x1b06), card("0000:41:00.0", 0x1b06), card("0000:42:00.0", 0x1b38)];
        let f = resolve(&Readings { nvidia: vec![seen], pci: pci.clone(), ..Default::default() });
        let usable: Vec<_> = f.devices.iter().map(|d| d.memory.usable_bytes).collect();
        assert_eq!(usable, [Some(11 * GIB), None, None]);
        let codes: Vec<_> = f.warnings.iter().map(|w| w.code.as_str()).collect();
        assert_eq!(codes, ["gpu_no_access", "gpu_no_access"]);
        assert!(f.warnings.iter().all(|w| !w.message.contains("Installing")), "{:?}", f.warnings);

        // When the driver answers for none, it is the likely cause.
        let f = resolve(&Readings { pci, ..Default::default() });
        assert!(f.warnings.iter().any(|w| w.code == "gpu_without_compute"));
    }

    /// The size is from a log of a Mac with an M4 and 16 GB, see `fixtures/README.md`.
    #[test]
    fn a_mac_has_one_gpu_that_shares_the_memory() {
        let m = MetalDevice {
            name: "Apple M4".into(),
            unified: true,
            fast_matrices: true,
            working_set_bytes: 12_713_120_000,
        };
        let f = resolve(&Readings { metal: vec![m], ..Default::default() });
        let d = &f.devices[0];
        assert_eq!((d.id.as_str(), d.vendor, d.kind), ("gpu0", Vendor::Apple, DeviceKind::Integrated));
        assert_eq!((d.memory.usable_bytes, d.memory.set_aside_bytes), (Some(12_713_120_000), 0));
        assert_eq!((d.apis.as_slice(), f.warnings.len()), (&["metal".to_string()][..], 0));
    }

    /// As Backbone and stable-diffusion.cpp read it on a virtual Mac of GitHub, with macOS 26.7.3.
    #[test]
    fn the_gpu_of_a_virtual_mac_is_listed_and_not_used() {
        let m = MetalDevice {
            name: "Apple Paravirtual device".into(),
            unified: true,
            fast_matrices: false,
            working_set_bytes: 10_021_600_000,
        };
        let f = resolve(&Readings { metal: vec![m], ..Default::default() });
        assert!(f.devices[0].apis.is_empty());
        assert_eq!(f.warnings[0].code, "gpu_without_compute");
    }

    /// Every mix of sources that agree, disagree or say nonsense gives a list, and never a crash.
    #[test]
    fn nonsense_from_a_driver_does_not_end_the_program() {
        let sizes = [0, 1, 4 * GIB, 24 * GIB, u64::MAX - 1, u64::MAX];
        let mut start = 1u64;
        let mut pick = |n: usize| {
            start = start.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (start >> 33) as usize % n
        };
        for _ in 0..5000 {
            let mut r = Readings::default();
            for i in 0..pick(4) {
                let (vendor, device) = ([0, NVIDIA, 0x1002, 0x8086, u32::MAX][pick(5)], pick(2) as u32);
                let bus = ["", ":", "0000:01:00.0", "\u{e9}\u{e9}"][pick(4)];
                let kind = [VulkanKind::Integrated, VulkanKind::Discrete, VulkanKind::Other][pick(3)];
                let luid = [None, Some(0), Some(i as u64)][pick(3)];
                let heaps = (0..pick(4)).map(|_| heap(sizes[pick(6)], pick(2) == 0)).collect();
                let mut v = vk(vendor, device, luid, kind, heaps);
                v.bus = [None, Some(bus.to_string())][pick(2)].clone();
                r.vulkan.push(v);
                r.dx.push(dx(vendor, device, i as u64, sizes[pick(6)], sizes[pick(6)], pick(2) == 0));
                r.nvidia.push(smi(device, bus, [None, Some(sizes[pick(6)])][pick(2)]));
                let size = [None, Some(sizes[pick(6)])][pick(2)];
                r.pci.push(PciCard {
                    bus: bus.into(),
                    vendor_id: vendor,
                    device_id: device,
                    driver: None,
                    vram_bytes: size,
                    borrowed_bytes: size,
                });
            }
            let f = resolve(&r);
            let ids: std::collections::BTreeSet<_> = f.devices.iter().map(|d| &d.id).collect();
            assert_eq!(ids.len(), f.devices.len());
        }
    }

    #[test]
    fn a_machine_without_a_gpu_is_not_an_error() {
        let f = resolve(&Readings::default());
        assert!(f.devices.is_empty() && f.warnings.is_empty());
    }
}
