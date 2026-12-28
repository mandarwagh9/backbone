//! stable-diffusion.cpp, through its `sd-cli` program. It loads the model, makes one image and ends.

use crate::{
    Archive, Release,
    child::{self, Tied},
    ended, last_lines, no_devices,
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant, SystemTime},
};

/// How long the engine may print nothing before it counts as stuck. A step of the largest model on a
/// slow processor takes many minutes.
const SILENCE: Duration = Duration::from_secs(60 * 60);

/// These builds use the GPU through Vulkan (Metal on a Mac) and hold CPU code as well. Hashes are
/// the ones GitHub publishes for the release.
pub const RELEASE: Release = Release {
    name: "stable-diffusion.cpp",
    version: "master-1282-96eeca1",
    licence: "MIT, https://github.com/leejet/stable-diffusion.cpp/blob/master/LICENSE",
    base_url: "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1282-96eeca1",
    archives: ARCHIVES,
    // The largest is the one for Windows.
    unpacked: 130 << 20,
    cuda: false,
    macos: (26, 0),
    glibc: (2, 38),
    program: "sd-cli",
};

/// For NVIDIA cards, with NVIDIA's own libraries, which have a licence of their own. There is none for
/// Linux.
pub const CUDA12: Release = Release {
    version: "master-1282-96eeca1-cuda12",
    licence: "MIT, https://github.com/leejet/stable-diffusion.cpp/blob/master/LICENSE, with NVIDIA's CUDA libraries, https://docs.nvidia.com/cuda/eula/",
    archives: if cfg!(all(windows, target_arch = "x86_64")) {
        &[
            (
                "sd-master-96eeca1-bin-win-cuda12-x64.zip",
                450_309_156,
                "dd602403ad2b1fd9a10971ddf87d6e21a7c5e3aaa756379d66620bac013eb639",
            ),
            (
                "cudart-sd-bin-win-cu12-x64.zip",
                563_452_046,
                "fe20366827d357c00797eebb58244dddab7fd9a348d70090c3871004c320f38d",
            ),
        ]
    } else {
        &[]
    },
    unpacked: 1340 << 20,
    cuda: true,
    ..RELEASE
};

const ARCHIVES: &[Archive] = if cfg!(all(windows, target_arch = "x86_64")) {
    &[(
        "sd-master-96eeca1-bin-win-vulkan-x64.zip",
        32_809_092,
        "d485f1439d70c6f2d7a768e2e69206281e591fc448da7da2cca22a8b23ac1550",
    )]
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    &[(
        "sd-master-96eeca1-bin-Linux-Ubuntu-24.04-x86_64-vulkan.zip",
        48_714_199,
        "41b110fb4f4f5c5fbea606f2fdebca290f786f496052ac6f8776733da2a8e188",
    )]
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    &[(
        "sd-master-96eeca1-bin-Darwin-macOS-26.7.3-arm64.zip",
        48_797_770,
        "d247ca790ed680ae6c802e9b7817fcbc4d6c681647337ebcfc96b2fa86248923",
    )]
} else {
    &[]
};

pub struct Job {
    /// Complete model in one file.
    pub model: Option<PathBuf>,
    /// Or its parts.
    pub diffusion_model: Option<PathBuf>,
    pub text_encoder: Option<PathBuf>,
    pub vae: Option<PathBuf>,
    /// The engine's own device name, from [`devices`]. `None` means the CPU.
    pub device: Option<String>,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub guidance: f64,
    pub seed: u32,
    pub prompt: String,
    /// The ending decides the format: `.png`, `.jpg` or `.webp`.
    pub output: PathBuf,
}

/// Where the engine is. `done` counts finished steps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stage {
    /// Loading files and reading the description.
    Loading,
    Drawing {
        done: u32,
        total: u32,
    },
    /// Turning the result into pixels. `total` is 0 when this is done in one go.
    Finishing {
        done: u32,
        total: u32,
    },
}

impl Stage {
    pub fn order(&self) -> u8 {
        match self {
            Stage::Loading => 0,
            Stage::Drawing { .. } => 1,
            Stage::Finishing { .. } => 2,
        }
    }
}

