//! The Linux kernel's list of PCI graphics devices. It includes cards whose driver is missing.

use super::PciCard;
use std::{fs, path::Path};

/// `root` is `/sys/bus/pci/devices`, or a copy of its layout in tests.
pub fn read(root: &Path) -> Vec<PciCard> {
    let Ok(entries) = fs::read_dir(root) else { return vec![] };
    let mut cards: Vec<PciCard> = entries
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let text = |name: &str| fs::read_to_string(dir.join(name)).ok().map(|s| s.trim().to_string());
            let hex = |name: &str| u32::from_str_radix(text(name)?.strip_prefix("0x")?, 16).ok();
            // PCI class 03 is display controllers.
            (hex("class")? >> 16 == 0x03).then_some(())?;
            Some(PciCard {
                bus: e.file_name().to_string_lossy().to_lowercase(),
                vendor_id: hex("vendor")?,
                device_id: hex("device")?,
                driver: fs::read_link(dir.join("driver"))
                    .ok()
                    .and_then(|l| Some(l.file_name()?.to_string_lossy().into_owned())),
                // Only the amdgpu driver has these two.
                vram_bytes: text("mem_info_vram_total").and_then(|s| s.parse().ok()),
                borrowed_bytes: text("mem_info_gtt_total").and_then(|s| s.parse().ok()),
            })
        })
        .collect();
    cards.sort_by(|a, b| a.bus.cmp(&b.bus));
    cards
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_devices_are_read_and_others_skipped() {
        let root = std::env::temp_dir().join(format!("backbone-sysfs-{}", std::process::id()));
        // Colons are not allowed in Windows file names, so this test uses plain ones.
        let device = |name: &str, files: &[(&str, &str)]| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            for (file, text) in files {
                fs::write(dir.join(file), text).unwrap();
            }
        };
        let amd = [
            ("class", "0x030000\n"),
            ("vendor", "0x1002\n"),
            ("device", "0x744c\n"),
            ("mem_info_vram_total", "25753026560\n"),
        ];
        device("b", &amd);
        device("a", &[("class", "0x030200\n"), ("vendor", "0x10de\n"), ("device", "0x2bb1\n")]);
        device("network", &[("class", "0x020000\n"), ("vendor", "0x8086\n"), ("device", "0x1533\n")]);
        device("broken", &[("class", "nonsense")]);

        let cards = read(&root);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(cards.iter().map(|c| c.bus.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!((cards[1].vram_bytes, cards[0].vram_bytes), (Some(25_753_026_560), None));
        assert_eq!(read(Path::new("no-such-folder")), []);
    }
}
