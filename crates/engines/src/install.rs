//! Fetches a pinned engine build and unpacks it.

use backbone_schemas::{Os, OsFamily};
use backbone_store::{Progress, Remote, Store};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// How long to try to give an unpacked engine its name. A virus scanner opens new programs for a
/// moment, and Windows does not rename a folder while a file in it is open.
const RENAME_LIMIT: Duration = Duration::from_secs(20);

/// The start of the names of folders that are not complete yet.
const UNPACKING: &str = "unpacking-";

/// A build that Backbone was written against. Nothing updates itself: a new version is a change to
/// this source code.
#[derive(Debug, Clone, Copy)]
pub struct Release {
    pub name: &'static str,
    pub version: &'static str,
    pub licence: &'static str,
    pub base_url: &'static str,
    /// What to fetch for this operating system and processor. The first holds the program, and the
    /// files of the others go beside it. Empty when there is no build.
    pub archives: &'static [Archive],
    /// Space for the unpacked files.
    pub unpacked: u64,
    /// Uses NVIDIA cards through CUDA, and no others.
    pub cuda: bool,
    /// The oldest macOS that the programs in the archive were built for, as their headers say.
    pub macos: (u32, u32),
    /// The oldest C library on Linux that the programs start with, from the symbols they use.
    pub glibc: (u32, u32),
    /// The program to run, without `.exe`.
    pub program: &'static str,
}

/// Name, size and SHA-256.
pub type Archive = (&'static str, u64, &'static str);

impl Release {
    /// The size of the download.
    pub fn bytes(&self) -> u64 {
        self.archives.iter().map(|a| a.1).sum()
    }

    /// Bytes still to fetch, without what an interrupted attempt has left.
    pub fn missing_bytes(&self, engines: &Path) -> u64 {
        if self.installed(engines).is_some() { 0 } else { self.bytes() }
    }

    /// The most space that installing takes: the archives and what they hold are there together.
    pub fn room(&self) -> u64 {
        self.bytes() + self.unpacked
    }

    fn folder(&self, engines: &Path) -> PathBuf {
        engines.join(format!("{}-{}", self.name, self.version))
    }

    /// The program, if this version is installed.
    pub fn installed(&self, engines: &Path) -> Option<PathBuf> {
        find(&self.folder(engines), &format!("{}{}", self.program, env::consts::EXE_SUFFIX), 3)
    }

    /// Why this engine cannot run on a system, if it cannot.
    pub fn runs_on(&self, os: &Os) -> Result<(), String> {
        let name = self.name;
        if self.archives.is_empty() {
            return Err(format!("there is no {name} build for {} on {}", env::consts::OS, env::consts::ARCH));
        }
        if os.glibc_before(self.glibc) {
            let (major, minor) = self.glibc;
            let systems =
                if minor > 36 { "Ubuntu 24.04 and Debian 13" } else { "Ubuntu 22.04 and Debian 12" };
            let has = os.glibc.as_deref().unwrap_or_default();
            return Err(format!(
                "{name} needs a newer Linux, with glibc {major}.{minor} as in {systems}, and this one has {has}"
            ));
        }
        let version = os.version.as_deref().filter(|_| os.family == OsFamily::Macos);
        let mut numbers = version.unwrap_or_default().split('.').map(|n| n.parse::<u32>().ok());
        // An unknown version gets the chance to work.
        let Some(Some(major)) = numbers.next() else { return Ok(()) };
        if (major, numbers.next().flatten().unwrap_or(0)) >= self.macos {
            return Ok(());
        }
        let oldest = match self.macos {
            (major, 0) => major.to_string(),
            (major, minor) => format!("{major}.{minor}"),
        };
        Err(format!("{name} needs macOS {oldest} or newer, and this Mac has {}", version.unwrap_or_default()))
    }

