//! GPU detection. Each source is read on its own and kept as it was. [`resolve`] then merges the
//! readings without touching the system.

mod isolate;
#[cfg(target_os = "macos")]
mod metal;
mod nvidia;
mod resolve;
#[cfg(any(target_os = "linux", test))]
mod sysfs;
#[cfg(any(windows, target_os = "linux"))]
mod vulkan;
#[cfg(windows)]
mod windows;

pub use isolate::init;
#[cfg(target_os = "macos")]
pub(crate) use isolate::run;
pub use nvidia::memory_used as nvidia_memory_used;
pub use resolve::{Found, resolve};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VulkanDevice {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub kind: VulkanKind,
    pub luid: Option<u64>,
    pub bus: Option<String>,
    pub translated: bool,
    pub driver: Option<String>,
    pub heaps: Vec<Heap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VulkanKind {
    Integrated,
    Discrete,
    Cpu,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Heap {
    pub bytes: u64,
    pub device_local: bool,
    pub free_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DxAdapter {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub luid: u64,
    pub software: bool,
    pub integrated: Option<bool>,
    pub dedicated_bytes: u64,
    pub shared_bytes: u64,
    pub local_free_bytes: Option<u64>,
    pub shared_free_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegistryAdapter {
    pub name: String,
    pub vendor_id: Option<u32>,
    pub device_id: Option<u32>,
    pub driver: Option<String>,
    pub memory_bytes: Option<u64>,
    pub memory_bytes_32bit: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NvidiaGpu {
    pub name: String,
    pub device_id: u32,
    pub bus: String,
    pub driver: String,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// NVIDIA's "compute capability". Old drivers do not give it.
    pub generation: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PciCard {
    /// Address such as `0000:01:00.0`.
    pub bus: String,
    pub vendor_id: u32,
    pub device_id: u32,
    /// Kernel driver in charge, if any.
    pub driver: Option<String>,
    pub vram_bytes: Option<u64>,
    /// System RAM the GPU may borrow.
    pub borrowed_bytes: Option<u64>,
}

/// A GPU as Metal describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetalDevice {
    pub name: String,
    /// Shares its memory with the processor, as in every Mac with an Apple chip.
    pub unified: bool,
    /// Has the matrix operations that the engines are written for, as every Apple chip since the M1.
    pub fast_matrices: bool,
    /// The most that a program should use at a time. It follows the limit that a person can set with
    /// `iogpu.wired_limit_mb`.
    pub working_set_bytes: u64,
}

/// What the graphics driver says, read in a process of its own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Driver {
    vulkan: Vec<VulkanDevice>,
    metal: Vec<MetalDevice>,
}

/// Everything the sources said, before any judgement.
#[derive(Debug, Clone, Default)]
pub struct Readings {
    pub dx: Vec<DxAdapter>,
    pub vulkan: Vec<VulkanDevice>,
    pub metal: Vec<MetalDevice>,
    pub registry: Vec<RegistryAdapter>,
    pub nvidia: Vec<NvidiaGpu>,
    pub pci: Vec<PciCard>,
    /// Sources that should have answered and did not.
    pub failures: Vec<String>,
}

pub fn read() -> Readings {
    // The two child processes take the longest, so they run side by side.
    let (driver, nvidia) = std::thread::scope(|s| {
        let nvidia = s.spawn(nvidia::read);
        (isolate::driver(), nvidia.join())
    });
    let mut r = Readings {
        // Most machines have no nvidia-smi, so its absence is not a failure.
        nvidia: nvidia.ok().and_then(Result::ok).unwrap_or_default(),
        ..Default::default()
    };
    let failures = &mut r.failures;
    let driver = driver.unwrap_or_else(|e| {
        failures.push(e);
        Driver::default()
    });
    (r.vulkan, r.metal) = (driver.vulkan, driver.metal);
    #[cfg(windows)]
    {
        r.dx = windows::dx_adapters().unwrap_or_else(|e| {
            failures.push(e);
            vec![]
        });
        r.registry = windows::registry_adapters().unwrap_or_else(|e| {
            failures.push(e);
            vec![]
        });
    }
    #[cfg(target_os = "linux")]
    {
        r.pci = sysfs::read(std::path::Path::new("/sys/bus/pci/devices"));
    }
    r
}

fn driver_in_process() -> Result<Driver, String> {
    #[cfg(any(windows, target_os = "linux"))]
    return Ok(Driver { vulkan: vulkan::read()?, ..Default::default() });
    #[cfg(target_os = "macos")]
    return Ok(Driver { metal: metal::read()?, ..Default::default() });
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    return Ok(Driver::default());
}
