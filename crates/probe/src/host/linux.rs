//! Linux host readings from `/proc`. The parsing is plain text work, so its tests run everywhere.

use super::Cores;
use std::{collections::HashSet, fs::read_to_string, path::Path};

#[cfg(target_os = "linux")]
mod system {
    use super::*;

    pub fn os_version() -> Option<String> {
        read_to_string("/proc/sys/kernel/osrelease").ok().map(|s| s.trim().to_string())
    }

    pub fn cpu_name() -> Option<String> {
        parse_cpu_name(&read_to_string("/proc/cpuinfo").ok()?)
    }

    pub fn cores() -> Cores {
        read_to_string("/proc/cpuinfo").map(|t| parse_cores(&t)).unwrap_or_default()
    }

    pub fn ram_total() -> Option<u64> {
        let total = parse_meminfo(&read_to_string("/proc/meminfo").ok()?, "MemTotal")?;
        Some(container_limits().into_iter().map(|(max, _)| max).fold(total, u64::min))
    }

    pub fn ram_available() -> Option<u64> {
        let free = parse_meminfo(&read_to_string("/proc/meminfo").ok()?, "MemAvailable")?;
        Some(container_limits().into_iter().map(|(max, used)| max.saturating_sub(used)).fold(free, u64::min))
    }

    fn container_limits() -> Vec<(u64, u64)> {
        let groups = read_to_string("/proc/self/cgroup").unwrap_or_default();
        let mut all = limits(Path::new("/sys/fs/cgroup"), &parse_cgroup(&groups).unwrap_or_default());
        if let Some(group) = parse_old_cgroup(&groups) {
            all.extend(limits(Path::new("/sys/fs/cgroup/memory"), &group));
        }
        all
    }
}
#[cfg(target_os = "linux")]
pub use {super::unix::disk_free, system::*};

/// Memory limits that apply to a group, as (limit, in use). A container is stopped by the kernel
/// when it goes over its limit, however much RAM the machine has.
fn limits(root: &Path, group: &str) -> Vec<(u64, u64)> {
    let number = |p: &Path| read_to_string(p).ok()?.trim().parse::<u64>().ok();
    root.join(group)
        .ancestors()
        .take_while(|d| d.starts_with(root))
        .filter_map(|d| {
            // The file says "max" when there is no limit, which does not parse as a number.
            // The second names are those of version 1.
            let either = |new, old| number(&d.join(new)).or_else(|| number(&d.join(old)));
            let max = either("memory.max", "memory.limit_in_bytes")?;
            let current = either("memory.current", "memory.usage_in_bytes")?;
            let files = read_to_string(d.join("memory.stat")).map_or(0, |t| parse_file_cache(&t));
            Some((max, current.saturating_sub(files)))
        })
        .collect()
}

/// Bytes of files that the kernel keeps in memory and drops when programs need the room. A model
/// that was loaded twice counts as active, so both lists matter. `MemAvailable` counts both too.
fn parse_file_cache(stat: &str) -> u64 {
    let sum = |names: [&str; 2]| {
        let lines = stat.lines().filter_map(|l| l.split_once(' ')).filter(|(name, _)| names.contains(name));
        lines.filter_map(|(_, bytes)| bytes.trim().parse::<u64>().ok()).reduce(u64::saturating_add)
    };
    // On version 1 the plain names leave out the groups inside this one, and its use counts them.
    sum(["total_active_file", "total_inactive_file"]).or(sum(["active_file", "inactive_file"])).unwrap_or(0)
}

fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (key, value) = line.split_once(':')?;
    (key.trim() == name).then(|| value.trim())
}

fn parse_meminfo(text: &str, name: &str) -> Option<u64> {
    let value = text.lines().find_map(|l| field(l, name))?;
    value.strip_suffix("kB")?.trim().parse::<u64>().ok().map(|kib| kib * 1024)
}

/// Path of this process's group, without the leading slash, on cgroup version 2.
fn parse_cgroup(text: &str) -> Option<String> {
    let path = text.lines().find_map(|l| l.strip_prefix("0::/"))?;
    // A path that climbs out of the container's own view cannot be followed.
    (!path.contains("..")).then(|| path.to_string())
}

/// The same on version 1, where memory has a tree of its own.
fn parse_old_cgroup(text: &str) -> Option<String> {
    let path = text.lines().find_map(|l| {
        let (kinds, path) = l.split_once(':')?.1.split_once(":/")?;
        kinds.split(',').any(|k| k == "memory").then_some(path)
    })?;
    (!path.contains("..")).then(|| path.to_string())
}

fn parse_cpu_name(text: &str) -> Option<String> {
    // x86 says "model name". Many ARM kernels give no name at all.
    text.lines().find_map(|l| field(l, "model name")).filter(|n| !n.is_empty()).map(str::to_string)
}

