//! Deleting models: what is shared, what is left of a stopped download, and links.

use backbone_schemas::{FileRole, ModelFile, Variant};
use backbone_store::{Deleted, Store, StoreError};
use std::{
    fs,
    path::{Path, PathBuf},
};

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("backbone-delete-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("models")).unwrap();
        Temp(dir)
    }

    fn store(&self) -> Store {
        Store::new(self.0.join("models"))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Every file has 4 bytes and is named `repo/path`.
fn variant(id: &str, files: &[&str]) -> Variant {
    let file = |name: &&str| {
        let (repo, path) = name.split_once('/').unwrap();
        ModelFile {
            role: FileRole::Weights,
            repo: repo.into(),
            revision: "0123456789abcdef".into(),
            path: path.into(),
            bytes: 4,
            sha256: String::new(),
        }
    };
    Variant { id: id.into(), files: files.iter().map(file).collect(), load_tested: None, parts: None }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn put(store: &Store, v: &Variant) {
    v.files.iter().for_each(|f| write(&store.path(f), "data"));
}

fn part(store: &Store, f: &ModelFile) -> PathBuf {
    let path = store.path(f);
    path.with_file_name(format!("{}.part", path.file_name().unwrap().to_str().unwrap()))
}

fn delete(store: &Store, v: &Variant, others: &[&Variant]) -> Result<Deleted, StoreError> {
    delete_beside(store, v, others, |_| false)
}

fn delete_beside(
    store: &Store,
    v: &Variant,
    others: &[&Variant],
    kept: impl Fn(&Variant) -> bool,
) -> Result<Deleted, StoreError> {
    let mut gone = Deleted::default();
    store.delete(v, others.iter().copied(), kept, &mut gone).map(|()| gone)
}

#[test]
fn shared_files_stay_until_the_last_model_that_needs_them_goes() {
    let t = Temp::new("shared");
    let store = t.store();
    let (a, b) = (variant("a", &["one/a", "two/eyes"]), variant("b", &["one/b", "two/eyes"]));
    let c = variant("c", &["one/c", "two/eyes"]);
    put(&store, &a);
    put(&store, &b);
    assert_eq!(store.disk_bytes([&a, &b, &c].into_iter()), 12, "three files, of which one is shared");
    // C is not there, so it needs nothing.
    assert_eq!(delete(&store, &a, &[&b, &c]).unwrap(), Deleted { files: 1, bytes: 4 });
    assert!(!store.has(&a) && store.has(&b));
    assert_eq!(delete(&store, &a, &[&b, &c]).unwrap(), Deleted::default(), "nothing of its own is left");
    assert!(store.has(&b));
    assert_eq!(delete(&store, &b, &[&a, &c]).unwrap(), Deleted { files: 2, bytes: 8 });
    assert_eq!(fs::read_dir(store.dir()).unwrap().count(), 0, "empty folders go too");
}

#[test]
fn a_model_that_is_coming_keeps_what_it_shares() {
    let t = Temp::new("coming");
    let store = t.store();
    let (a, b) = (variant("a", &["one/a", "two/eyes"]), variant("b", &["one/b", "two/eyes"]));
    put(&store, &a);
    // It waits, and has no file of its own yet.
    let deleted = delete_beside(&store, &a, &[&b], |v| v.id == "b").unwrap();
    assert_eq!(deleted, Deleted { files: 1, bytes: 4 });
    // It was stopped, and somebody may go on with it.
    put(&store, &a);
    write(&part(&store, &b.files[0]), "da");
    assert_eq!(delete(&store, &a, &[&b]).unwrap(), Deleted { files: 1, bytes: 4 });
    assert!(store.has_file(&b.files[1]) && part(&store, &b.files[0]).is_file());
}

#[test]
fn what_is_left_of_a_stopped_download_goes_too() {
    let t = Temp::new("part");
    let store = t.store();
    let a = variant("a", &["one/sub/a", "one/sub/b", "one/c"]);
    write(&store.path(&a.files[0]), "data");
    write(&part(&store, &a.files[1]), "da");
    assert_eq!(store.disk_bytes([&a].into_iter()), 6);
    // Not one of Backbone's.
    write(&store.dir().join("one").join("notes.txt"), "mine");
    assert_eq!(delete(&store, &a, &[]).unwrap(), Deleted { files: 2, bytes: 6 });
    assert_eq!(fs::read_to_string(store.dir().join("one").join("notes.txt")).unwrap(), "mine");
    assert_eq!(fs::read_dir(store.dir().join("one")).unwrap().count(), 1);
}

#[test]
fn a_file_that_another_backbone_downloads_stops_it_before_anything_is_gone() {
    let t = Temp::new("busy");
    let store = t.store();
    let a = variant("a", &["one/a", "one/b"]);
    write(&store.path(&a.files[0]), "data");
    let coming = part(&store, &a.files[1]);
    write(&coming, "da");
    let held = fs::OpenOptions::new().write(true).open(&coming).unwrap();
    held.lock().unwrap();
    assert!(matches!(delete(&store, &a, &[]), Err(StoreError::Busy { .. })));
    assert!(store.has_file(&a.files[0]) && coming.is_file());
    drop(held);
    assert_eq!(delete(&store, &a, &[]).unwrap().files, 2);
}

/// Windows does not delete a file that an engine has open. The files before it have to stay too.
#[cfg(windows)]
#[test]
fn a_file_that_is_open_elsewhere_keeps_all_of_them() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = Temp::new("open");
    let store = t.store();
    let a = variant("a", &["one/a", "one/b", "one/c"]);
    put(&store, &a);
    // 1 lets others read it. 3 also lets them write, as an engine does that opens it with `fopen`.
    for share in [1, 3] {
        for f in &a.files {
            let open = fs::OpenOptions::new().read(true).share_mode(share).open(store.path(f)).unwrap();
            let e = delete(&store, &a, &[]).unwrap_err();
            let StoreError::Disk { path, error } = &e else { panic!("{e}") };
            assert_eq!((path, error.raw_os_error()), (&store.path(f), Some(32)));
            assert!(store.has(&a), "something is gone although {} was open", f.path);
            drop(open);
        }
    }
    assert_eq!(delete(&store, &a, &[]).unwrap(), Deleted { files: 3, bytes: 12 });
    assert_eq!(fs::read_dir(store.dir()).unwrap().count(), 0);
}

/// Links to folders need no rights on Windows when they are junctions.
fn link_folder(target: &Path, link: &Path) {
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let mut c = std::process::Command::new("cmd");
        assert!(c.args(["/c", "mklink", "/J"]).arg(link).arg(target).output().unwrap().status.success());
    }
}

