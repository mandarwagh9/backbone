//! Deleting models, with care: models share files, and nothing outside the store may go.

use crate::{Store, StoreError, part_path};
use backbone_schemas::{ModelFile, Variant};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// What went away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Deleted {
    pub files: usize,
    pub bytes: u64,
}

impl Store {
    /// Deletes the files of a variant, also what is left of a stopped download. Files that one of
    /// `others` shares stay when that one is downloaded, or when a part of it is there. `kept` names more
    /// variants whose files have to stay. Checks everything first, so that a refusal changes nothing.
    /// `gone` counts what went away, also when the system then fails to delete the next file.
    pub fn delete<'a>(
        &self,
        v: &Variant,
        others: impl Iterator<Item = &'a Variant>,
        kept: impl Fn(&Variant) -> bool,
        gone: &mut Deleted,
    ) -> Result<(), StoreError> {
        let own: Vec<PathBuf> = v.files.iter().map(|f| self.path(f)).collect();
        let begun = |f: &ModelFile| {
            let path = self.path(f);
            !own.contains(&path) && is_there(&part_path(&path))
        };
        let needed: Vec<PathBuf> = others
            .filter(|o| self.has(o) || kept(o) || o.files.iter().any(begun))
            .flat_map(|o| o.files.iter().map(|f| self.path(f)))
            .collect();
        let mut going: Vec<PathBuf> = Vec::new();
        for path in own.into_iter().filter(|p| !needed.contains(p)) {
            for path in [part_path(&path), path] {
                if is_there(&path) && !going.contains(&path) {
                    self.check_inside(&path)?;
                    going.push(path);
                }
            }
        }
        // Somebody else may be downloading it. The lock also keeps others from starting now.
        let mut locks = Vec::new();
        for path in going.iter().filter(|p| p.extension().is_some_and(|e| e == "part")) {
            locks.push(lock(path)?);
        }
        // An engine can have the second file open, and then the first one has to stay too. Until these are
        // closed, no engine can open one of the files.
        #[cfg(windows)]
        for path in &going {
            let claimed = claim(path).map_err(|error| StoreError::Disk { path: path.clone(), error });
            locks.push(claimed?);
        }
        for path in &going {
            let disk = |error| StoreError::Disk { path: path.clone(), error };
            // Of a link, this is the link itself, and so is what is removed.
            let bytes = fs::symlink_metadata(path).map_err(disk)?.len();
            fs::remove_file(path).map_err(disk)?;
            gone.files += 1;
            gone.bytes += bytes;
        }
        drop(locks);
        for path in &going {
            self.remove_empty_folders(path);
        }
        Ok(())
    }

    /// A folder in the store can be a link to somewhere else.
    fn check_inside(&self, path: &Path) -> Result<(), StoreError> {
        let real = |p: &Path| p.canonicalize().map_err(|error| StoreError::Disk { path: p.into(), error });
        let folder = path.parent().expect("a store path has a folder");
        if real(folder)?.starts_with(real(&self.dir)?) {
            return Ok(());
        }
        let e = "it is in a folder that is a link to another place. Delete it there yourself";
        Err(StoreError::Disk { path: path.into(), error: io::Error::other(e) })
    }

    fn remove_empty_folders(&self, path: &Path) {
        let folders = path.ancestors().skip(1).take_while(|p| *p != self.dir && p.starts_with(&self.dir));
        for folder in folders {
            // Fails for one that still holds something.
            if fs::remove_dir(folder).is_err() {
                return;
            }
        }
    }
}

/// Also true for a link that leads nowhere.
fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir())
}

/// Asks Windows for the right to delete a file. It refuses while somebody has the file open and did not
/// allow that. Opening it for writing would say too little: engines allow others to write.
#[cfg(windows)]
fn claim(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE: u32 = 0x1_0000;
    // A link itself, and not what it leads to.
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x20_0000;
    fs::OpenOptions::new().access_mode(DELETE).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)
}

fn lock(path: &Path) -> Result<fs::File, StoreError> {
    let disk = |error| StoreError::Disk { path: path.into(), error };
    let file = fs::OpenOptions::new().read(true).write(true).open(path).map_err(disk)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(fs::TryLockError::WouldBlock) => Err(StoreError::Busy { path: path.into() }),
        Err(fs::TryLockError::Error(e)) => Err(disk(e)),
    }
}