/// How long each stage took.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Times {
    pub loading: Duration,
    pub drawing: Duration,
    pub finishing: Duration,
}

impl Times {
    pub fn total(&self) -> Duration {
        self.loading + self.drawing + self.finishing
    }
}

/// GPUs that the engine can use, as `(engine name, product name)`.
pub fn devices(program: &Path) -> Result<Vec<(String, String)>, String> {
    devices_within(program, child::DEVICES_LIMIT)
}

/// As [`devices`], with another time limit.
pub fn devices_within(program: &Path, limit: Duration) -> Result<Vec<(String, String)>, String> {
    let (status, out) =
        child::output(plain(program).arg("--list-devices"), limit).map_err(|e| no_devices(program, &e))?;
    if !status.success() {
        return Err(format!("stable-diffusion.cpp could not start: {}", ended(program, status)));
    }
    Ok(parse_devices(&String::from_utf8_lossy(&out)))
}

/// One `name<TAB>description` per line. The CPU is listed too.
fn parse_devices(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| l.trim().split_once('\t'))
        .filter(|(id, _)| !id.starts_with("CPU"))
        .map(|(id, name)| (id.into(), name.into()))
        .collect()
}

fn arguments(j: &Job, prompt: &Path) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut add = |name: &str, value: String| a.extend([name.to_string(), value]);
    let files = [
        ("--model", &j.model),
        ("--diffusion-model", &j.diffusion_model),
        ("--llm", &j.text_encoder),
        ("--vae", &j.vae),
    ];
    for (name, path) in files {
        if let Some(p) = path {
            add(name, p.display().to_string());
        }
    }
    add("--backend", j.device.clone().unwrap_or("cpu".into()));
    add("--width", j.width.to_string());
    add("--height", j.height.to_string());
    add("--steps", j.steps.to_string());
    add("--cfg-scale", j.guidance.to_string());
    add("--seed", j.seed.to_string());
    add("--output", j.output.display().to_string());
    add("--prompt-file", prompt.display().to_string());
    // Left alone, the engine times two ways of calculating at every start and takes the faster one. On
    // the reference laptop that went both ways, and each way draws a slightly different picture from the
    // same seed. This one needs less memory: with FLUX.2 klein 4B at 1024x1024 the other one took 5 GiB
    // within 8 seconds and was stopped at 0.2 GiB free, and this one left 1.7 GiB. At 512x512, where
    // both fit, the other one drew in 24 s and this one in 29 s. The engine takes this one by itself on
    // the processor, on Apple's GPUs and on newer NVIDIA and AMD cards.
    add("--attn-type", "flash".into());
    // The same for another part of the work, which it times only with Vulkan.
    if j.device.as_ref().is_some_and(|d| d.starts_with("Vulkan")) {
        add("--conv-direct", "off".into());
    }
    // Turning a large result into pixels in one go took 13 GiB for 1024x1024 with FLUX.2 klein 4B on
    // the reference laptop. In tiles it took under 1 GiB.
    if j.width * j.height > 512 * 512 {
        a.push("--vae-tiling".into());
    }
    // Someone who shares a picture should not share the prompt without knowing.
    a.push("--disable-image-metadata".into());
    a
}

fn plain(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.env(crate::CUDA_ORDER.0, crate::CUDA_ORDER.1);
    c
}

fn command(program: &Path, job: &Job, prompt: &Path) -> Command {
    let mut c = plain(program);
    c.args(arguments(job, prompt));
    // With tiles, this release copies the finished picture from the GPU without waiting. On the
    // reference laptop parts of it were still missing and stayed black in 12 of 41 pictures, and in
    // none of 38 with this setting.
    c.env("GGML_VK_DISABLE_ASYNC", "1");
    c
}

/// The description of a picture in a file, because every program on the computer can read the command
/// line of another. Only this user can read the file, and it is gone when this is dropped.
struct Description(PathBuf);

impl Description {
    const START: &str = "description-";
    /// The engine reads the file in its first seconds. An older one is left from a Backbone that was
    /// ended in just that moment.
    const OLD: Duration = Duration::from_secs(60 * 60);

