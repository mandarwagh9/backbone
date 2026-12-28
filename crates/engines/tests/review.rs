//! Independent review. Tests marked `#[ignore]` show a defect: they fail until it is fixed.

use backbone_engines::{Release, match_devices};
use std::{env, fs, io::Write, path::Path};

/// Leaves an archive that has already been fetched and checked.
fn release(engines: &Path) -> Release {
    let _ = fs::remove_dir_all(engines);
    fs::create_dir_all(engines).unwrap();
    let mut zip = zip::ZipWriter::new(fs::File::create(engines.join("engine.zip")).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file(format!("engine{}", env::consts::EXE_SUFFIX), options).unwrap();
    zip.write_all(b"program").unwrap();
    for i in 0..400 {
        zip.start_file(format!("library-{i}.dll"), options).unwrap();
        zip.write_all(&[1; 1000]).unwrap();
    }
    zip.finish().unwrap();
    Release {
        name: "engine",
        version: "1",
        licence: "none",
        base_url: "http://127.0.0.1:1",
        archives: &[("engine.zip", 1, "")],
        unpacked: 0,
        cuda: false,
        macos: (0, 0),
        glibc: (0, 0),
        program: "engine",
    }
}

#[cfg(windows)]
fn unpacked_program(engines: &Path) -> Option<fs::File> {
    let folder = fs::read_dir(engines)
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().starts_with("unpacking-"))?;
    fs::File::open(folder.path().join(format!("engine{}", env::consts::EXE_SUFFIX))).ok()
}

#[test]
fn an_engine_is_installed() {
    let dir = env::temp_dir().join(format!("backbone-review-install-{}", std::process::id()));
    let result = release(&dir).install(&backbone_store::Store::new(&dir), &mut |_| {});
    let _ = fs::remove_dir_all(&dir);
    assert!(result.is_ok(), "{result:?}");
}

/// NVIDIA's libraries come in an archive of their own, for Linux in a folder with another name.
#[test]
fn the_libraries_of_a_second_archive_end_up_beside_the_program() {
    let dir = env::temp_dir().join(format!("backbone-review-two-{}", std::process::id()));
    let mut release = release(&dir);
    release.archives = &[("engine.zip", 1, ""), ("more.zip", 1, "")];
    let zip = |name: &str, files: &[&str]| {
        let mut zip = zip::ZipWriter::new(fs::File::create(dir.join(name)).unwrap());
        for file in files {
            zip.start_file(*file, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"content").unwrap();
        }
        zip.finish().unwrap();
    };
    let program = format!("build-1/engine{}", env::consts::EXE_SUFFIX);
    zip("engine.zip", &[&program, "build-1/own.lib"]);
    zip("more.zip", &["cuda-of-another-name/maths.lib"]);
    let store = backbone_store::Store::new(&dir);
    let installed = release.install(&store, &mut |_| {});
    let beside = installed.as_ref().ok().and_then(|p| p.parent()).map(|folder| {
        let mut names: Vec<_> =
            fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    });
    let left: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    let _ = fs::remove_dir_all(&dir);
    let program = format!("engine{}", env::consts::EXE_SUFFIX);
    assert_eq!(beside.unwrap(), [program.as_str(), "maths.lib", "own.lib"], "{installed:?}");
    assert_eq!(left, ["engine-1"], "archives and temporary folders are gone");
}

/// Virus scanners open new programs for a moment. Windows does not rename a folder meanwhile.
#[cfg(windows)]
#[test]
fn a_virus_scanner_does_not_stop_the_installation() {
    use std::{
        thread,
        time::{Duration, Instant},
    };
    let dir = env::temp_dir().join(format!("backbone-review-scanner-{}", std::process::id()));
    let release = release(&dir);
    let engines = dir.clone();
    let scanner = thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if let Some(file) = unpacked_program(&engines) {
                thread::sleep(Duration::from_secs(1));
                drop(file);
                return true;
            }
        }
        false
    });
    let result = release.install(&backbone_store::Store::new(&dir), &mut |_| {});
    let scanned = scanner.join().unwrap();
    let archive_kept = dir.join("engine.zip").exists();
    let _ = fs::remove_dir_all(&dir);
    assert!(scanned, "the test did not open the file in time");
    assert!(result.is_ok(), "{result:?}, archive kept: {archive_kept}");
}

#[test]
fn another_card_is_not_taken_for_the_planned_one() {
    let found = [("Vulkan0".to_string(), "Intel(R) UHD Graphics 770".to_string())];
    assert_eq!(match_devices(&[0], &["NVIDIA GeForce RTX 4090"], &found), None);
}
