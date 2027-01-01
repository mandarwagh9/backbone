//! Through which interface the engines use the GPUs of a computer.
//!
//! Vulkan works with the cards of every maker. NVIDIA's CUDA also works where there is no Vulkan, as on
//! many servers, in containers and under WSL. Of the CUDA engines, each fits only some cards and
//! drivers. The rules here come from the build files of the pinned engines and from NVIDIA's
//! documentation. None of them has been tried on a real card.

use crate::usable;
use backbone_schemas::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Api {
    /// Metal on a Mac.
    Vulkan,
    /// The engine built with CUDA 12.
    Cuda12,
    /// The engine built with CUDA 13.
    Cuda13,
}

/// Two numbers with a dot, such as a chip generation or the start of a driver version.
type Number = (u32, u32);

/// What one CUDA engine needs.
struct Needs {
    /// It holds finished code for these generations, which works from this driver on.
    finished: &'static [Number],
    finished_driver: Number,
    /// For the others from this generation on, the driver has to finish the code itself. NVIDIA supports
    /// that only from the driver that came with the same version of CUDA.
    others_from: Number,
    others_driver: Number,
}

/// All CUDA engines for Linux were built on Ubuntu 24.04.
const CUDA_GLIBC: Number = (2, 38);

/// Drivers: https://docs.nvidia.com/cuda/cuda-toolkit-release-notes/ and
/// https://docs.nvidia.com/deploy/cuda-compatibility/minor-version-compatibility.html, read on
/// 24 December 2026. Generations: `ggml/src/ggml-cuda/CMakeLists.txt` of llama.cpp b13603, and
/// `.github/workflows/build.yml` of stable-diffusion.cpp master-1282.
fn needs(api: Api, os: &Os, ability: Ability) -> Option<Needs> {
    let windows = match os.family {
        OsFamily::Windows => true,
        OsFamily::Linux => false,
        _ => return None,
    };
    if os.glibc_before(CUDA_GLIBC) {
        return None;
    }
    let x86 = os.arch == "x86_64";
    match (api, ability) {
        // For pictures there is one CUDA engine. It holds code for every generation from 6.1 on.
        (Api::Cuda12, Ability::Image) => (windows && x86).then_some(Needs {
            finished: &[],
            finished_driver: (528, 33),
            others_from: (6, 1),
            others_driver: (528, 33),
        }),
        (_, Ability::Image) => None,
        // CUDA 13.5.
        (Api::Cuda13, _) => (x86 || os.arch == "aarch64").then_some(Needs {
            finished: &[(8, 6), (8, 9), (10, 3), (12, 0), (12, 1)],
            finished_driver: (580, 0),
            others_from: (7, 5),
            others_driver: (620, 0),
        }),
        // CUDA 12.4 on Windows and 12.8 on Linux.
        (Api::Cuda12, _) if x86 && windows => Some(Needs {
            finished: &[(8, 6), (8, 9)],
            finished_driver: (528, 33),
            others_from: (5, 0),
            others_driver: (551, 61),
        }),
        (Api::Cuda12, _) if x86 => Some(Needs {
            finished: &[(8, 6), (8, 9), (12, 0)],
            finished_driver: (525, 60),
            others_from: (5, 0),
            others_driver: (570, 26),
        }),
        _ => None,
    }
}

fn number(text: &str) -> Option<Number> {
    let mut parts = text.split('.').map(|p| p.parse().ok());
    Some((parts.next()??, parts.next()??))
}

/// The oldest driver with which an engine can use the card. `None` when no driver changes anything.
fn driver_for(d: &Device, os: &Os, ability: Ability, api: Api) -> Option<Number> {
    let needs = needs(api, os, ability)?;
    let generation = number(&d.cuda.as_ref()?.generation)?;
    match () {
        () if needs.finished.contains(&generation) => Some(needs.finished_driver),
        () if generation >= needs.others_from => Some(needs.others_driver),
        () => None,
    }
}

/// Whether the engine with this interface can use the device.
pub fn reaches(api: Api, d: &Device, os: &Os, ability: Ability) -> bool {
    if api == Api::Vulkan {
        return d.apis.iter().any(|a| a == "vulkan" || a == "metal");
    }
    let driver = d.cuda.as_ref().and_then(|c| number(&c.driver));
    driver_for(d, os, ability, api).is_some_and(|needed| driver >= Some(needed))
}

