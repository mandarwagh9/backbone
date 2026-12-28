//! macOS host readings from the system's own `sysctl` program. The parsing is plain text work, so its
//! tests run everywhere, on output recorded from a virtual Mac.

use super::Cores;

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use crate::gpu::run;
    use std::{process::Command, sync::OnceLock, time::Duration};

    /// Prints every value below the given names. A name that one Mac lacks would be an error, so only
    /// names are asked for that all of them have.
    fn sysctl(names: &[&str]) -> Option<String> {
        run(Command::new("/usr/sbin/sysctl").args(names), Duration::from_secs(5)).ok()
    }

    /// What does not change while Backbone runs.
    fn fixed() -> &'static str {
        static TEXT: OnceLock<String> = OnceLock::new();
        TEXT.get_or_init(|| sysctl(&["hw", "machdep.cpu", "kern.osproductversion"]).unwrap_or_default())
    }

    pub fn os_version() -> Option<String> {
        value(fixed(), "kern.osproductversion").map(str::to_string)
    }
    pub fn cpu_name() -> Option<String> {
        value(fixed(), "machdep.cpu.brand_string").map(str::to_string)
    }
    pub fn cores() -> Cores {
        parse_cores(fixed())
    }
    pub fn ram_total() -> Option<u64> {
        number(fixed(), "hw.memsize")
    }
    pub fn ram_available() -> Option<u64> {
        parse_available(fixed(), &sysctl(&["vm"])?)
    }
}
#[cfg(target_os = "macos")]
pub use {super::unix::disk_free, system::*};

/// Reads a line such as `hw.memsize: 7516192768`.
fn value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let line = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))?;
    Some(line.trim()).filter(|v| !v.is_empty())
}

fn number(text: &str, name: &str) -> Option<u64> {
    value(text, name)?.parse().ok()
}

fn parse_cores(text: &str) -> Cores {
    let count = |name| number(text, name).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
    // Level 0 is the fastest. Intel Macs have no levels.
    let mixed = count("hw.nperflevels").is_some_and(|n| n > 1);
    Cores {
        physical: count("hw.physicalcpu"),
        logical: count("hw.logicalcpu"),
        performance: count("hw.perflevel0.physicalcpu").filter(|_| mixed),
    }
}

/// Free pages, and those that macOS gives up when programs need the room: files that it keeps in
/// memory, and what programs have marked as not needed. Linux counts `MemAvailable` in the same way.
fn parse_available(hw: &str, vm: &str) -> Option<u64> {
    let pages = number(vm, "vm.page_free_count")?
        + number(vm, "vm.page_pageable_external_count").unwrap_or(0)
        + number(vm, "vm.page_purgeable_count").unwrap_or(0);
    Some(pages * number(hw, "hw.pagesize")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// See `fixtures/README.md` for where it was recorded.
    const RECORDED: &str = include_str!("../../../../fixtures/recorded/sysctl-macos-26.7.3-virtual-m1.txt");

    #[test]
    fn a_recorded_mac_is_read() {
        assert_eq!(value(RECORDED, "kern.osproductversion"), Some("26.7.3"));
        assert_eq!(value(RECORDED, "machdep.cpu.brand_string"), Some("Apple M1 (Virtual)"));
        assert_eq!(number(RECORDED, "hw.memsize"), Some(7 << 30));
        let cores = Cores { physical: Some(3), logical: Some(3), performance: None };
        assert_eq!(parse_cores(RECORDED), cores, "one kind of core");
        // 16,612 free, 236,613 with files and 1,087 not needed, of 16 KiB each.
        assert_eq!(parse_available(RECORDED, RECORDED), Some(254_312 * 16_384));
    }

    #[test]
    fn names_are_not_mixed_up_and_missing_ones_are_unknown() {
        let text = "hw.memsize_usable: 5\nhw.memsize: 6\nhw.physicalcpu_max: 9\nhw.pagesize:\n";
        assert_eq!(number(text, "hw.memsize"), Some(6));
        assert_eq!(value(text, "hw.pagesize"), None);
        assert_eq!(parse_cores(text), Cores::default());
        assert_eq!(parse_available(text, "vm.page_free_count: 1"), None);
        assert_eq!(parse_available(RECORDED, ""), None);
    }

    /// Written by hand after Apple's description of the names, for a chip with 10 fast and 4 slow cores.
    #[test]
    fn fast_cores_are_counted_apart() {
        let text = "hw.nperflevels: 2\nhw.physicalcpu: 14\nhw.logicalcpu: 14\nhw.perflevel0.physicalcpu: 10\n\
                    hw.perflevel1.physicalcpu: 4\n";
        let cores = Cores { physical: Some(14), logical: Some(14), performance: Some(10) };
        assert_eq!(parse_cores(text), cores);
    }
}
