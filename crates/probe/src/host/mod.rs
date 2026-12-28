#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(any(target_os = "macos", test))]
mod macos;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod other;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
use other as platform;
#[cfg(windows)]
use windows as platform;

use crate::{Host, warning};
use backbone_schemas::{Cpu, Os, OsFamily, Ram};

#[cfg(windows)]
pub use platform::drives;
pub use platform::{disk_free, ram_available};

/// Core counts, where the system reports them.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Cores {
    physical: Option<u32>,
    logical: Option<u32>,
    performance: Option<u32>,
}

pub fn read() -> Host {
    let mut warnings = Vec::new();
    let cores = platform::cores();
    let logical_cores = cores.logical.unwrap_or_else(|| {
        warnings.push(warning("cpu_cores_unknown", "The system did not report its CPU core layout."));
        std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
    });
    let name = platform::cpu_name().unwrap_or_else(|| {
        warnings.push(warning("cpu_name_unknown", "The system did not report a CPU name."));
        "Unknown CPU".into()
    });
    let total_bytes = platform::ram_total().unwrap_or_else(|| {
        warnings.push(warning(
            "ram_unknown",
            "The amount of RAM could not be read, so only the smallest models can be suggested.",
        ));
        0
    });
    Host {
        os: Os {
            family: match std::env::consts::OS {
                "windows" => OsFamily::Windows,
                "linux" => OsFamily::Linux,
                "macos" => OsFamily::Macos,
                _ => OsFamily::Other,
            },
            version: platform::os_version(),
            arch: std::env::consts::ARCH.into(),
            glibc: glibc(),
        },
        cpu: Cpu {
            name,
            physical_cores: cores.physical,
            logical_cores,
            performance_cores: cores.performance,
            features: cpu_features(),
        },
        ram: Ram { total_bytes },
        warnings,
    }
}

fn glibc() -> Option<String> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        // SAFETY: the function takes nothing and returns a fixed, null-terminated string.
        let version = unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) };
        version.to_str().ok().map(String::from)
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    None
}

/// Instruction sets that inference engines build separate code for.
fn cpu_features() -> Vec<String> {
    let mut found = Vec::new();
    #[cfg(target_arch = "x86_64")]
    {
        macro_rules! check {
            ($($name:tt),*) => { $(if std::is_x86_feature_detected!($name) { found.push($name.to_string()); })* };
        }
        check!("sse4.2", "avx", "avx2", "fma", "f16c", "avxvnni", "avx512f", "avx512vnni", "avx512bf16");
    }
    #[cfg(target_arch = "aarch64")]
    {
        macro_rules! check {
            ($($name:tt),*) => { $(if std::arch::is_aarch64_feature_detected!($name) { found.push($name.to_string()); })* };
        }
        check!("neon", "dotprod", "i8mm", "sve");
    }
    found
}
