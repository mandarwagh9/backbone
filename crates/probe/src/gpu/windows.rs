//! Windows graphics APIs and the display driver's registry entry.

use super::{DxAdapter, RegistryAdapter};
use windows::Win32::{
    Foundation::LUID,
    Graphics::{
        DXCore::{
            DXCoreAdapterProperty, DXCoreCreateAdapterFactory, IDXCoreAdapter, IDXCoreAdapterFactory,
            IsHardware, IsIntegrated,
        },
        Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MEMORY_SEGMENT_GROUP,
            DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL,
            DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter1, IDXGIAdapter3, IDXGIFactory1,
        },
    },
};
use windows::core::Interface;
use windows_registry::LOCAL_MACHINE;

pub fn dx_adapters() -> Result<Vec<DxAdapter>, String> {
    // SAFETY: plain COM factory creation with no preconditions.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.map_err(|e| format!("DXGI: {e}"))?;
    // DXCore is missing before Windows 10 version 2004. Its answers are a bonus.
    // SAFETY: as above.
    let dxcore: Option<IDXCoreAdapterFactory> = unsafe { DXCoreCreateAdapterFactory() }.ok();
    let mut out = Vec::new();
    // SAFETY: indexes are tried in order until the factory says there are no more.
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(out.len() as u32) } {
        // SAFETY: the adapter is a live COM object.
        let desc = unsafe { adapter.GetDesc1() }.map_err(|e| format!("DXGI: {e}"))?;
        let core: Option<IDXCoreAdapter> = dxcore
            .as_ref()
            // SAFETY: the LUID came from DXGI for this adapter.
            .and_then(|f| unsafe { f.GetAdapterByLuid(&desc.AdapterLuid) }.ok());
        let len = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
        let software = desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
        out.push(DxAdapter {
            name: String::from_utf16_lossy(&desc.Description[..len]).trim().to_string(),
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            luid: luid(desc.AdapterLuid),
            software: software || core.as_ref().and_then(|c| flag(c, IsHardware)) == Some(false),
            integrated: core.as_ref().and_then(|c| flag(c, IsIntegrated)),
            dedicated_bytes: desc.DedicatedVideoMemory as u64,
            shared_bytes: desc.SharedSystemMemory as u64,
            local_free_bytes: free(&adapter, DXGI_MEMORY_SEGMENT_GROUP_LOCAL),
            shared_free_bytes: free(&adapter, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL),
        });
    }
    Ok(out)
}

fn luid(l: LUID) -> u64 {
    (l.HighPart as u32 as u64) << 32 | l.LowPart as u64
}

fn flag(adapter: &IDXCoreAdapter, property: DXCoreAdapterProperty) -> Option<bool> {
    let mut value = 0u8;
    // SAFETY: both properties are one-byte booleans, and `value` is one writable byte.
    unsafe { adapter.GetProperty(property, 1, (&raw mut value).cast()) }.ok()?;
    Some(value != 0)
}

fn free(adapter: &IDXGIAdapter1, group: DXGI_MEMORY_SEGMENT_GROUP) -> Option<u64> {
    let adapter: IDXGIAdapter3 = adapter.cast().ok()?;
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: `info` is valid for writes. Node 0 always exists.
    unsafe { adapter.QueryVideoMemoryInfo(0, group, &mut info) }.ok()?;
    Some(info.Budget.saturating_sub(info.CurrentUsage))
}

/// Display adapter class key. Entries stay behind after a card is removed, so these readings are
/// only ever attached to a device that another source found.
const DISPLAY_CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

pub fn registry_adapters() -> Result<Vec<RegistryAdapter>, String> {
    let class = LOCAL_MACHINE.open(DISPLAY_CLASS).map_err(|e| format!("display driver registry: {e}"))?;
    let names = class.keys().map_err(|e| format!("display driver registry: {e}"))?;
    let mut out = Vec::new();
    for name in names.filter(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit())) {
        let Ok(key) = class.open(&name) else { continue };
        let id = key.get_string("MatchingDeviceId").unwrap_or_default();
        out.push(RegistryAdapter {
            name: key.get_string("DriverDesc").unwrap_or_default(),
            vendor_id: hex_after(&id, "ven_"),
            device_id: hex_after(&id, "dev_"),
            driver: key.get_string("DriverVersion").ok(),
            memory_bytes: integer(&key, "HardwareInformation.qwMemorySize"),
            memory_bytes_32bit: integer(&key, "HardwareInformation.MemorySize"),
        });
    }
    Ok(out)
}

/// Drivers store this either as a number or as raw little-endian bytes.
fn integer(key: &windows_registry::Key, name: &str) -> Option<u64> {
    let value = key.get_value(name).ok()?;
    let bytes: &[u8] = &value;
    match bytes.len() {
        8 => Some(u64::from_le_bytes(bytes.try_into().ok()?)),
        4 => Some(u32::from_le_bytes(bytes.try_into().ok()?) as u64),
        _ => None,
    }
}

fn hex_after(id: &str, marker: &str) -> Option<u32> {
    let id = id.to_ascii_lowercase();
    let start = id.find(marker)? + marker.len();
    u32::from_str_radix(id.get(start..start + 4)?, 16).ok()
}
