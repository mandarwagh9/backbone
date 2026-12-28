//! Installing an engine when something has gone wrong before or goes wrong now.

use backbone_engines::Release;
use backbone_store::Store;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process,
};

/// A folder for engines that is gone after the test, also when it fails.
struct Engines(PathBuf);

impl Engines {
    fn new(name: &str) -> Engines {
        let dir = env::temp_dir().join(format!("backbone-install-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Engines(dir)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Engines {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn program() -> String {
    format!("engine{}", env::consts::EXE_SUFFIX)
}

/// Leaves an archive that has already been fetched, with these files. Nothing listens at the address, so
/// that a test cannot download by accident.
fn release(engines: &Path, files: &[&str]) -> Release {
    let mut zip = zip::ZipWriter::new(fs::File::create(engines.join("engine.zip")).unwrap());
    for file in files {
        zip.start_file(*file, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"content").unwrap();
    }
    zip.finish().unwrap();
    let hash = Sha256::digest(fs::read(engines.join("engine.zip")).unwrap());
    let hash: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    let bytes = fs::metadata(engines.join("engine.zip")).unwrap().len();
    Release {
        name: "engine",
        version: "1",
        licence: "none",
        base_url: "http://127.0.0.1:1",
        archives: Vec::leak(vec![("engine.zip", bytes, &*hash.leak())]),
        unpacked: 0,
        cuda: false,
        macos: (0, 0),
        glibc: (0, 0),
        program: "engine",
    }
}

fn install(release: &Release, engines: &Path) -> Result<PathBuf, String> {
    release.install(&Store::new(engines), &mut |_| {})
}

/// Backbone was ended while it unpacked. For the CUDA engines that is more than 1 GiB.
#[test]
fn what_an_interrupted_installation_left_is_removed() {
    let dir = Engines::new("interrupted");
    let left = dir.0.join("unpacking-1");
    fs::create_dir_all(left.join("more")).unwrap();
    fs::write(left.join("more").join(program()), "half").unwrap();
    install(&release(&dir.0, &[&program()]), &dir.0).unwrap();
    assert_eq!(dir.names(), ["engine-1"]);
}

/// A virus scanner took the program away, or somebody deleted it.
#[test]
fn an_engine_without_its_program_is_installed_again() {
    let dir = Engines::new("lost");
    fs::create_dir_all(dir.0.join("engine-1")).unwrap();
    fs::write(dir.0.join("engine-1").join("old.dll"), "old").unwrap();
    let installed = install(&release(&dir.0, &[&program(), "new.dll"]), &dir.0).unwrap();
    assert!(installed.with_file_name("new.dll").is_file());
    assert!(!installed.with_file_name("old.dll").exists());
}

/// As with a full drive. The archive can be over 1 GB and must not be fetched again for that.
#[test]
fn a_good_archive_is_kept_when_it_could_not_be_unpacked() {
    let dir = Engines::new("kept");
    // The second needs a folder where the first has put a file.
    let release = release(&dir.0, &[&program(), "a", "a/b"]);
    let why = install(&release, &dir.0).unwrap_err();
    assert!(why.contains("unpacking"), "{why}");
    assert_eq!(dir.names(), ["engine.zip"]);
}

#[test]
fn a_damaged_archive_is_thrown_away() {
    let dir = Engines::new("damaged");
    let release = release(&dir.0, &[&program(), "library.dll"]);
    let archive = dir.0.join("engine.zip");
    let bytes = fs::read(&archive).unwrap();
    fs::write(&archive, &bytes[..bytes.len() / 2]).unwrap();
    let why = install(&release, &dir.0).unwrap_err();
    assert!(why.contains("unpacking"), "{why}");
    assert_eq!(dir.names(), [""; 0], "the next attempt fetches it afresh");
}

#[test]
fn an_archive_cannot_write_outside_its_folder() {
    let dir = Engines::new("outside");
    let engines = dir.0.join("engines");
    for name in ["../evil.txt", "../../evil.txt", "a/../../../evil.txt", "/evil.txt", "C:/evil.txt"] {
        fs::create_dir_all(&engines).unwrap();
        let _ = install(&release(&engines, &[&program(), name]), &engines);
        fs::remove_dir_all(&engines).unwrap();
        assert_eq!(dir.names(), [""; 0], "{name}");
        assert!(!Path::new("/evil.txt").exists() && !dir.0.with_file_name("evil.txt").exists(), "{name}");
    }
}

#[test]
fn a_folder_may_have_spaces_and_letters_of_any_language() {
    let dir = Engines::new("Büro मेरा 画像");
    let installed = install(&release(&dir.0, &[&program()]), &dir.0).unwrap();
    assert_eq!(fs::read(installed).unwrap(), b"content");
}

/// Two windows of Backbone at the same time. Only one unpacks, and both get the program.
#[test]
fn two_at_once_do_not_disturb_each_other() {
    let dir = Engines::new("two");
    let files: Vec<String> = (0..300).map(|i| format!("library-{i}.dll")).chain([program()]).collect();
    let release = release(&dir.0, &Vec::from_iter(files.iter().map(String::as_str)));
    std::thread::scope(|s| {
        let both = [(); 2].map(|()| s.spawn(|| install(&release, &dir.0)));
        for one in both {
            let program = one.join().unwrap().unwrap();
            assert_eq!(fs::read_dir(program.parent().unwrap()).unwrap().count(), 301);
        }
    });
    assert_eq!(dir.names(), ["engine-1"]);
}
