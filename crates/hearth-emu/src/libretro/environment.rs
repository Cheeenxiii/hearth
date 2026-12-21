//! Answers to the core's environment requests.
//!
//! The host offers only what a console game needs. It shows nothing on the
//! core's behalf: messages a core would display are logged, so a game never
//! looks like it runs in an emulator.
#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_uint, c_void};

use super::core::{c_str, set_rumble_state};
use super::{Frontend, Geometry, PixelFormat, Timing, ffi};

/// The host's side of the environment, alive as long as the core.
pub struct Environment {
    pub pixel_format: PixelFormat,
    save_directory: CString,
    /// Option key to the value the host reports: the core's default.
    variables: HashMap<CString, CString>,
}

impl Environment {
    pub fn new(save_directory: CString) -> Environment {
        Environment {
            pixel_format: PixelFormat::Xrgb1555,
            save_directory,
            variables: HashMap::new(),
        }
    }

    /// Handles one request. Returns whether it is supported.
    ///
    /// # Safety
    /// `data` points to the type libretro defines for `command`, valid for
    /// the duration of the call.
    pub unsafe fn handle(
        &mut self,
        command: c_uint,
        data: *mut c_void,
        frontend: Option<&mut dyn Frontend>,
    ) -> bool {
        match command {
            ffi::ENVIRONMENT_GET_CAN_DUPE | ffi::ENVIRONMENT_GET_INPUT_BITMASKS => {
                // SAFETY: both commands take a `bool *`, which may be null
                // when the core only probes for support.
                unsafe { write(data.cast::<bool>(), true) };
                true
            }
            ffi::ENVIRONMENT_SET_PIXEL_FORMAT => {
                // SAFETY: the command takes `const enum retro_pixel_format *`;
                // it is read as an integer so an unknown value is refused
                // rather than becoming an invalid enum.
                let Some(value) = (unsafe { read(data.cast::<c_uint>()) }) else {
                    return false;
                };
                match PixelFormat::from_raw(value) {
                    Some(format) => {
                        self.pixel_format = format;
                        true
                    }
                    None => false,
                }
            }
            ffi::ENVIRONMENT_GET_SYSTEM_DIRECTORY => {
                // The image ships no firmware: a null directory says so.
                // SAFETY: the command takes `const char **`.
                unsafe { write(data.cast::<*const c_char>(), std::ptr::null()) };
                true
            }
            ffi::ENVIRONMENT_GET_SAVE_DIRECTORY => {
                // SAFETY: the command takes `const char **`; the string lives
                // as long as the core.
                unsafe { write(data.cast::<*const c_char>(), self.save_directory.as_ptr()) };
                true
            }
            ffi::ENVIRONMENT_GET_RUMBLE_INTERFACE => {
                // SAFETY: the command takes a `struct retro_rumble_interface *`
                // that the core owns and the frontend fills.
                unsafe {
                    write(
                        data.cast::<ffi::RumbleInterface>(),
                        ffi::RumbleInterface { set_rumble_state },
                    )
                };
                true
            }
            ffi::ENVIRONMENT_SET_VARIABLES => {
                // SAFETY: the command takes an array of `retro_variable`
                // ended by a null key.
                unsafe { self.set_variables(data.cast::<ffi::Variable>()) };
                true
            }
            ffi::ENVIRONMENT_GET_VARIABLE => {
                // SAFETY: the command takes a `retro_variable *`.
                unsafe { self.get_variable(data.cast::<ffi::Variable>()) }
            }
            ffi::ENVIRONMENT_GET_VARIABLE_UPDATE => {
                // SAFETY: the command takes a `bool *`.
                unsafe { write(data.cast::<bool>(), false) };
                true
            }
            ffi::ENVIRONMENT_GET_LANGUAGE => {
                // SAFETY: the command takes `unsigned *`.
                unsafe { write(data.cast::<c_uint>(), ffi::LANGUAGE_ENGLISH) };
                true
            }
            ffi::ENVIRONMENT_SET_MESSAGE | ffi::ENVIRONMENT_SET_MESSAGE_EXT => {
                // Both structures start with `const char *msg`.
                // SAFETY: `data` points to a structure whose first field is
                // a NUL-terminated string.
                if let Some(message) =
                    unsafe { read(data.cast::<*const c_char>()) }.and_then(|p| unsafe { c_str(p) })
                {
                    tracing::info!(message = %message.to_string_lossy(), "core message");
                }
                true
            }
            ffi::ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION => {
                // SAFETY: the command takes `unsigned *`.
                unsafe { write(data.cast::<c_uint>(), 1) };
                true
            }
            ffi::ENVIRONMENT_SET_GEOMETRY => {
                // SAFETY: the command takes `const struct retro_game_geometry *`.
                let Some(geometry) = (unsafe { read(data.cast::<ffi::GameGeometry>()) }) else {
                    return false;
                };
                if let Some(frontend) = frontend {
                    frontend.geometry_changed(Geometry::from(geometry));
                }
                true
            }
            ffi::ENVIRONMENT_SET_SYSTEM_AV_INFO => {
                // SAFETY: the command takes `const struct retro_system_av_info *`.
                let Some(info) = (unsafe { read(data.cast::<ffi::SystemAvInfo>()) }) else {
                    return false;
                };
                if let Some(frontend) = frontend {
                    frontend.geometry_changed(Geometry::from(info.geometry));
                    frontend.timing_changed(Timing::from(info.timing));
                }
                true
            }
            // Accepted and not needed: the host maps controllers by
            // position, and keeps no performance or memory-map policy.
            ffi::ENVIRONMENT_SET_PERFORMANCE_LEVEL
            | ffi::ENVIRONMENT_SET_INPUT_DESCRIPTORS
            | ffi::ENVIRONMENT_SET_CONTROLLER_INFO
            | ffi::ENVIRONMENT_SET_MEMORY_MAPS
            | ffi::ENVIRONMENT_SET_CORE_OPTIONS_DISPLAY => true,
            // Version 0: cores declare their options with SET_VARIABLES.
            ffi::ENVIRONMENT_GET_CORE_OPTIONS_VERSION => {
                // SAFETY: the command takes `unsigned *`.
                unsafe { write(data.cast::<c_uint>(), 0) };
                true
            }
            ffi::ENVIRONMENT_SET_SUPPORT_NO_GAME => false,
            _ => {
                tracing::debug!(command, "unsupported environment request");
                false
            }
        }
    }

