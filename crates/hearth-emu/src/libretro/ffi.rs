//! The subset of `libretro.h` (API version 1) that the host implements.

use std::ffi::{c_char, c_uint, c_void};

use hearth_rcheevos::Block;
use std::ptr;

pub const API_VERSION: c_uint = 1;

pub const DEVICE_JOYPAD: c_uint = 1;
pub const DEVICE_ANALOG: c_uint = 5;
pub const DEVICE_POINTER: c_uint = 6;
pub const DEVICE_ID_JOYPAD_MASK: c_uint = 256;
pub const DEVICE_INDEX_ANALOG_LEFT: c_uint = 0;
pub const DEVICE_INDEX_ANALOG_RIGHT: c_uint = 1;
pub const DEVICE_ID_ANALOG_X: c_uint = 0;
pub const DEVICE_ID_ANALOG_Y: c_uint = 1;
pub const DEVICE_ID_POINTER_X: c_uint = 0;
pub const DEVICE_ID_POINTER_Y: c_uint = 1;
pub const DEVICE_ID_POINTER_PRESSED: c_uint = 2;
pub const DEVICE_ID_POINTER_COUNT: c_uint = 3;

pub const MEMORY_SAVE_RAM: c_uint = 0;
pub const MEMORY_RTC: c_uint = 1;

/// Commands with this bit may be ignored by frontends; the host treats them
/// like any other command.
pub const ENVIRONMENT_EXPERIMENTAL: c_uint = 0x10000;

pub const ENVIRONMENT_GET_CAN_DUPE: c_uint = 3;
pub const ENVIRONMENT_SET_MESSAGE: c_uint = 6;
pub const ENVIRONMENT_SHUTDOWN: c_uint = 7;
pub const ENVIRONMENT_SET_PERFORMANCE_LEVEL: c_uint = 8;
pub const ENVIRONMENT_GET_SYSTEM_DIRECTORY: c_uint = 9;
pub const ENVIRONMENT_SET_PIXEL_FORMAT: c_uint = 10;
pub const ENVIRONMENT_SET_INPUT_DESCRIPTORS: c_uint = 11;
pub const ENVIRONMENT_SET_DISK_CONTROL_INTERFACE: c_uint = 13;
pub const ENVIRONMENT_SET_HW_RENDER: c_uint = 14;
pub const ENVIRONMENT_GET_VARIABLE: c_uint = 15;
pub const ENVIRONMENT_SET_VARIABLES: c_uint = 16;
pub const ENVIRONMENT_GET_VARIABLE_UPDATE: c_uint = 17;
pub const ENVIRONMENT_SET_SUPPORT_NO_GAME: c_uint = 18;
pub const ENVIRONMENT_GET_RUMBLE_INTERFACE: c_uint = 23;
pub const ENVIRONMENT_GET_SAVE_DIRECTORY: c_uint = 31;
pub const ENVIRONMENT_SET_SYSTEM_AV_INFO: c_uint = 32;
pub const ENVIRONMENT_SET_CONTROLLER_INFO: c_uint = 35;
pub const ENVIRONMENT_SET_MEMORY_MAPS: c_uint = 36;
pub const ENVIRONMENT_SET_GEOMETRY: c_uint = 37;
pub const ENVIRONMENT_GET_USERNAME: c_uint = 38;
pub const ENVIRONMENT_GET_LANGUAGE: c_uint = 39;
pub const ENVIRONMENT_GET_INPUT_BITMASKS: c_uint = 51;
pub const ENVIRONMENT_GET_CORE_OPTIONS_VERSION: c_uint = 52;
pub const ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY: c_uint = 55;
pub const ENVIRONMENT_GET_PREFERRED_HW_RENDER: c_uint = 56;
pub const ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION: c_uint = 57;
pub const ENVIRONMENT_SET_DISK_CONTROL_EXT_INTERFACE: c_uint = 58;
pub const ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION: c_uint = 59;
pub const ENVIRONMENT_SET_MESSAGE_EXT: c_uint = 60;
pub const ENVIRONMENT_GET_TARGET_SAMPLE_RATE: c_uint = 81;

pub const LANGUAGE_ENGLISH: c_uint = 0;

/// `enum retro_hw_context_type`.
pub const HW_CONTEXT_OPENGLES3: c_uint = 4;
/// OpenGL ES of the version given beside it.
pub const HW_CONTEXT_OPENGLES_VERSION: c_uint = 5;

/// `RETRO_HW_FRAME_BUFFER_VALID`: given for a frame's pixels, says that the core drew it in
/// the framebuffer of its rendering context.
pub const HW_FRAME_BUFFER_VALID: *const c_void = ptr::without_provenance(usize::MAX);

pub const RUMBLE_STRONG: c_uint = 0;
pub const RUMBLE_WEAK: c_uint = 1;

pub const PIXEL_FORMAT_0RGB1555: c_uint = 0;
pub const PIXEL_FORMAT_XRGB8888: c_uint = 1;
pub const PIXEL_FORMAT_RGB565: c_uint = 2;