    /// Installs the engine in the folder of `store` when it is missing. Returns the program.
    pub fn install(&self, store: &Store, progress: &mut dyn FnMut(Progress)) -> Result<PathBuf, String> {
        let engines = store.dir();
        if let Some(program) = self.installed(engines) {
            return self.can_start(program);
        }
        if self.archives.is_empty() {
            return Err(format!(
                "there is no {} build for {} on {}",
                self.name,
                env::consts::OS,
                env::consts::ARCH
            ));
        }
        let mut files = Vec::new();
        for (archive, bytes, sha256) in self.archives {
            let remote = Remote {
                url: format!("{}/{archive}", self.base_url),
                path: engines.join(archive),
                bytes: *bytes,
                sha256: (*sha256).into(),
            };
            // An archive under its real name has already been checked.
            if !remote.path.is_file() {
                store.fetch(&remote, progress).map_err(|e| e.to_string())?;
            }
            files.push(remote.path);
        }

        let turn = Turn::wait(engines);
        // Another Backbone may have finished meanwhile.
        if self.installed(engines).is_none() {
            self.unpack_and_name(&files, engines)?;
        }
        for file in &files {
            let _ = fs::remove_file(file);
        }
        drop(turn);
        let program = self
            .installed(engines)
            .ok_or_else(|| format!("{} holds no {}", self.archives[0].0, self.program))?;
        let program = self.can_start(program)?;
        self.remove_older(engines);
        Ok(program)
    }

    /// Removes earlier versions, which take up to 1.4 GiB each. One that is in use stays until the next
    /// installation, because its folder cannot be renamed on Windows.
    fn remove_older(&self, engines: &Path) {
        let current = [
            &crate::llama::RELEASE,
            &crate::llama::CUDA13,
            &crate::llama::CUDA12,
            &crate::diffusion::RELEASE,
            &crate::diffusion::CUDA12,
            self,
        ]
        .map(|r| r.folder(engines));
        let start = format!("{}-", self.name);
        for entry in fs::read_dir(engines).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            if path.is_dir() && name.to_string_lossy().starts_with(&start) && !current.contains(&path) {
                let aside = engines.join(format!("{UNPACKING}old-{}", std::process::id()));
                if fs::rename(&path, &aside).is_ok() {
                    let _ = fs::remove_dir_all(&aside);
                }
            }
        }
    }

    /// Unpacks beside the final place and renames, so a half-unpacked engine is never used.
    fn unpack_and_name(&self, files: &[PathBuf], engines: &Path) -> Result<(), String> {
        let folder = self.folder(engines);
        let fresh = engines.join(format!("{UNPACKING}{}", std::process::id()));
        let unpacked = fs::create_dir_all(&fresh)
            .map_err(|e| format!("{}: {e}", fresh.display()))
            .and_then(|()| self.unpack_all(files, &fresh));
        if let Err(why) = unpacked {
            let _ = fs::remove_dir_all(&fresh);
            // With a full drive the archives are still good, and need not be fetched again.
            for (file, (_, _, sha256)) in files.iter().zip(self.archives) {
                if hash(file).is_ok_and(|h| h != *sha256) {
                    let _ = fs::remove_file(file);
                }
            }
            return Err(why);
        }
        // A folder without the program, for example because a virus scanner took it away.
        let cleared = if folder.exists() { fs::remove_dir_all(&folder) } else { Ok(()) };
        let renamed = cleared.and_then(|()| rename(&fresh, &folder));
        let _ = fs::remove_dir_all(&fresh);
        renamed.map_err(|e| format!("{}: {e}. Try again", folder.display()))
    }

    /// The programs look for their libraries in their own folder, and the archives for Linux each hold
    /// a folder with a name of its own.
    fn unpack_all(&self, archives: &[PathBuf], to: &Path) -> Result<(), String> {
        let (first, others) = archives.split_first().expect("there is an archive");
        unpack(first, to)?;
        if others.is_empty() {
            return Ok(());
        }
        let name = format!("{}{}", self.program, env::consts::EXE_SUFFIX);
        let program = find(to, &name, 3).ok_or_else(|| format!("{} holds no {name}", first.display()))?;
        let beside = program.parent().expect("a file is in a folder");
        for archive in others {
            let apart = to.join("more");
            fs::create_dir(&apart)
                .map_err(|e| format!("{}: {e}", apart.display()))
                .and_then(|()| unpack(archive, &apart))?;
            move_files(&apart, beside).map_err(|e| format!("{}: {e}", beside.display()))?;
            fs::remove_dir_all(&apart).map_err(|e| format!("{}: {e}", apart.display()))?;
        }
        Ok(())
    }

    /// The engines for Linux use a few libraries of the system, which not every Linux has.
    fn can_start(&self, program: PathBuf) -> Result<PathBuf, String> {
        if !cfg!(target_os = "linux") {
            return Ok(program);
        }
        // Without `ldd` nobody knows, and the engine says itself what it misses.
        let Ok(found) = Command::new("ldd").arg(&program).stdin(Stdio::null()).output() else {
            return Ok(program);
        };
        match missing_libraries(&String::from_utf8_lossy(&found.stdout)) {
            Some(what) => Err(format!("{} cannot start on this system. {what}", self.name)),
            None => Ok(program),
        }
    }
}

