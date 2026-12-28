//! Systems without a probe yet. Everything is reported as unknown.

use super::Cores;
use std::path::Path;

pub fn os_version() -> Option<String> {
    None
}
pub fn cpu_name() -> Option<String> {
    None
}
pub fn cores() -> Cores {
    Cores::default()
}
pub fn ram_total() -> Option<u64> {
    None
}
pub fn ram_available() -> Option<u64> {
    None
}
pub fn disk_free(_: &Path) -> Option<u64> {
    None
}
