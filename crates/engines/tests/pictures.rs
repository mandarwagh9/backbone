//! Making a picture with a small script in the place of the engine.

use backbone_engines::diffusion::{Job, Stage, generate_within};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    time::{Duration, Instant},
};

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Place {
        // Spaces and letters of other languages are in many people's folders.
        let dir = env::temp_dir().join(format!("backbone pictures é मेरा {name} {}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("logs")).unwrap();
        Place(dir)
    }

    fn descriptions(&self) -> usize {
        let names = fs::read_dir(self.0.join("logs")).unwrap().map(|e| e.unwrap().file_name());
        names.filter(|n| n.to_string_lossy().starts_with("description")).count()
    }

    /// The script for Windows does not print UTF-8.
    fn log(&self) -> String {
        let log = fs::read(self.0.join("logs").join("sd.log")).unwrap_or_default();
        String::from_utf8_lossy(&log).into()
    }

    fn make(
        &self,
        engine: &Path,
        silence: Duration,
        seen: &mut dyn FnMut(Stage) -> bool,
    ) -> Result<(), String> {
        let job = Job {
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
            prompt: "a secret fox".into(),
            output: self.0.join("picture.png"),
        };
        generate_within(engine, &job, &self.0.join("logs").join("sd.log"), silence, &mut |stage, _| {
            seen(stage)
        })
        .map(|_| ())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Prints its arguments, reads the description, says so, waits, and saves that text as the picture.
fn engine(place: &Place, seconds: u32) -> PathBuf {
    if cfg!(windows) {
        let path = place.0.join("engine.cmd");
        let text = format!(
            "@echo off\r\nset all=%*\r\n:next\r\nif \"%~1\"==\"\" goto ready\r\n\
             if \"%~1\"==\"--prompt-file\" set \"from=%~2\"\r\nif \"%~1\"==\"--output\" set \"to=%~2\"\r\n\
             shift\r\ngoto next\r\n:ready\r\necho %all%\r\ntype \"%from%\" > \"%to%\" || exit /b 1\r\n\
             echo [I] Detected model family: test\r\n%SystemRoot%\\System32\\ping -n {} 127.0.0.1 >nul\r\n",
            seconds + 1
        );
        fs::write(&path, text).unwrap();
        path
    } else {
        let path = place.0.join("engine.sh");
        let text = format!(
            "#!/bin/sh\necho \"$*\"\nwhile [ $# -gt 0 ]; do\n[ \"$1\" = --prompt-file ] && from=$2\n\
             [ \"$1\" = --output ] && to=$2\nshift\ndone\ncat \"$from\" > \"$to\" || exit 1\n\
             echo '[I] Detected model family: test'\nexec sleep {seconds}\n"
        );
        fs::write(&path, text).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        path
    }
}

const LONG: Duration = Duration::from_secs(60);

#[test]
fn the_description_is_not_on_the_command_line_and_its_file_is_gone_early() {
    let place = Place::new("early");
    let mut early = false;
    let made = place.make(&engine(&place, 2), LONG, &mut |_| {
        early |= place.log().contains("Detected model family") && place.descriptions() == 0;
        true
    });
    made.unwrap();
    assert_eq!(fs::read_to_string(place.0.join("picture.png")).unwrap(), "a secret fox");
    assert!(early, "the file is there only until the engine has read it");
    let log = place.log();
    assert!(log.contains("--prompt-file") && !log.contains("secret"), "{log}");
}

#[test]
fn a_stopped_or_failed_picture_leaves_no_description() {
    let place = Place::new("stopped");
    let why = place.make(&engine(&place, 30), LONG, &mut |_| false).unwrap_err();
    assert!(why.contains("stopped"), "{why}");
    assert_eq!(place.descriptions(), 0);
    place.make(&place.0.join("no such engine"), LONG, &mut |_| true).unwrap_err();
    assert_eq!(place.descriptions(), 0);
}

/// A driver that hangs would otherwise block every later picture and chat.
#[test]
fn an_engine_that_prints_nothing_for_too_long_is_ended() {
    let place = Place::new("stuck");
    let start = Instant::now();
    let why = place.make(&engine(&place, 30), Duration::from_secs(2), &mut |_| true).unwrap_err();
    assert!(why.contains("stuck for 2 seconds"), "{why}");
    assert!(start.elapsed() < Duration::from_secs(20));
}