    fn write(dir: &Path, text: &str) -> io::Result<Description> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        for entry in fs::read_dir(dir)?.flatten() {
            let written = entry.metadata().and_then(|m| m.modified()).ok();
            let age = written.and_then(|t| SystemTime::now().duration_since(t).ok());
            if entry.file_name().to_string_lossy().starts_with(Self::START)
                && age.is_some_and(|a| a > Self::OLD)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("{}{}-{count}.txt", Self::START, std::process::id()));
        // Left by a program that had the same number.
        let _ = fs::remove_file(&path);
        let mut new = fs::OpenOptions::new();
        new.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
        let mut file = new.open(&path)?;
        let description = Description(path);
        file.write_all(text.as_bytes())?;
        Ok(description)
    }
}

impl Drop for Description {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The engine has read its arguments, and with them the description, when it names the model.
fn description_is_read(log: &str) -> bool {
    log.contains("Detected model family")
}

/// Whether the engine would put a number into this name, as in `picture-%03d.png`. It then saves the
/// picture under another name, and there is no way to turn that off.
fn gets_a_number(name: &str) -> bool {
    name.split('%').skip(1).any(|rest| {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        digits <= 3 && rest[digits..].starts_with('d')
    })
}

/// Reads the stage from what the engine has printed so far. `steps` is the number asked for.
fn stage(log: &str, steps: u32) -> Stage {
    let mut stage = Stage::Loading;
    // The engine redraws its progress line after a carriage return.
    for line in log.split(['\r', '\n']) {
        if line.contains("sampling started") {
            stage = Stage::Drawing { done: 0, total: steps };
        } else if line.contains("sample completed") {
            stage = Stage::Finishing { done: 0, total: 0 };
        } else if let Some((now, of)) = steps_done(line) {
            stage = match stage {
                Stage::Loading => Stage::Loading,
                Stage::Drawing { .. } => Stage::Drawing { done: now, total: of },
                Stage::Finishing { .. } => Stage::Finishing { done: now, total: of },
            };
        }
    }
    stage
}

/// Reads `  |====>     | 12/49 -   1.07s/it - ETA 00:41`. Lines about loading files give MB/s.
fn steps_done(line: &str) -> Option<(u32, u32)> {
    let (_, rest) = line.trim_start().strip_prefix('|')?.rsplit_once('|')?;
    let (count, speed) = rest.split_once(" - ")?;
    if !speed.contains("s/it") && !speed.contains("it/s") {
        return None;
    }
    let (done, total) = count.trim().split_once('/')?;
    let (done, total) = (done.parse().ok()?, total.parse().ok()?);
    (done <= total).then_some((done, total))
}

/// Makes one image. Calls `on_progress` several times a second with the stage and the time so far,
/// and stops when it returns false.
/// Returns the times, including loading the model.
pub fn generate(
    program: &Path,
    job: &Job,
    log: &Path,
    on_progress: &mut dyn FnMut(Stage, Duration) -> bool,
) -> Result<Times, String> {
    generate_within(program, job, log, SILENCE, on_progress)
}

/// As [`generate`], with another limit for how long the engine may print nothing.
pub fn generate_within(
    program: &Path,
    job: &Job,
    log: &Path,
    silence: Duration,
    on_progress: &mut dyn FnMut(Stage, Duration) -> bool,
) -> Result<Times, String> {
    let name = job.output.display().to_string();
    if gets_a_number(&name) {
        return Err(format!(
            "{name}: the engine would replace the part from % to d with a number. Choose another name"
        ));
    }
    let in_log = |e: std::io::Error| format!("{}: {e}", log.display());
    if let Some(dir) = log.parent() {
        fs::create_dir_all(dir).map_err(in_log)?;
    }
    let output = fs::File::create(log).map_err(in_log)?;
    let start = Instant::now();
    let beside_log = log.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let description = Description::write(beside_log, &job.prompt)
        .map_err(|e| format!("the description could not be saved for the engine: {e}"))?;
    let mut c = command(program, job, &description.0);
    let mut description = Some(description);
    c.stdin(Stdio::null()).stdout(output.try_clone().map_err(in_log)?).stderr(output);
    let mut process = Tied::spawn(&mut c).map_err(|e| format!("{}: {e}", program.display()))?;
    // When drawing and finishing began.
    let mut began = [None; 2];
    let mut read_at = None;
    // How much the engine had printed at the last look, and how long it has been silent. Added up in
    // short pieces, so that the time while the computer slept does not count.
    let (mut length, mut silent, mut looked_at) = (0, Duration::ZERO, start);
    let status = loop {
        // Before reading the log, so that the last lines are not missed.
        let ended = process.ended();
        if ended.is_some() || read_at.is_none_or(|t: Instant| t.elapsed() > Duration::from_millis(100)) {
            read_at = Some(Instant::now());
            let printed = fs::read(log).unwrap_or_default();
            silent += looked_at.elapsed().min(Duration::from_secs(1));
            looked_at = Instant::now();
            if printed.len() != length {
                (length, silent) = (printed.len(), Duration::ZERO);
            } else if silent > silence && ended.is_none() {
                let seconds = silence.as_secs();
                return Err(last_lines(log, &format!("the engine has been stuck for {seconds} seconds")));
            }
            let printed = String::from_utf8_lossy(&printed);
            if description_is_read(&printed) {
                drop(description.take());
            }
            let now = stage(&printed, job.steps);
            let elapsed = start.elapsed();
            for time in &mut began[..now.order().into()] {
                time.get_or_insert(elapsed);
            }
            if !on_progress(now, elapsed) && ended.is_none() {
                return Err("the image was stopped".into());
            }
        }
        match ended {
            Some(status) => break status,
            None => thread::sleep(Duration::from_millis(20)),
        }
    };
    // The engine can report success without a file, so both are checked.
    if !status.success() || !job.output.is_file() {
        return Err(last_lines(log, &format!("no image was made ({})", crate::ended(program, status))));
    }
    let total = start.elapsed();
    let finishing = began[1].unwrap_or(total);
    let drawing = began[0].unwrap_or(finishing);
    Ok(Times { loading: drawing, drawing: finishing - drawing, finishing: total - finishing })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_list_is_read() {
        // Printed by this release on the reference laptop.
        let text = "Vulkan0\tIntel(R) Arc(TM) Graphics\nCPU\tIntel(R) Core(TM) Ultra 5 125H\n";
        assert_eq!(parse_devices(text), [("Vulkan0".into(), "Intel(R) Arc(TM) Graphics".into())]);
    }

    #[test]
    fn progress_is_read_from_the_log() {
        // Printed by this release on the reference laptop, shortened.
        let log = concat!(
            "\r  |######    | 251/298 -   1.43GB/s\x1b[K",
            "\r  |##########| 298/298 -   1.45GB/s\x1b[K\r\n",
            "[I] sampling started: method=euler, steps=4 --- sampling.cpp:59\n",
            "\r  |##########| 8/8 -   1.07GB/s\x1b[K\r\n",
            "\r  |==>       | 1/4 -  11.22s/it - ETA 00:33\x1b[K",
            "\r  |==========| 4/4 -   6.97s/it\x1b[K\r\n",
            "[I] sample completed in 32.12 s --- executor.cpp:22\n",
            "\r  |==>       | 12/49 -   9.71it/s\x1b[K",
            "\r  |===>      | 13/49 - ",
        );
        let after = |text: &str| stage(&log[..log.find(text).unwrap()], 4);
        assert_eq!(after("[I] sampling"), Stage::Loading);
        assert_eq!(after("\r  |==>       | 1/4"), Stage::Drawing { done: 0, total: 4 });
        assert_eq!(after("\r  |==========| 4/4"), Stage::Drawing { done: 1, total: 4 });
        assert_eq!(after("\r  |==>       | 12/49"), Stage::Finishing { done: 0, total: 0 });
        assert_eq!(stage(log, 4), Stage::Finishing { done: 12, total: 49 }, "half a line does not count");
    }

    #[test]
    fn a_model_in_parts_names_each_part() {
        let mut j = Job {
            model: None,
            diffusion_model: Some("d.gguf".into()),
            text_encoder: Some("t.gguf".into()),
            vae: Some("v.safetensors".into()),
            device: None,
            width: 1024,
            height: 1024,
            steps: 4,
            guidance: 1.0,
            seed: 7,
            prompt: "--help me".into(),
            output: "o.png".into(),
        };
        let file = Path::new("d.txt");
        let line = arguments(&j, file).join(" ");
        assert!(
            line.starts_with("--diffusion-model d.gguf --llm t.gguf --vae v.safetensors --backend cpu"),
            "{line}"
        );
        assert!(line.contains("--steps 4 --cfg-scale 1 --seed 7"), "{line}");
        assert!(line.contains("--prompt-file d.txt ") && !line.contains("help me"), "{line}");
        assert!(line.ends_with(" --vae-tiling --disable-image-metadata"), "{line}");
        let waits =
            command(Path::new("sd-cli"), &j, file).get_envs().any(|(k, _)| k == "GGML_VK_DISABLE_ASYNC");
        assert!(waits, "pictures get black lines without it");
        j.device = Some("Vulkan1".into());
        assert!(arguments(&j, file).join(" ").contains("--backend Vulkan1"));
        (j.width, j.height) = (512, 512);
        assert!(!arguments(&j, file).join(" ").contains("--vae-tiling"));
    }

    /// Otherwise the same seed gives another picture from one start to the next.
    #[test]
    fn the_engine_has_no_choice_between_two_ways_of_calculating() {
        let mut j = Job {
            model: Some("m.gguf".into()),
            diffusion_model: None,
            text_encoder: None,
            vae: None,
            device: None,
            width: 512,
            height: 512,
            steps: 1,
            guidance: 1.0,
            seed: 7,
            prompt: "a fox".into(),
            output: "o.png".into(),
        };
        let mut line = |device: Option<&str>| {
            j.device = device.map(String::from);
            arguments(&j, Path::new("d.txt")).join(" ")
        };
        for device in [None, Some("Vulkan0"), Some("CUDA0"), Some("MTL0")] {
            assert!(line(device).contains("--attn-type flash"), "{device:?}");
        }
        assert!(line(Some("Vulkan0")).contains("--conv-direct off"));
        // Here the engine decides by the card alone, and the faster way must stay possible.
        assert!(!line(Some("CUDA0")).contains("--conv-direct"));
    }

    #[test]
    fn names_that_the_engine_would_change_are_known() {
        for name in ["%d.png", "a-%03d.png", "C:/100%d/a.png", "50%-%2d.png"] {
            assert!(gets_a_number(name), "{name}");
        }
        for name in ["a.png", "100%.png", "50% dog.png", "a%0123d.png", "%", "é%é.png"] {
            assert!(!gets_a_number(name), "{name}");
        }
    }

    #[test]
    fn a_description_leaves_no_file_behind() {
        let dir = std::env::temp_dir().join(format!("backbone-description-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("description-1-0.txt");
        fs::write(&old, "left over").unwrap();
        let two_hours_ago = SystemTime::now() - 2 * Description::OLD;
        fs::File::options().write(true).open(&old).unwrap().set_modified(two_hours_ago).unwrap();
        let of_another = dir.join("description-2-0.txt");
        fs::write(&of_another, "in use").unwrap();
        let text = "ein Fuchs, \"क\"\nim Schnee";
        let description = Description::write(&dir, text).unwrap();
        assert_eq!(fs::read_to_string(&description.0).unwrap(), text);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&description.0).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let (gone, kept) = (!old.exists(), of_another.exists());
        drop(description);
        let left = fs::read_dir(&dir).unwrap().count();
        fs::remove_dir_all(&dir).unwrap();
        assert!(gone && kept);
        assert_eq!(left, 1);
    }

    /// Written after the engine's source code, which names the GPUs of a Mac this way.
    #[test]
    fn the_gpu_of_a_mac_is_found_by_its_name() {
        let found = parse_devices("MTL0\tApple M4\nCPU\tApple M4\n");
        assert_eq!(crate::match_devices(&[0], &["Apple M4"], &found).unwrap(), ["MTL0"]);
    }
}
