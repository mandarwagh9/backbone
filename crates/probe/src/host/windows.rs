use super::Cores;
use std::{
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives},
        System::SystemInformation::{
            GetLogicalProcessorInformationEx, GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW,
            RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
        },
    },
    core::PCWSTR,
};
use windows_registry::LOCAL_MACHINE;

pub fn os_version() -> Option<String> {
    // GetVersionEx reports an old version to programs without a manifest. This call does not.
    let mut info =
        OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: `info` is valid for writes and its size field is set.
    let status = unsafe { RtlGetVersion(&mut info) };
    status.is_ok().then(|| format!("{}.{}.{}", info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber))
}

pub fn cpu_name() -> Option<String> {
    let key = LOCAL_MACHINE.open(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0").ok()?;
    let name = key.get_string("ProcessorNameString").ok()?;
    let name = name.trim_matches(['\0', ' ']);
    (!name.is_empty()).then(|| name.to_string())
}

fn memory_status() -> Option<MEMORYSTATUSEX> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is valid for writes and its length field is set.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status)
}

pub fn ram_total() -> Option<u64> {
    memory_status().map(|s| s.ullTotalPhys)
}

pub fn ram_available() -> Option<u64> {
    memory_status().map(|s| s.ullAvailPhys)
}

pub fn disk_free(dir: &Path) -> Option<u64> {
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: `wide` is null-terminated and outlives the call, `free` is valid for writes.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// The roots of all drives, such as `C:\\`. None of them is touched, because a drive on the network that is
/// not there would take seconds.
pub fn drives() -> Vec<PathBuf> {
    // SAFETY: a plain call without arguments.
    let there = unsafe { GetLogicalDrives() };
    let letters = ('A'..='Z').enumerate().filter(|(i, _)| there & (1 << i) != 0);
    letters.map(|(_, letter)| format!("{letter}:\\").into()).collect()
}

pub fn cores() -> Cores {
    read_cores().unwrap_or_default()
}

fn read_cores() -> Option<Cores> {
    let mut len = 0u32;
    // SAFETY: a null buffer with length 0 asks only for the size needed. It reports an error by
    // design, so the result is ignored and `len` is checked.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut len) };
    if len == 0 {
        return None;
    }
    // u64 elements give the buffer the 8-byte alignment that the records need.
    let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
    let start = buffer.as_mut_ptr().cast::<u8>();
    // SAFETY: the buffer is aligned and at least `len` bytes long.
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(start.cast()), &mut len) }.ok()?;

    // One (efficiency class, thread count) per physical core.
    let mut found: Vec<(u8, u32)> = Vec::new();
    let mut offset = 0usize;
    while offset < len as usize {
        // SAFETY: Windows wrote whole records into the first `len` bytes, each `Size` bytes long,
        // so `offset` always lands on the start of one.
        let (class, threads, size) = unsafe {
            let record = start.add(offset).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
            let core = &raw const (*record).Anonymous.Processor;
            let groups = (&raw const (*core).GroupMask).cast();
            let threads = (0..(*core).GroupCount as usize)
                .map(|i| {
                    let group: *const windows::Win32::System::SystemInformation::GROUP_AFFINITY = groups;
                    (*group.add(i)).Mask.count_ones()
                })
                .sum::<u32>();
            ((*core).EfficiencyClass, threads, (*record).Size)
        };
        if size == 0 {
            return None;
        }
        found.push((class, threads));
        offset += size as usize;
    }

    // A higher class is a faster core. All cores share one class on ordinary CPUs.
    let fastest = found.iter().map(|c| c.0).max()?;
    let performance = found.iter().filter(|c| c.0 == fastest).count();
    Some(Cores {
        physical: Some(found.len() as u32),
        logical: Some(found.iter().map(|c| c.1).sum()),
        performance: (performance < found.len()).then_some(performance as u32),
    })
}
