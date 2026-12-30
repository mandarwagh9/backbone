//! Where Backbone keeps its files.

use std::{
    env,
    path::{Path, PathBuf},
};

/// `BACKBONE_HOME` when set, otherwise the usual per-user data folder.
pub fn home() -> PathBuf {
    if let Some(dir) = env::var_os("BACKBONE_HOME").filter(|d| !d.is_empty()) {
        return dir.into();
    }
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        env::home_dir().map(|home| home.join("Library/Application Support"))
    } else {
        // The standard says to ignore an empty or relative one.
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
            .or_else(|| Some(env::home_dir()?.join(".local/share")))
    };
    let name = if cfg!(any(windows, target_os = "macos")) { "Backbone" } else { "backbone" };
    base.unwrap_or_else(|| ".".into()).join(name)
}

pub fn models() -> PathBuf {
    home().join("models")
}

pub fn engines() -> PathBuf {
    home().join("engines")
}

/// Results of `backbone tune`.
pub fn tuning() -> PathBuf {
    home().join("tuning.json")
}

/// Models that gave a usable first answer here.
pub fn first_answers() -> PathBuf {
    home().join("first-answers.json")
}

/// How long earlier images took.
pub fn image_times() -> PathBuf {
    home().join("image-times.json")
}

/// The files of a person's own agents.
pub fn agents() -> PathBuf {
    home().join("agents")
}

pub fn logs() -> PathBuf {
    home().join("logs")
}

/// Shortens the user's own folder to `~`, so that a pasted report does not carry their name.
pub fn display(path: &Path) -> String {
    match env::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => Path::new("~").join(rest).display().to_string(),
        None => path.display().to_string(),
    }
}
