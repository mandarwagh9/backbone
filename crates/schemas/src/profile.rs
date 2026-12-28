//! What the probe found on a machine.
//!
//! A profile holds facts only. Safety reserves and choices belong to the planner. It must never
//! hold a hostname, username, serial number or device UUID, so that people can attach one to a
//! public issue.

use crate::Document;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Profile {
    pub schema: String,
    pub origin: Origin,
    pub os: Os,
    pub cpu: Cpu,
    pub ram: Ram,
    pub devices: Vec<Device>,
    #[serde(default)]
    pub warnings: Vec<Warning>,
}

impl Document for Profile {
    const SCHEMA: &'static str = "backbone.profile/1";
}

/// Whether a profile was read from a machine or written by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Origin {
    Detected { probe_version: String },
    Simulated { note: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Os {
    pub family: OsFamily,
    /// Version string from the system, for example `10.0.26300`.
    pub version: Option<String>,
    /// Rust architecture name, for example `x86_64`.
    pub arch: String,
    /// On Linux the version of the C library, for example `2.39`. Programs built for a newer one do not
    /// start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glibc: Option<String>,
}

impl Os {
    /// Whether the C library is older than a program needs. An unknown one is not.
    pub fn glibc_before(&self, needed: (u32, u32)) -> bool {
        let mut numbers = self.glibc.as_deref().unwrap_or_default().split('.').map(|n| n.parse::<u32>().ok());
        let Some(Some(major)) = numbers.next() else { return false };
        (major, numbers.next().flatten().unwrap_or(0)) < needed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OsFamily {
    Windows,
    Linux,
    Macos,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Cpu {
    pub name: String,
    pub physical_cores: Option<u32>,
    pub logical_cores: u32,
    /// Physical cores of the fastest type, on CPUs that mix core types. `None` when all cores are
    /// alike or the system does not say.
    #[serde(default)]
    pub performance_cores: Option<u32>,
    /// Instruction sets that matter for inference, such as `avx2`.
    #[serde(default)]
    pub features: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Ram {
    /// RAM the operating system can use, which is a little less than what is installed. Inside a
    /// container with a memory limit, it is that limit.
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Device {
    /// Stable within one profile, for example `gpu0`.
    pub id: String,
    pub name: String,
    pub vendor: Vendor,
    pub kind: DeviceKind,
    pub pci: Option<PciId>,
    pub driver: Option<String>,
    pub memory: DeviceMemory,
    /// Compute interfaces that answered for this device, such as `vulkan` or `cuda`. An entry
    /// here does not prove that an engine can run a model on it.
    #[serde(default)]
    pub apis: Vec<String>,
    /// For NVIDIA cards whose driver answered. It decides which engine can use the card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cuda: Option<Cuda>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Cuda {
    /// In NVIDIA's own numbers, such as `580.95.05`. Windows has other numbers for the same driver.
    pub driver: String,
    /// NVIDIA's "compute capability", the generation of the chip. Blackwell is `12.0`.
    pub generation: String,
    /// Where the card sits, such as `0000:01:00.0`. Equal cards are told apart by it.
    pub bus: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Vendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    Qualcomm,
    Other,
}

impl Vendor {
    pub fn from_pci_vendor(id: u32) -> Vendor {
        match id {
            0x10de => Vendor::Nvidia,
            0x1002 | 0x1022 => Vendor::Amd,
            0x8086 => Vendor::Intel,
            0x106b => Vendor::Apple,
            0x5143 | 0x4d4f4351 => Vendor::Qualcomm,
            _ => Vendor::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// Uses system RAM.
    Integrated,
    /// Has its own memory.
    Discrete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PciId {
    pub vendor: u32,
    pub device: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeviceMemory {
    pub shared_with_ram: bool,
    /// The figure the probe settled on, before any safety reserve. `None` means that no source
    /// could be believed.
    pub usable_bytes: Option<u64>,
    /// Integrated GPUs only: the part of `usable_bytes` that firmware set aside for the GPU. The
    /// system does not count it in [`Ram::total_bytes`].
    #[serde(default)]
    pub set_aside_bytes: u64,
    /// Which observation `usable_bytes` came from.
    pub basis: Option<String>,
    /// Every reading, including the ones that were not believed.
    pub observations: Vec<Observation>,
}

/// One source's answer to "how much memory does this device have?"
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Observation {
    /// For example `vulkan.heap` or `wmi.adapter_ram`.
    pub source: String,
    pub bytes: u64,
    pub trust: Trust,
    /// Why the reading was or was not believed.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// A direct reading that can be used for sizing.
    Trusted,
    /// Useful for spotting a conflict. Never used for sizing while a trusted reading exists.
    CrossCheck,
    /// Known to be wrong or meaningless for this device.
    Rejected,
}

/// Something the user or a maintainer should know about the detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Warning {
    /// Stable identifier, for example `memory_sources_disagree`.
    pub code: String,
    pub message: String,
}

/// Space to leave on the drive, so that a download never fills it. The planner and the store share
/// it, so that no plan holds a download that the store refuses.
pub const DISK_RESERVE: u64 = 1 << 30;

/// What is free at this moment. Read just before a launch and kept out of saved profiles.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LiveState {
    pub ram_available_bytes: u64,
    /// Free space on the drive that holds the models.
    pub disk_free_bytes: Option<u64>,
    /// Free memory per device id, for devices that report it.
    #[serde(default)]
    pub device_free_bytes: BTreeMap<String, u64>,
}