#[test]
fn nothing_outside_the_store_is_deleted() {
    let t = Temp::new("outside");
    let store = t.store();
    let a = variant("a", &["one/a", "two/b"]);
    write(&store.path(&a.files[0]), "data");
    // The folder of the second file leads out of the store.
    let elsewhere = t.0.join("elsewhere");
    let folder = store.path(&a.files[1]).parent().unwrap().to_path_buf();
    write(&elsewhere.join("b"), "data");
    link_folder(&elsewhere, &folder);
    assert!(store.has(&a));
    let e = delete(&store, &a, &[]).unwrap_err().to_string();
    assert!(e.contains("link"), "{e}");
    assert!(store.has(&a), "a refusal changes nothing");
    assert_eq!(fs::read_to_string(elsewhere.join("b")).unwrap(), "data");
}

/// The whole store can be a link, for example to a larger drive.
#[test]
fn a_store_behind_a_link_works() {
    let t = Temp::new("moved");
    fs::create_dir_all(t.0.join("large")).unwrap();
    link_folder(&t.0.join("large"), &t.0.join("linked"));
    let (store, a) = (Store::new(t.0.join("linked")), variant("a", &["one/a"]));
    put(&store, &a);
    assert_eq!(delete(&store, &a, &[]).unwrap(), Deleted { files: 1, bytes: 4 });
    assert!(t.0.join("large").is_dir());
}

/// Files that are links need rights on Windows that tests do not have.
#[cfg(unix)]
#[test]
fn of_a_link_to_a_file_only_the_link_goes() {
    let t = Temp::new("link");
    let (store, a) = (t.store(), variant("a", &["one/a"]));
    let path = store.path(&a.files[0]);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(t.0.join("mine"), "data").unwrap();
    std::os::unix::fs::symlink(t.0.join("mine"), &path).unwrap();
    assert_eq!(delete(&store, &a, &[]).unwrap().files, 1);
    assert!(!path.exists() && t.0.join("mine").is_file());
}
