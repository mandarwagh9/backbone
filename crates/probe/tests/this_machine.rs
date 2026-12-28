//! Runs against whatever machine the tests are on, so it checks relations and not exact values.

use backbone_probe::{detect, free_disk, host};
use std::path::Path;

#[test]
fn host_readings_are_plausible() {
    let h = host();
    assert!(h.warnings.is_empty(), "{:?}", h.warnings);
    assert!(h.ram.total_bytes > 1 << 30);
    assert_ne!(h.cpu.name, "Unknown CPU");
    let physical = h.cpu.physical_cores.expect("physical cores");
    assert!(physical >= 1 && physical <= h.cpu.logical_cores);
    if let Some(fast) = h.cpu.performance_cores {
        assert!(fast >= 1 && fast < physical);
    }
}

#[test]
fn a_folder_that_does_not_exist_yet_still_has_a_drive() {
    let dir = std::env::temp_dir().join("backbone-no-such-folder").join("models");
    assert!(free_disk(&dir).unwrap() > 0);
    assert!(free_disk(Path::new("models/not-created")).unwrap() > 0);
}

#[test]
fn detection_is_repeatable_and_consistent() {
    let first = detect(&std::env::temp_dir());
    let second = detect(&std::env::temp_dir());
    assert_eq!(first.profile, second.profile, "a profile must not hold anything that changes by itself");
    assert!(first.live.ram_available_bytes > 0);
    assert!(first.live.ram_available_bytes < first.profile.ram.total_bytes);
    for d in &first.profile.devices {
        if let (Some(free), Some(all)) = (first.live.device_free_bytes.get(&d.id), d.memory.usable_bytes) {
            assert!(*free <= all, "{} reports more free memory than it has", d.name);
        }
    }
}

#[test]
fn a_profile_holds_no_personal_names() {
    use backbone_schemas::Document;
    let json = detect(&std::env::temp_dir()).profile.to_json().to_lowercase();
    for variable in ["USERNAME", "USER", "COMPUTERNAME", "HOSTNAME"] {
        if let Ok(value) = std::env::var(variable) {
            assert!(value.is_empty() || !json.contains(&value.to_lowercase()), "profile contains {variable}");
        }
    }
}
