//! What Linux and macOS have in common.

use std::{ffi::CString, os::unix::ffi::OsStrExt, path::Path};

// The two systems use different sizes for these numbers.
#[allow(clippy::unnecessary_cast)]
pub fn disk_free(dir: &Path) -> Option<u64> {
    let path = CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: an all-zero statvfs is a valid value to be overwritten.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is null-terminated and `stat` is valid for writes.
    let ok = unsafe { libc::statvfs(path.as_ptr(), &mut stat) } == 0;
    ok.then(|| stat.f_bavail as u64 * stat.f_frsize as u64)
}
