//! Installs the inference engines and runs them as child processes.

mod child;
pub mod diffusion;
mod install;
pub mod llama;

pub use install::{Archive, Release};

use std::{
    path::{Path, PathBuf},
    process::ExitStatus,
};

/// CUDA would list the fastest card first, and Backbone counts equal cards by their address.
const CUDA_ORDER: (&str, &str) = ("CUDA_DEVICE_ORDER", "PCI_BUS_ID");

/// Without this, Windows shows a message box when an engine cannot start, and Backbone would wait
/// for someone to close it. Engines inherit the setting.
pub fn no_message_boxes() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Diagnostics::Debug::{
            GetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode, THREAD_ERROR_MODE,
        };
        // SAFETY: these take and return plain numbers.
        unsafe {
            let now = THREAD_ERROR_MODE(GetErrorMode());
            SetErrorMode(now | SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        }
    }
}

/// Why an engine ended, in words where Backbone knows them.
fn ended(program: &Path, status: ExitStatus) -> String {
    // STATUS_DLL_NOT_FOUND
    if cfg!(windows) && status.code() == Some(0xC000_0135_u32 as i32) {
        // The driver installs this one, and the engine for pictures does not start without it.
        let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
        let driver = system.join("System32").join("nvcuda.dll");
        if program.with_file_name("ggml-cuda.dll").is_file() && !driver.is_file() {
            return "NVIDIA's driver is missing or incomplete. Install the current one from \
                    https://www.nvidia.com/drivers and try again"
                .into();
        }
        return "a system file is missing, most likely the Microsoft Visual C++ runtime. Install it \
                from https://aka.ms/vs/17/release/vc_redist.x64.exe and try again"
            .into();
    }
    status.to_string()
}

/// Why an engine did not list the graphics cards.
fn no_devices(program: &Path, e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::TimedOut => format!(
            "the engine could not list the graphics cards ({e}). The graphics driver may be stuck. Try again, or restart the computer"
        ),
        _ => format!("{}: {e}", program.display()),
    }
}

/// Finds the engine's names for cards. `cards` are the names of all cards in the hardware profile
/// that an engine can use, `wanted` are positions in that list, and `found` is what the engine
/// lists. `None` when one is missing.
///
/// Equal cards are told apart by their order, which is the best that both sides offer.
pub fn match_devices(wanted: &[usize], cards: &[&str], found: &[(String, String)]) -> Option<Vec<String>> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let find = |&i: &usize| {
        let name = cards[i];
        let nth = cards[..i].iter().filter(|c| same(c, name)).count();
        let equal: Vec<_> = found.iter().filter(|(_, n)| same(n, name)).collect();
        if !equal.is_empty() {
            return Some(equal.get(nth)?.0.clone());
        }
        // Windows, `nvidia-smi` and Vulkan can spell one name in different ways. Accept another
        // name from the same maker, when it cannot belong to any other card.
        let unknown: Vec<_> = found
            .iter()
            .filter(|(_, n)| maker(n) == maker(name) && !cards.iter().any(|c| same(c, n)))
            .collect();
        let missing: Vec<_> = cards
            .iter()
            .filter(|c| maker(c) == maker(name) && !found.iter().any(|(_, n)| same(c, n)))
            .collect();
        let clear = unknown.len() == missing.len()
            && unknown.iter().all(|(_, n)| same(n, &unknown[0].1))
            && missing.iter().all(|c| same(c, name));
        clear.then(|| unknown[nth].0.clone())
    };
    wanted.iter().map(find).collect()
}

/// The maker, by the words that it puts into the names of its cards.
fn maker(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    let has = |word: &str| name.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == word);
    [
        ("nvidia", &["nvidia", "geforce", "rtx", "gtx", "quadro", "tesla"][..]),
        ("amd", &["amd", "ati", "radeon"]),
        ("intel", &["intel", "arc", "iris"]),
        ("qualcomm", &["qualcomm", "adreno"]),
        ("apple", &["apple"]),
    ]
    .into_iter()
    .find(|(_, words)| words.iter().any(|w| has(w)))
    .map(|(maker, _)| maker)
}

/// Adds the end of an engine's log to a message.
fn last_lines(log: &Path, message: &str) -> String {
    let log = std::fs::read(log).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    let last = lines[lines.len().saturating_sub(5)..].join("\n  ");
    format!("{message}. The engine's last lines:\n  {last}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_missing_runtime_is_explained() {
        use std::os::windows::process::ExitStatusExt;
        let dir = std::env::temp_dir().join(format!("backbone-ended-{}", std::process::id()));
        let why = |code| ended(&dir.join("sd-cli.exe"), ExitStatus::from_raw(code));
        assert!(why(0xC000_0135).contains("Visual C++ runtime"));
        assert_eq!(why(1), "exit code: 1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ggml-cuda.dll"), "").unwrap();
        let with_cuda = why(0xC000_0135);
        std::fs::remove_dir_all(&dir).unwrap();
        // On a computer with the driver, something else is missing.
        if !std::path::Path::new(r"C:\Windows\System32\nvcuda.dll").exists() {
            assert!(with_cuda.contains("NVIDIA's driver"), "{with_cuda}");
        }
    }

    #[test]
    fn cards_are_matched_by_name_and_used_once() {
        let found = own(&[("Vulkan0", "Intel iGPU"), ("Vulkan1", "RTX 3090"), ("Vulkan2", "RTX 3090")]);
        let cards = ["rtx 3090", "RTX 3090", "Intel iGPU"];
        let matched = |wanted: &[usize]| match_devices(wanted, &cards, &found).unwrap();
        assert_eq!(matched(&[0, 1]), ["Vulkan1", "Vulkan2"]);
        assert_eq!(matched(&[1]), ["Vulkan2"], "the second of two equal cards");
        assert_eq!(matched(&[2]), ["Vulkan0"]);
        // The engine lists only one of the two.
        assert_eq!(match_devices(&[0, 1], &cards, &found[..2]), None);
        assert_eq!(match_devices(&[0], &cards, &[]), None);
    }

    #[test]
    fn another_spelling_is_accepted_only_from_the_same_maker() {
        let found = own(&[("Vulkan0", "Intel(R) Arc(TM) Graphics"), ("Vulkan1", "NVIDIA GeForce RTX 3090")]);
        let one = |cards: &[&str]| match_devices(&[0], cards, &found);
        assert_eq!(one(&["GeForce RTX 3090"]).unwrap(), ["Vulkan1"]);
        assert_eq!(one(&["GeForce RTX 3090", "Intel Arc"]).unwrap(), ["Vulkan1"]);
        assert_eq!(one(&["Arc", "GeForce RTX 3090"]).unwrap(), ["Vulkan0"]);
        assert_eq!(one(&["AMD Radeon RX 7900 XTX"]), None);
        // Two cards from one maker, and it is not clear which one the engine lists.
        assert_eq!(one(&["Tesla T4", "GeForce RTX 3090"]), None);
        // This one is known to be the other card.
        assert_eq!(one(&["Tesla T4", "NVIDIA GeForce RTX 3090"]), None);
        let pair = own(&[("Vulkan0", "NVIDIA RTX 3090"), ("Vulkan1", "NVIDIA RTX 3090")]);
        assert_eq!(match_devices(&[1], &["RTX 3090", "RTX 3090"], &pair).unwrap(), ["Vulkan1"]);
    }

    fn own(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }
}