fn parse_cores(text: &str) -> Cores {
    let mut logical = 0;
    let mut physical = HashSet::new();
    let mut socket = "0";
    for line in text.lines() {
        if field(line, "processor").is_some() {
            logical += 1;
            socket = "0";
        } else if let Some(id) = field(line, "physical id") {
            socket = id;
        } else if let Some(id) = field(line, "core id") {
            physical.insert((socket, id));
        }
    }
    Cores {
        physical: (!physical.is_empty()).then_some(physical.len() as u32),
        logical: (logical > 0).then_some(logical),
        performance: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_is_read_in_kib() {
        let text = "MemTotal:       16373112 kB\nMemFree:          200000 kB\nMemAvailable:    2507776 kB\n";
        assert_eq!(parse_meminfo(text, "MemTotal"), Some(16_373_112 * 1024));
        assert_eq!(parse_meminfo(text, "MemAvailable"), Some(2_507_776 * 1024));
        assert_eq!(parse_meminfo(text, "Missing"), None);
        assert_eq!(parse_meminfo("MemTotal: lots", "MemTotal"), None);
    }

    #[test]
    fn the_cgroup_path_is_found() {
        assert_eq!(
            parse_cgroup("0::/system.slice/app.service\n").as_deref(),
            Some("system.slice/app.service")
        );
        assert_eq!(parse_cgroup("0::/\n").as_deref(), Some(""));
        assert_eq!(parse_cgroup("12:memory:/old\n"), None);
        assert_eq!(parse_cgroup("0::/../..\n"), None);
    }

    /// The numbers follow a container with a limit of 800 MiB after it has read large files.
    #[test]
    fn files_kept_in_memory_do_not_count_as_used() {
        let root = std::env::temp_dir().join(format!("backbone-cgroup-{}", std::process::id()));
        let inner = root.join("machine.slice/box");
        std::fs::create_dir_all(&inner).unwrap();
        let write = |dir: &Path, name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write(&inner, "memory.max", "838860800\n");
        write(&inner, "memory.current", "825798656\n");
        let stat = "anon 286720\nfile 820000000\nshmem 4096\ninactive_anon 286720\nactive_anon 0\n\
                    inactive_file 600000000\nactive_file 220000000\nslab_reclaimable 900000\n";
        write(&inner, "memory.stat", stat);
        // A group above it without a limit, and one whose memory.stat is missing.
        write(inner.parent().unwrap(), "memory.max", "max\n");
        write(inner.parent().unwrap(), "memory.current", "900000000\n");
        write(&root, "memory.max", "2000000000\n");
        write(&root, "memory.current", "900000000\n");
        let found = limits(&root, "machine.slice/box");
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [(838_860_800, 5_798_656), (2_000_000_000, 900_000_000)]);
    }

    /// The older kind of groups, as in Docker on Ubuntu 20.04 or RHEL 8. The container sees its own
    /// group at the top, and its path from outside does not exist there.
    #[test]
    fn a_limit_of_the_older_kind_counts_too() {
        let root = std::env::temp_dir().join(format!("backbone-cgroup1-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write("memory.limit_in_bytes", "4294967296\n");
        write("memory.usage_in_bytes", "3000000000\n");
        write(
            "memory.stat",
            "active_file 5\ninactive_file 5\ntotal_active_file 900000000\ntotal_inactive_file 1100000000\n",
        );
        let group = parse_old_cgroup("12:cpu,cpuacct:/docker/ab\n9:memory:/docker/ab\n0::/x\n").unwrap();
        assert_eq!(group, "docker/ab");
        let found = limits(&root, &group);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [(4_294_967_296, 1_000_000_000)]);
        assert_eq!(parse_old_cgroup("0::/\n"), None);
    }

    #[test]
    fn hyperthreads_and_sockets_are_counted_apart() {
        // Two sockets, one core each, two threads per core. Core ids repeat across sockets.
        let cpu = |n: u32, socket: u32| {
            format!("processor\t: {n}\nmodel name\t: Test CPU\nphysical id\t: {socket}\ncore id\t\t: 0\n\n")
        };
        let text = [cpu(0, 0), cpu(1, 0), cpu(2, 1), cpu(3, 1)].concat();
        assert_eq!(parse_cores(&text), Cores { physical: Some(2), logical: Some(4), performance: None });
        assert_eq!(parse_cpu_name(&text).as_deref(), Some("Test CPU"));
    }

    #[test]
    fn arm_cpuinfo_without_core_ids_leaves_physical_unknown() {
        let text = "processor\t: 0\nBogoMIPS\t: 48.00\n\nprocessor\t: 1\nBogoMIPS\t: 48.00\n";
        assert_eq!(parse_cores(text), Cores { physical: None, logical: Some(2), performance: None });
        assert_eq!(parse_cpu_name(text), None);
    }
}