    /// # Safety
    /// `list` is null or an array of `retro_variable` ended by a null key.
    unsafe fn set_variables(&mut self, mut list: *const ffi::Variable) {
        self.variables.clear();
        loop {
            // SAFETY: guaranteed by the caller; the array ends with a null key.
            let Some(entry) = (unsafe { list.as_ref() }) else {
                return;
            };
            // SAFETY: keys are NUL-terminated strings; a null key ends the
            // array.
            let Some(key) = (unsafe { c_str(entry.key) }) else {
                return;
            };
            // SAFETY: values are null or NUL-terminated strings.
            match unsafe { c_str(entry.value) }.and_then(default_value) {
                Some(default) => {
                    self.variables.insert(key.to_owned(), default);
                }
                None => tracing::warn!(key = %key.to_string_lossy(), "malformed core option"),
            }
            // SAFETY: the entry is not the terminator, so the next one exists.
            list = unsafe { list.add(1) };
        }
    }

    /// # Safety
    /// `variable` is null or a valid `retro_variable` whose key is a
    /// NUL-terminated string.
    unsafe fn get_variable(&self, variable: *mut ffi::Variable) -> bool {
        // SAFETY: guaranteed by the caller.
        let Some(variable) = (unsafe { variable.as_mut() }) else {
            return false;
        };
        // SAFETY: guaranteed by the caller.
        let Some(key) = (unsafe { c_str(variable.key) }) else {
            return false;
        };
        match self.variables.get(key) {
            Some(value) => {
                variable.value = value.as_ptr();
                true
            }
            None => false,
        }
    }
}

/// The default of a legacy option, `"Description; default|other|..."`.
fn default_value(declaration: &CStr) -> Option<CString> {
    let declaration = declaration.to_bytes();
    let separator = declaration.windows(2).position(|w| w == b"; ")?;
    let values = &declaration[separator + 2..];
    let default = values.split(|&b| b == b'|').next()?;
    CString::new(default).ok()
}

/// # Safety
/// `pointer` is null or valid for writes of `T`.
unsafe fn write<T>(pointer: *mut T, value: T) {
    if !pointer.is_null() {
        // SAFETY: guaranteed by the caller.
        unsafe { pointer.write(value) };
    }
}

/// # Safety
/// `pointer` is null or valid for reads of `T`.
unsafe fn read<T: Copy>(pointer: *const T) -> Option<T> {
    // SAFETY: guaranteed by the caller.
    (!pointer.is_null()).then(|| unsafe { pointer.read() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_listed_value_is_the_default() {
        let parse = |s: &CStr| default_value(s).map(|v| v.into_string().unwrap_or_default());
        assert_eq!(parse(c"Color correction; OFF|GBA|Auto"), Some("OFF".into()));
        assert_eq!(parse(c"Solar sensor level; 0"), Some("0".into()));
        assert_eq!(parse(c"No values"), None);
    }

    #[test]
    fn the_rumble_interface_is_answered_and_refuses_outside_a_frame() {
        let mut environment = Environment::new(CString::default());
        let mut interface = std::mem::MaybeUninit::<ffi::RumbleInterface>::uninit();
        // SAFETY: the command takes a `struct retro_rumble_interface *`.
        let answered = unsafe {
            environment.handle(
                ffi::ENVIRONMENT_GET_RUMBLE_INTERFACE,
                interface.as_mut_ptr().cast(),
                None,
            )
        };
        assert!(answered);
        // SAFETY: the answer filled the only field of the structure.
        let interface = unsafe { interface.assume_init() };
        // SAFETY: the function may be called at any time; with no session
        // active it has no controller to drive.
        let accepted = unsafe { (interface.set_rumble_state)(0, ffi::RUMBLE_STRONG, u16::MAX) };
        assert!(!accepted);
    }
}
