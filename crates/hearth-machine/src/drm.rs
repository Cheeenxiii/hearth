//! The questions that the kernel's GPU drivers answer on a render node.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;

use rustix::ioctl::{Opcode, Updater, ioctl, opcode};

/// The group of DRM's requests, and the first that belongs to the driver.
const DRM: u8 = b'd';
const DRIVER: u8 = 0x40;

/// `struct drm_amdgpu_info`, whose query takes no parameter here.
#[repr(C)]
struct AmdgpuInfo {
    return_pointer: u64,
    return_size: u32,
    query: u32,
    parameters: [u32; 4],
}

const AMDGPU_INFO: Opcode = opcode::write::<AmdgpuInfo>(DRM, DRIVER + 0x05);
const AMDGPU_INFO_DEV_INFO: u32 = 0x16;

/// The start of `struct drm_amdgpu_info_device`.
#[repr(C)]
#[derive(Default)]
struct AmdgpuDevice {
    identity: [u32; 8],
    /// In kilohertz.
    max_engine_clock: u64,
    max_memory_clock: u64,
    cu_active_number: u32,
    cu_ao_mask: u32,
}

/// The compute units that amdgpu counts, and their highest clock in kilohertz.
pub fn amdgpu_units(node: &File) -> io::Result<(u32, u64)> {
    let mut device = AmdgpuDevice::default();
    let mut info = AmdgpuInfo {
        return_pointer: (&raw mut device).expose_provenance() as u64,
        return_size: size_of::<AmdgpuDevice>() as u32,
        query: AMDGPU_INFO_DEV_INFO,
        parameters: [0; 4],
    };
    // SAFETY: the driver of `node` is amdgpu, whose request this is. It writes at most
    // `return_size` bytes at `return_pointer`, all of them integers of `device`.
    unsafe { ioctl(node, Updater::<AMDGPU_INFO, _>::new(&mut info))? };
    Ok((device.cu_active_number, device.max_engine_clock))
}

/// `struct drm_i915_getparam`.
#[repr(C)]
struct I915Getparam {
    param: i32,
    value: *mut i32,
}

const I915_GETPARAM: Opcode = opcode::read_write::<I915Getparam>(DRM, DRIVER + 0x06);
const I915_PARAM_EU_TOTAL: i32 = 34;

/// The execution units that i915 counts.
pub fn i915_units(node: &File) -> io::Result<i32> {
    let mut units = 0;
    let mut request = I915Getparam {
        param: I915_PARAM_EU_TOTAL,
        value: &raw mut units,
    };
    // SAFETY: the driver of `node` is i915, whose request this is. It writes one integer at
    // `value`.
    unsafe { ioctl(node, Updater::<I915_GETPARAM, _>::new(&mut request))? };
    Ok(units)
}

/// `struct drm_xe_device_query`.
#[repr(C)]
struct XeQuery {
    extensions: u64,
    query: u32,
    size: u32,
    data: u64,
    reserved: [u64; 2],
}

const XE_DEVICE_QUERY: Opcode = opcode::read_write::<XeQuery>(DRM, DRIVER);
const XE_QUERY_GT_TOPOLOGY: u32 = 5;

/// The masks of units that xe reports: a list of `struct drm_xe_query_topology_mask`.
pub fn xe_topology(node: &File) -> io::Result<Vec<u8>> {
    let mut query = XeQuery {
        extensions: 0,
        query: XE_QUERY_GT_TOPOLOGY,
        size: 0,
        data: 0,
        reserved: [0; 2],
    };
    // SAFETY: the driver of `node` is xe, whose request this is. With a size of 0 it only
    // writes the size of the answer in the request.
    unsafe { ioctl(node, Updater::<XE_DEVICE_QUERY, _>::new(&mut query))? };
    let mut masks = vec![0; query.size as usize];
    query.data = masks.as_mut_ptr().expose_provenance() as u64;
    // SAFETY: as above, and it writes `size` bytes at `data`, the length of `masks`.
    unsafe { ioctl(node, Updater::<XE_DEVICE_QUERY, _>::new(&mut query))? };
    Ok(masks)
}

/// `struct drm_nouveau_getparam`.
#[repr(C)]
struct NouveauGetparam {
    param: u64,
    value: u64,
}

const NOUVEAU_GETPARAM: Opcode = opcode::read_write::<NouveauGetparam>(DRM, DRIVER);
const NOUVEAU_GETPARAM_CHIPSET_ID: u64 = 11;
const NOUVEAU_GETPARAM_GRAPH_UNITS: u64 = 13;

/// The chipset that nouveau found, and the units that draw, packed in one number.
pub fn nouveau_units(node: &File) -> io::Result<(u64, u64)> {
    Ok((
        nouveau_parameter(node, NOUVEAU_GETPARAM_CHIPSET_ID)?,
        nouveau_parameter(node, NOUVEAU_GETPARAM_GRAPH_UNITS)?,
    ))
}

fn nouveau_parameter(node: &File, param: u64) -> io::Result<u64> {
    let mut request = NouveauGetparam { param, value: 0 };
    // SAFETY: the driver of `node` is nouveau, whose request this is. It writes nothing but
    // `value`.
    unsafe { ioctl(node, Updater::<NOUVEAU_GETPARAM, _>::new(&mut request))? };
    Ok(request.value)
}
