//! Asks Metal, Apple's graphics interface, for the GPUs of a Mac.

use super::MetalDevice;
use objc2_metal::{MTLCopyAllDevices, MTLDevice, MTLGPUFamily};

// Apple asks programs without windows to link this, or Metal may name no GPU.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {}

pub fn read() -> Result<Vec<MetalDevice>, String> {
    let all = MTLCopyAllDevices();
    Ok(all
        .iter()
        .map(|d| MetalDevice {
            name: d.name().to_string(),
            unified: d.hasUnifiedMemory(),
            fast_matrices: d.supportsFamily(MTLGPUFamily::Apple7),
            working_set_bytes: d.recommendedMaxWorkingSetSize(),
        })
        .collect())
}