#[repr(C)]
pub struct SystemInfo {
    pub library_name: *const c_char,
    pub library_version: *const c_char,
    pub valid_extensions: *const c_char,
    pub need_fullpath: bool,
    pub block_extract: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GameGeometry {
    pub base_width: c_uint,
    pub base_height: c_uint,
    pub max_width: c_uint,
    pub max_height: c_uint,
    pub aspect_ratio: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SystemTiming {
    pub fps: f64,
    pub sample_rate: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SystemAvInfo {
    pub geometry: GameGeometry,
    pub timing: SystemTiming,
}

#[repr(C)]
pub struct GameInfo {
    pub path: *const c_char,
    pub data: *const c_void,
    pub size: usize,
    pub meta: *const c_char,
}

#[repr(C)]
pub struct Variable {
    pub key: *const c_char,
    pub value: *const c_char,
}

/// `struct retro_memory_map`.
#[repr(C)]
pub struct MemoryMap {
    pub descriptors: *const Block,
    pub num_descriptors: c_uint,
}

/// `struct retro_controller_description`.
#[repr(C)]
pub struct ControllerDescription {
    pub desc: *const c_char,
    pub id: c_uint,
}

/// `struct retro_controller_info`: the controllers of one port.
#[repr(C)]
pub struct ControllerInfo {
    pub types: *const ControllerDescription,
    pub num_types: c_uint,
}

pub type EnvironmentFn = unsafe extern "C" fn(cmd: c_uint, data: *mut c_void) -> bool;
pub type VideoRefreshFn =
    unsafe extern "C" fn(data: *const c_void, width: c_uint, height: c_uint, pitch: usize);
pub type AudioSampleFn = unsafe extern "C" fn(left: i16, right: i16);
pub type AudioSampleBatchFn = unsafe extern "C" fn(data: *const i16, frames: usize) -> usize;
pub type InputPollFn = unsafe extern "C" fn();
pub type InputStateFn =
    unsafe extern "C" fn(port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16;

/// `retro_set_rumble_state_t`; `effect` is an `enum retro_rumble_effect`,
/// read as an integer so that an unknown value is refused rather than
/// becoming an invalid enum.
pub type SetRumbleStateFn =
    unsafe extern "C" fn(port: c_uint, effect: c_uint, strength: u16) -> bool;

/// `struct retro_rumble_interface`.
#[repr(C)]
pub struct RumbleInterface {
    pub set_rumble_state: SetRumbleStateFn,
}

/// `struct retro_disk_control_callback`. An image index equal to the number of
/// images stands for no disc.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DiskControlCallback {
    pub set_eject_state: Option<unsafe extern "C" fn(ejected: bool) -> bool>,
    pub get_eject_state: Option<unsafe extern "C" fn() -> bool>,
    pub get_image_index: Option<unsafe extern "C" fn() -> c_uint>,
    pub set_image_index: Option<unsafe extern "C" fn(index: c_uint) -> bool>,
    pub get_num_images: Option<unsafe extern "C" fn() -> c_uint>,
    pub replace_image_index:
        Option<unsafe extern "C" fn(index: c_uint, info: *const GameInfo) -> bool>,
    pub add_image_index: Option<unsafe extern "C" fn() -> bool>,
}

/// `struct retro_disk_control_ext_callback`, which starts with the fields of the
/// one before.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DiskControlExtCallback {
    pub base: DiskControlCallback,
    pub set_initial_image: Option<unsafe extern "C" fn(index: c_uint, path: *const c_char) -> bool>,
    pub get_image_path:
        Option<unsafe extern "C" fn(index: c_uint, path: *mut c_char, len: usize) -> bool>,
    pub get_image_label:
        Option<unsafe extern "C" fn(index: c_uint, label: *mut c_char, len: usize) -> bool>,
}

pub type HwGetCurrentFramebufferFn = unsafe extern "C" fn() -> usize;
/// `retro_hw_get_proc_address_t`; the address is null when there is no such function.
pub type HwGetProcAddressFn = unsafe extern "C" fn(name: *const c_char) -> *const c_void;

/// `struct retro_hw_render_callback`; `context_type` is an `enum
/// retro_hw_context_type`, read as an integer like `effect` above.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HwRenderCallback {
    pub context_type: c_uint,
    pub context_reset: Option<unsafe extern "C" fn()>,
    /// Set by the host.
    pub get_current_framebuffer: Option<HwGetCurrentFramebufferFn>,
    /// Set by the host.
    pub get_proc_address: Option<HwGetProcAddressFn>,
    pub depth: bool,
    pub stencil: bool,
    pub bottom_left_origin: bool,
    pub version_major: c_uint,
    pub version_minor: c_uint,
    pub cache_context: bool,
    pub context_destroy: Option<unsafe extern "C" fn()>,
    pub debug_context: bool,
}
