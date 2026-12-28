//! Choosing a folder on the page. A browser cannot tell a page where a folder is, so Backbone shows the
//! names. It shows no names of files, and nothing that an agent would not see either.

use super::{Answer, Failure, desk::asked_for};
use axum::http::{HeaderMap, Uri};
use serde_json::{Value, json};
use std::{
    env, fs, io,
    path::{Path, PathBuf, absolute},
};

pub async fn folders(uri: Uri, headers: HeaderMap) -> Answer {
    // A browser opens a link from a mail like an address that a person typed. The path can name another
    // computer, such as `\\NAME\x`, and Windows would sign in there with the person's account.
    if headers.get("sec-fetch-mode").is_some_and(|mode| mode == "navigate") {
        return Failure(403, "folders are only shown on Backbone's page".into()).into();
    }
    let path = asked_for(&uri, "path").filter(|p| !p.trim().is_empty());
    // A folder on the network can take long.
    let found = tokio::task::spawn_blocking(move || match path {
        Some(path) => list(&whole_path(&path)?),
        None => list(&env::home_dir().ok_or(Failure(500, "the home folder is not known".into()))?),
    });
    match found.await {
        Ok(Ok(found)) => Answer::json(200, &found),
        Ok(Err(e)) => e.into(),
        Err(_) => Failure(500, "the folder could not be read".into()).into(),
    }
}

/// A path as a person writes or copies it. Windows copies paths in quotes.
pub fn whole_path(text: &str) -> Result<PathBuf, Failure> {
    let text = text.trim().trim_matches('"');
    if !Path::new(text).is_absolute() {
        let example = if cfg!(windows) { r"C:\Users\you\Documents" } else { "/home/you/notes" };
        return Err(Failure(400, format!("{text} is not a whole path. Write it like {example}")));
    }
    let path = absolute(text).map_err(|e| Failure(400, format!("{text}: {e}")))?;
    // Without a slash at the end.
    Ok(path.components().collect())
}

fn list(path: &Path) -> Result<Value, Failure> {
    let shown = path.display();
    if !path.is_dir() {
        return Err(Failure(404, format!("there is no folder {shown}")));
    }
    let entries = fs::read_dir(path).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => Failure(403, format!("Backbone may not look into {shown}")),
        _ => Failure(400, format!("{shown} could not be read: {e}")),
    })?;
    let (mut names, mut files) = (Vec::new(), 0);
    for entry in entries.flatten() {
        match backbone_agents::visible(&entry) {
            // A name that is no text could not be sent back.
            Some(kind) if kind.is_dir() => names.extend(entry.file_name().into_string()),
            Some(kind) if kind.is_file() => files += 1,
            _ => {}
        }
    }
    names.sort_by_key(|n| n.to_lowercase());
    let folder = |name: &str, path: &Path| json!({ "name": name, "path": path.display().to_string() });
    Ok(json!({
        "path": shown.to_string(),
        "parent": path.parent().map(|p| p.display().to_string()),
        "files": files,
        "folders": names.iter().map(|n| folder(n, &path.join(n))).collect::<Vec<_>>(),
        "places": places().iter().map(|(name, path)| folder(name, path)).collect::<Vec<_>>(),
    }))
}

/// Where people usually keep things, and where the folders of this computer begin.
fn places() -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    if let Some(home) = env::home_dir() {
        let own = ["Documents", "Desktop", "Downloads"];
        let own = own.map(|name| (name.to_string(), known(name).unwrap_or_else(|| home.join(name))));
        out.push(("Home".into(), home));
        out.extend(own.into_iter().filter(|(_, path)| path.is_dir()));
    }
    out.extend(backbone_probe::roots().into_iter().map(|root| {
        let name = root.display().to_string();
        (if name == "/" { "Computer".into() } else { name.trim_end_matches('\\').into() }, root)
    }));
    out
}

/// Windows can keep these elsewhere, such as in OneDrive.
#[cfg(windows)]
fn known(name: &str) -> Option<PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        },
    };
    let id = match name {
        "Documents" => FOLDERID_Documents,
        "Desktop" => FOLDERID_Desktop,
        _ => FOLDERID_Downloads,
    };
    // SAFETY: the text that Windows returns is read before it is given back.
    unsafe {
        let text = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
        let path = text.to_string().ok();
        CoTaskMemFree(Some(text.as_ptr().cast()));
        path.map(PathBuf::from)
    }
}

#[cfg(not(windows))]
fn known(_: &str) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("backbone-folders-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_names_of_folders_are_shown_and_nothing_hidden() {
        let dir = temp("names");
        for inside in ["b", "A", ".git", "J\u{f6}rg & co"] {
            fs::create_dir(dir.join(inside)).unwrap();
        }
        for file in ["one.txt", "two.txt", ".env"] {
            fs::write(dir.join(file), "x").unwrap();
        }
        if cfg!(windows) {
            fs::create_dir(dir.join("AppData")).unwrap();
            let hide = std::process::Command::new("attrib").arg("+h").arg(dir.join("AppData")).status();
            assert!(hide.unwrap().success());
        }
        let found = list(&dir).unwrap();
        let names: Vec<_> = found["folders"].as_array().unwrap().iter().map(|f| &f["name"]).collect();
        assert_eq!(names, ["A", "b", "J\u{f6}rg & co"]);
        assert_eq!(found["files"], 2);
        assert!(!found.to_string().contains("one.txt"), "{found}");
        assert_eq!(found["parent"], dir.parent().unwrap().display().to_string());
        assert_eq!(found["folders"][1]["path"], dir.join("b").display().to_string());
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(list(&dir).unwrap_err().0, 404);
    }

    #[test]
    fn a_path_is_taken_as_people_copy_it() {
        let dir = temp("path");
        let text = dir.display().to_string();
        for way in [text.clone(), format!("  {text} "), format!("\"{text}\""), format!("{text}/")] {
            assert_eq!(whole_path(&way).unwrap(), dir, "{way}");
        }
        for bad in ["", "notes", "../notes", "~/notes", if cfg!(windows) { "C:notes" } else { "./x" }] {
            assert_eq!(whole_path(bad).unwrap_err().0, 400, "{bad}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_places_lead_everywhere() {
        let places = places();
        assert_eq!(places[0].0, "Home");
        let root = env::temp_dir().ancestors().last().unwrap().to_path_buf();
        assert!(places.iter().any(|(_, p)| *p == root), "{places:?} without {root:?}");
        assert_eq!(list(&root).unwrap()["parent"], Value::Null);
    }
}
