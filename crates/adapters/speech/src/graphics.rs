#![allow(unsafe_code)]

use ash::{Entry, vk};

pub fn has_vulkan() -> bool {
    unsafe { probe() }.unwrap_or(false)
}

unsafe fn probe() -> Option<bool> {
    unsafe {
        let entry = Entry::load().ok()?;
        let version = entry.try_enumerate_instance_version().ok()??;
        if version < vk::API_VERSION_1_2 {
            return Some(false);
        }
        let application = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_2);
        let settings = vk::InstanceCreateInfo::default().application_info(&application);
        let instance = entry.create_instance(&settings, None).ok()?;
        let devices = instance.enumerate_physical_devices();
        instance.destroy_instance(None);
        Some(!devices.ok()?.is_empty())
    }
}
