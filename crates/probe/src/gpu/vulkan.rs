//! Asks Vulkan for its devices and memory heaps.
//!
//! This loads vendor drivers into the process. Call it through [`super::isolate`] so that a
//! driver fault cannot take the program down.

use super::{Heap, VulkanDevice, VulkanKind};
use ash::{ext, vk};
use std::ffi::CStr;

pub fn read() -> Result<Vec<VulkanDevice>, String> {
    // SAFETY: loading the system Vulkan loader runs its initialisers, which is the normal way in.
    let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("Vulkan is not installed: {e}"))?;
    let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
    let info = vk::InstanceCreateInfo::default().application_info(&app);
    // SAFETY: `info` and `app` outlive the call.
    let instance =
        unsafe { entry.create_instance(&info, None) }.map_err(|e| format!("Vulkan could not start: {e}"))?;
    // SAFETY: the instance is valid until it is destroyed below.
    let devices = unsafe { instance.enumerate_physical_devices() }
        .map_err(|e| format!("Vulkan could not list devices: {e}"));
    let out = devices.map(|list| list.into_iter().map(|d| describe(&instance, d)).collect());
    // SAFETY: nothing created from the instance is used after this point.
    unsafe { instance.destroy_instance(None) };
    out
}

fn describe(instance: &ash::Instance, device: vk::PhysicalDevice) -> VulkanDevice {
    // SAFETY: `device` came from this instance, and the instance is alive for the whole function.
    let (basic, extensions) = unsafe {
        (
            instance.get_physical_device_properties(device),
            instance.enumerate_device_extension_properties(device).unwrap_or_default(),
        )
    };
    let has = |name: &CStr| extensions.iter().any(|e| e.extension_name_as_c_str() == Ok(name));
    let has_budget = has(ext::memory_budget::NAME);
    let has_bus = has(ext::pci_bus_info::NAME);
    let has_driver = has(ash::khr::driver_properties::NAME) || basic.api_version >= vk::API_VERSION_1_2;

    let mut id = vk::PhysicalDeviceIDProperties::default();
    let mut bus = vk::PhysicalDevicePCIBusInfoPropertiesEXT::default();
    let mut driver = vk::PhysicalDeviceDriverProperties::default();
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let mut memory = vk::PhysicalDeviceMemoryProperties2::default();
    if has_budget {
        memory = memory.push_next(&mut budget);
    }
    // The "2" queries need a Vulkan 1.1 device. A 1.0 device still gets the basic answers.
    let modern = basic.api_version >= vk::API_VERSION_1_1;
    // SAFETY: every struct chained here matches an extension or version checked above.
    let props = unsafe {
        if modern {
            let mut props = vk::PhysicalDeviceProperties2::default().push_next(&mut id);
            if has_bus {
                props = props.push_next(&mut bus);
            }
            if has_driver {
                props = props.push_next(&mut driver);
            }
            instance.get_physical_device_properties2(device, &mut props);
            instance.get_physical_device_memory_properties2(device, &mut memory);
            memory.memory_properties
        } else {
            instance.get_physical_device_memory_properties(device)
        }
    };

    let heaps = (0..props.memory_heap_count as usize)
        .map(|i| Heap {
            bytes: props.memory_heaps[i].size,
            device_local: props.memory_heaps[i].flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL),
            free_bytes: (modern && has_budget)
                .then(|| budget.heap_budget[i].saturating_sub(budget.heap_usage[i])),
        })
        .collect();

    VulkanDevice {
        name: text(basic.device_name_as_c_str()),
        vendor_id: basic.vendor_id,
        device_id: basic.device_id,
        kind: match basic.device_type {
            vk::PhysicalDeviceType::INTEGRATED_GPU => VulkanKind::Integrated,
            vk::PhysicalDeviceType::DISCRETE_GPU => VulkanKind::Discrete,
            vk::PhysicalDeviceType::CPU => VulkanKind::Cpu,
            _ => VulkanKind::Other,
        },
        luid: (modern && id.device_luid_valid == vk::TRUE).then(|| u64::from_le_bytes(id.device_luid)),
        bus: (modern && has_bus).then(|| {
            format!(
                "{:04x}:{:02x}:{:02x}.{:x}",
                bus.pci_domain, bus.pci_bus, bus.pci_device, bus.pci_function
            )
        }),
        // Mesa's "Dozen" runs Vulkan on top of Direct3D 12, so it repeats a GPU already listed.
        translated: modern && has_driver && driver.driver_id == vk::DriverId::MESA_DOZEN,
        driver: (modern && has_driver).then(|| text(driver.driver_info_as_c_str())).filter(|s| !s.is_empty()),
        heaps,
    }
}

fn text(s: Result<&CStr, std::ffi::FromBytesUntilNulError>) -> String {
    s.map(|s| s.to_string_lossy().trim().to_string()).unwrap_or_default()
}
