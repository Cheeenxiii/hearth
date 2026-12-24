//! Whether a driver offers the Vulkan with which Proton draws Direct3D.
#![allow(unsafe_code)]

use anyhow::Context as _;
use ash::{Entry, vk};

/// What dxvk-sarek asks for, the build of DXVK that Proton takes for older GPUs.
const NEEDED: u32 = vk::API_VERSION_1_1;

/// Whether a GPU of the machine has it.
pub fn is_offered() -> anyhow::Result<bool> {
    // SAFETY: this loads the Vulkan loader of the system, whose initialization has no
    // requirement of its own.
    let entry = unsafe { Entry::load() }.context("no Vulkan loader")?;
    let application = vk::ApplicationInfo::default().api_version(NEEDED);
    let info = vk::InstanceCreateInfo::default().application_info(&application);
    // SAFETY: `info` is valid and outlives the call, and asks for no layer or extension.
    let instance = match unsafe { entry.create_instance(&info, None) } {
        Ok(instance) => instance,
        // No driver, or none later than 1.0.
        Err(vk::Result::ERROR_INCOMPATIBLE_DRIVER) => return Ok(false),
        Err(error) => return Err(error).context("cannot start Vulkan"),
    };
    // SAFETY: the instance is alive, and so are its devices as long as it is.
    let offered = unsafe { instance.enumerate_physical_devices() }.map(|devices| {
        devices.into_iter().any(|device| {
            // SAFETY: as above.
            let properties = unsafe { instance.get_physical_device_properties(device) };
            properties.api_version >= NEEDED
        })
    });
    // SAFETY: nothing made from the instance is left.
    unsafe { instance.destroy_instance(None) };
    offered.context("cannot list the GPUs")
}
