//! Finds out what a machine has, and keeps every source's answer.
//!
//! The probe knows nothing about models. It never fails as a whole: a source that cannot be read
//! becomes a warning in the profile, and the rest carries on.

pub mod gpu;
mod host;

pub use gpu::{init, nvidia_memory_used};

use backbone_schemas::{Cpu, Document, LiveState, Origin, Os, Profile, Ram, Warning};
use std::path::{Path, PathBuf};

/// The machine apart from its GPUs.
#[derive(Debug, Clone)]
pub struct Host {
    pub os: Os,
    pub cpu: Cpu,
    pub ram: Ram,
    pub warnings: Vec<Warning>,
}

/// Reads the operating system, CPU and RAM.
pub fn host() -> Host {
    host::read()
}

/// A machine's hardware, and what is free on it right now.
#[derive(Debug, Clone)]
pub struct Detection {
    pub profile: Profile,
    pub live: LiveState,
}

/// Reads everything. `model_dir` picks the drive to measure and does not have to exist yet.
pub fn detect(model_dir: &Path) -> Detection {
    let host = host::read();
    let found = gpu::resolve(&gpu::read());
    let mut warnings = host.warnings;
    warnings.extend(found.warnings);
    Detection {
        live: LiveState {
            ram_available_bytes: free_ram().unwrap_or(0),
            disk_free_bytes: free_disk(model_dir),
            device_free_bytes: found.free_bytes,
        },
        profile: Profile {
            schema: Profile::SCHEMA.into(),
            origin: Origin::Detected { probe_version: env!("CARGO_PKG_VERSION").into() },
            os: host.os,
            cpu: host.cpu,
            ram: host.ram,
            devices: found.devices,
            warnings,
        },
    }
}

/// RAM that programs could use now without swapping.
pub fn free_ram() -> Option<u64> {
    host::ram_available()
}

/// Free space on the drive that holds `dir`, which does not have to exist yet.
pub fn free_disk(dir: &Path) -> Option<u64> {
    existing_ancestor(dir).and_then(|dir| host::disk_free(&dir))
}

/// Where the folders of this computer begin: `/`, or each drive on Windows.
pub fn roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    return host::drives();
    #[cfg(not(windows))]
    vec!["/".into()]
}

fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    // A relative path has no drive of its own until it is made absolute.
    let path = std::path::absolute(path).ok()?;
    path.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf)
}

fn warning(code: &str, message: impl Into<String>) -> Warning {
    Warning { code: code.into(), message: message.into() }
}