/// Only one Backbone unpacks at a time. The others wait.
struct Turn {
    path: PathBuf,
    lock: Option<fs::File>,
}

impl Turn {
    /// Also removes what a Backbone that was ended in the middle has left.
    fn wait(engines: &Path) -> Turn {
        let path = engines.join("unpacking.lock");
        // The system gives the lock back when its owner ends. A few network drives have no locks.
        let lock = fs::File::create(&path).ok().filter(|f| f.lock().is_ok());
        if lock.is_some() {
            for entry in fs::read_dir(engines).into_iter().flatten().flatten() {
                if entry.path().is_dir() && entry.file_name().to_string_lossy().starts_with(UNPACKING) {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }
        Turn { path, lock }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // The next one in line may already have the file open, which does no harm.
        let _ = fs::remove_file(&self.path);
        self.lock = None;
    }
}

fn hash(file: &Path) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    std::io::copy(&mut fs::File::open(file)?, &mut hasher)?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Moves every file out of a folder and the folders in it.
fn move_files(from: &Path, to: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            move_files(&entry.path(), to)?;
        } else {
            rename(&entry.path(), &to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let start = Instant::now();
    loop {
        match fs::rename(from, to) {
            // Another Backbone may have finished first, which is fine.
            Err(_) if to.exists() => return Ok(()),
            Err(_) if start.elapsed() < RENAME_LIMIT => thread::sleep(Duration::from_millis(100)),
            result => return result,
        }
    }
}

/// Reads the output of `ldd`.
fn missing_libraries(ldd: &str) -> Option<String> {
    // A library that several others need is there several times.
    let missing: BTreeSet<&str> =
        ldd.lines().filter_map(|l| l.trim().strip_suffix("=> not found")).map(str::trim).collect();
    if missing.is_empty() {
        return None;
    }
    let packages: BTreeSet<&str> = missing
        .iter()
        .filter_map(|l| match *l {
            "libgomp.so.1" => Some("libgomp1"),
            "libssl.so.3" | "libcrypto.so.3" => Some("libssl3"),
            "libstdc++.so.6" => Some("libstdc++6"),
            _ => None,
        })
        .collect();
    let mut text =
        format!("It needs {}. Install it with the package manager", Vec::from_iter(missing).join(" and "));
    if !packages.is_empty() {
        text += &format!(", on Ubuntu and Debian: sudo apt install {}", Vec::from_iter(packages).join(" "));
    }
    Some(text)
}

/// Linux and macOS builds in `.tar.gz` rely on the `tar` that comes with both systems.
fn unpack(archive: &Path, to: &Path) -> Result<(), String> {
    let failed = |e: String| format!("unpacking {} failed: {e}", archive.display());
    if archive.extension().is_some_and(|e| e == "zip") {
        let file = fs::File::open(archive).map_err(|e| failed(e.to_string()))?;
        return zip::ZipArchive::new(file).and_then(|mut z| z.extract(to)).map_err(|e| failed(e.to_string()));
    }
    let out = Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(to)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| failed(e.to_string()))?;
    match out.status.success() {
        true => Ok(()),
        false => Err(failed(String::from_utf8_lossy(&out.stderr).trim().into())),
    }
}

fn find(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    let folders = fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir());
    folders.into_iter().find_map(|d| find(&d, name, depth - 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{diffusion, llama};

    #[test]
    fn older_versions_go_and_everything_else_stays() {
        let engines = std::env::temp_dir().join(format!("backbone-older-{}", std::process::id()));
        let own = llama::RELEASE.folder(&engines);
        let cuda = llama::CUDA13.folder(&engines);
        let pictures = diffusion::RELEASE.folder(&engines);
        let old = engines.join(format!("{}-b1", llama::RELEASE.name));
        let others = [engines.join("something-else"), engines.join("sha256")];
        for folder in [&own, &cuda, &pictures, &old, &others[0], &others[1]] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("file"), "x").unwrap();
        }
        llama::RELEASE.remove_older(&engines);
        assert!(!old.exists());
        assert_eq!(fs::read_dir(&engines).unwrap().count(), 5);
        fs::remove_dir_all(&engines).unwrap();
    }

    #[test]
    fn an_old_macos_is_told_what_it_misses() {
        let mac = |version: &str| Os {
            family: OsFamily::Macos,
            version: Some(version.into()),
            arch: "aarch64".into(),
            glibc: None,
        };
        // Whatever system runs this test, only the version counts here.
        let with_archive = |r: Release| Release { archives: &[("", 0, "")], ..r };
        // The build of llama.cpp for ARM needs a newer glibc than the one for Intel, which is meant here.
        let text = Release { glibc: (2, 34), ..with_archive(llama::RELEASE) };
        let pictures = with_archive(diffusion::RELEASE);
        assert_eq!(text.runs_on(&mac("13.3")), Ok(()));
        assert_eq!(text.runs_on(&mac("15.7.7")), Ok(()));
        assert!(text.runs_on(&mac("13.2.1")).unwrap_err().contains("macOS 13.3 or newer"));
        assert_eq!(pictures.runs_on(&mac("26")), Ok(()));
        assert_eq!(pictures.runs_on(&mac("26.7.3")), Ok(()));
        let why = pictures.runs_on(&mac("15.7.7")).unwrap_err();
        assert_eq!(why, "stable-diffusion.cpp needs macOS 26 or newer, and this Mac has 15.7.7");
        assert_eq!(pictures.runs_on(&mac("?")), Ok(()));
        let mut linux =
            Os { family: OsFamily::Linux, version: Some("6.6.1".into()), arch: "x86_64".into(), glibc: None };
        assert_eq!(pictures.runs_on(&linux), Ok(()));
        // Ubuntu 22.04: chat works, and pictures and CUDA do not.
        linux.glibc = Some("2.35".into());
        assert_eq!(text.runs_on(&linux), Ok(()));
        assert!(with_archive(llama::CUDA13).runs_on(&linux).is_err());
        let why = pictures.runs_on(&linux).unwrap_err();
        assert!(why.contains("glibc 2.38 as in Ubuntu 24.04") && why.ends_with("has 2.35"), "{why}");
        linux.glibc = Some("2.39".into());
        assert_eq!(pictures.runs_on(&linux), Ok(()));
        linux.glibc = Some("2.31".into());
        assert!(text.runs_on(&linux).unwrap_err().contains("Ubuntu 22.04"));
        assert!(
            Release { archives: &[], ..text }.runs_on(&linux).unwrap_err().contains("no llama.cpp build")
        );
    }

    #[test]
    fn a_missing_library_is_named_once_with_its_package() {
        let ldd = "\tlinux-vdso.so.1 (0x00007ffd)\n\tlibggml.so.0 => /e/libggml.so.0 (0x00007f8d)\n\
                   \tlibssl.so.3 => not found\n\tlibcrypto.so.3 => not found\n\tlibssl.so.3 => not found\n\
                   \tlibgomp.so.1 => not found\n";
        let text = missing_libraries(ldd).unwrap();
        assert!(text.contains("needs libcrypto.so.3 and libgomp.so.1 and libssl.so.3."), "{text}");
        assert!(text.ends_with("sudo apt install libgomp1 libssl3"), "{text}");
        assert!(!missing_libraries("libodd.so.9 => not found").unwrap().contains("apt"));
        assert_eq!(missing_libraries("\tlibgomp.so.1 => /lib/libgomp.so.1 (0x00007f8d)\n"), None);
        assert_eq!(missing_libraries("\tnot a dynamic executable\n"), None);
    }
}