/// The interface for all graphics cards of a computer: the one that reaches the most memory. One
/// engine has to serve them all, because a model can be split over several cards.
///
/// CUDA wins a tie. On five of the six cards that are in both of llama.cpp's lists it reads a prompt 11
/// to 53% faster than Vulkan, and on the sixth equally fast. Both write at about the same speed
/// (https://github.com/ggml-org/llama.cpp/discussions/15013 and 10879, read on 24 December 2026). For
/// pictures there are no such numbers.
pub fn api(p: &Profile, ability: Ability) -> Api {
    let memory = |api: &Api| -> u64 {
        let cards = p.devices.iter().filter(|d| d.kind == DeviceKind::Discrete);
        let reached = cards.filter(|d| reaches(*api, d, &p.os, ability));
        reached.filter_map(|d| d.memory.usable_bytes).fold(0, u64::saturating_add)
    };
    // The last one wins a tie.
    let best = [Api::Vulkan, Api::Cuda12, Api::Cuda13].into_iter().max_by_key(memory).expect("not empty");
    if memory(&best) == 0 { Api::Vulkan } else { best }
}

/// Shown wherever a model is planned for an NVIDIA card. The one run was on 30 December 2026.
pub const NEW_ON_NVIDIA: &str = "Backbone has run on two NVIDIA cards so far, a GTX 1080 Ti and a Tesla T4. A model may fail to load, or be slower than it should.";

/// Why a card that offers no interface for the engines is not used.
pub fn why_not_ready(d: &Device, p: &Profile) -> String {
    let name = &d.name;
    let listed = |d: &Device| d.apis.iter().any(|a| a == "cuda");
    match d.vendor {
        Vendor::Nvidia if listed(d) => format!(
            "{name} is not used yet, because its driver offers no Vulkan, and for CUDA Backbone needs the generation of the chip, which it did not get. A newer NVIDIA driver changes that, unless BACKBONE_NO_CUDA is set."
        ),
        Vendor::Nvidia if p.devices.iter().any(listed) => format!(
            "{name} is not used, because NVIDIA's driver did not list it. It may be hidden on purpose, belong to a virtual machine, or be too old for this driver."
        ),
        _ => format!(
            "{name} is not used yet, because its driver does not offer Vulkan, which the engines run on. A graphics driver with Vulkan changes that."
        ),
    }
}

/// What the owner of NVIDIA cards should know, with the label first.
pub fn nvidia_notes(p: &Profile) -> Vec<String> {
    let mut notes: Vec<String> = Vec::new();
    let mut add = |note: String| {
        // Equal cards need one note.
        if !notes.contains(&note) {
            notes.push(note);
        }
    };
    for d in p.devices.iter().filter(|d| d.vendor == Vendor::Nvidia) {
        let name = &d.name;
        if usable(d, p, Ability::Text) {
            add(NEW_ON_NVIDIA.into());
            if !usable(d, p, Ability::Image) {
                add(format!(
                    "Pictures cannot use {name} here, because the engine for them needs Vulkan, and the driver does not offer it. NVIDIA's full graphics driver includes Vulkan. Drivers installed only for computing often leave it out."
                ));
            }
            continue;
        }
        let Some(cuda) = &d.cuda else { continue };
        let vulkan = reaches(Api::Vulkan, d, &p.os, Ability::Text);
        let wanted = [Api::Cuda12, Api::Cuda13].map(|a| driver_for(d, &p.os, Ability::Text, a));
        let reachable = [Api::Cuda12, Api::Cuda13].iter().any(|a| reaches(*a, d, &p.os, Ability::Text));
        add(match wanted.into_iter().flatten().min() {
            _ if vulkan || reachable => {
                format!(
                    "{name} is not used, because no single engine works with all graphics cards in this computer, and the other cards have more memory."
                )
            }
            Some((major, minor)) => {
                // In whole numbers, which is how NVIDIA names its drivers.
                let from = if minor == 0 { major } else { major + 1 };
                let driver = &cuda.driver;
                match number(driver) {
                    Some(_) => format!(
                        "{name} is not used yet, because its driver {driver} is too old for the engines. A newer NVIDIA driver, from {from} on, changes that."
                    ),
                    None => format!(
                        "{name} is not used, because Backbone cannot read the version of its driver, {driver:?}. The engines need {from} or newer."
                    ),
                }
            }
            None if p.os.glibc_before(CUDA_GLIBC) => format!(
                "{name} is not used, because the engines for it need a newer Linux, with glibc 2.38 as in Ubuntu 24.04 and Debian 13, and its driver does not offer Vulkan."
            ),
            None => {
                format!(
                    "{name} is not used, because the engines have no CUDA code for a chip this old, and its driver does not offer Vulkan."
                )
            }
        });
    }
    notes
}
