//! Answers to the core's environment requests.
//!
//! The host offers only what a console game needs. It shows nothing on the
//! core's behalf: messages a core would display are logged, so a game never
//! looks like it runs in an emulator.
#![allow(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_uint, c_void};
use std::str::FromStr;

use hearth_rcheevos::Block;

use super::controllers::Ports;
use super::core::{c_str, current_framebuffer, proc_address, set_rumble_state};
use super::drive::DiskControl;
use super::hardware::HardwareRequest;
use super::{Frontend, Geometry, PixelFormat, TARGET_SAMPLE_RATE, Timing, ffi};

/// The name a console's own settings hold for its owner, for the cores whose
/// console has such a setting: games greet the player by it.
const PLAYER_NAME: &CStr = c"Player";

/// A value for one of the core's options, in place of the core's default:
/// `--option <key>=<value>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionOverride {
    key: CString,
    value: CString,
}

impl FromStr for OptionOverride {
    type Err = String;

    fn from_str(argument: &str) -> Result<OptionOverride, String> {
        let (key, value) = argument
            .split_once('=')
            .filter(|(key, _)| !key.is_empty())
            .ok_or("expected <key>=<value>")?;
        let c_string = |text: &str| CString::new(text).map_err(|_| "contains a NUL byte");
        Ok(OptionOverride {
            key: c_string(key)?,
            value: c_string(value)?,
        })
    }
}

/// The host's side of the environment, alive as long as the core.
pub struct Environment {
    pub pixel_format: PixelFormat,
    /// What the core last declared with `SET_CONTROLLER_INFO`.
    pub(super) ports: Ports,
    /// The rendering context the core asked for, if it draws with the GPU.
    pub(super) hardware: Option<HardwareRequest>,
    /// The core is loading its game: only then may it ask for a rendering
    /// context, since the format of its frames is settled after.
    pub(super) loading: bool,
    /// Width and height of the framebuffer the core was given, if it draws
    /// with the GPU.
    pub(super) framebuffer: Option<(u32, u32)>,
    /// The disc drive of the console, if the core lets the host change discs.
    pub(super) disk_control: Option<DiskControl>,
    /// The console's memory, as the core last described it with `SET_MEMORY_MAPS`.
    pub(super) memory_blocks: Vec<Block>,
    /// The core described it again since the host last looked.
    pub(super) memory_blocks_changed: bool,
    save_directory: CString,
    system_directory: CString,
    /// What the manifest sets: option key to value.
    overrides: HashMap<CString, CString>,
    /// An override changed since the core last asked whether one did.
    overrides_changed: bool,
    /// What the core last declared with `SET_VARIABLES`: option key to its
    /// values, the core's default first. The value the host reports for a key
    /// is derived from this and `overrides` when the core asks.
    declared: HashMap<CString, Vec<CString>>,
    /// Override keys already reported as requested without being declared.
    reported: HashSet<CString>,
    /// The last message logged: a core can repeat one without end when a game
    /// crashes.
    message: Option<CString>,
}

impl Environment {
    pub fn new(
        save_directory: CString,
        system_directory: CString,
        overrides: Vec<OptionOverride>,
    ) -> Environment {
        Environment {
            pixel_format: PixelFormat::Xrgb1555,
            ports: Ports::default(),
            hardware: None,
            loading: false,
            framebuffer: None,
            disk_control: None,
            memory_blocks: Vec::new(),
            memory_blocks_changed: false,
            save_directory,
            system_directory,
            overrides: overrides.into_iter().map(|o| (o.key, o.value)).collect(),
            overrides_changed: false,
            declared: HashMap::new(),
            reported: HashSet::new(),
            message: None,
        }
    }

    /// Changes an option in play: the core takes the value when it next asks whether one
    /// changed.
    pub(super) fn change(&mut self, option: OptionOverride) {
        self.overrides.insert(option.key, option.value);
        self.overrides_changed = true;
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
            ffi::ENVIRONMENT_GET_PREFERRED_HW_RENDER => {
                // SAFETY: the command takes `unsigned *`.
                unsafe { write(data.cast::<c_uint>(), ffi::HW_CONTEXT_OPENGLES3) };
                // True would say that the host provides others too.
                false
            }
            ffi::ENVIRONMENT_SET_HW_RENDER if self.loading => {
                // SAFETY: the command takes a `struct retro_hw_render_callback *`
                // that the core owns and in which the host sets two functions.
                unsafe { self.set_hardware(data.cast::<ffi::HwRenderCallback>()) }
            }
            ffi::ENVIRONMENT_GET_SYSTEM_DIRECTORY => {
                // SAFETY: the command takes `const char **`; the string lives
                // as long as the core.
                unsafe { write(data.cast::<*const c_char>(), self.system_directory.as_ptr()) };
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
                unsafe { write(data.cast::<bool>(), self.overrides_changed) };
                self.overrides_changed = false;
                true
            }
            ffi::ENVIRONMENT_GET_USERNAME => {
                // SAFETY: the command takes `const char **`; the string is
                // static.
                unsafe { write(data.cast::<*const c_char>(), PLAYER_NAME.as_ptr()) };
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
                    && self.is_new_message(message)
                {
                    tracing::info!(message = %message.to_string_lossy(), "core message");
                }
                true
            }
            // Version 0: messages are logged, never shown, so a core has no
            // on-screen status to keep up to date at every frame.
            ffi::ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION => {
                // SAFETY: the command takes `unsigned *`.
                unsafe { write(data.cast::<c_uint>(), 0) };
                true
            }
            ffi::ENVIRONMENT_GET_TARGET_SAMPLE_RATE => {
                // SAFETY: the command takes `unsigned *`.
                unsafe { write(data.cast::<c_uint>(), TARGET_SAMPLE_RATE) };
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
                let geometry = Geometry::from(info.geometry);
                if self.framebuffer.is_some_and(|(width, height)| {
                    geometry.max_width > width || geometry.max_height > height
                }) {
                    tracing::warn!(?geometry, "the core asks for a larger framebuffer");
                    return false;
                }
                if let Some(frontend) = frontend {
                    frontend.geometry_changed(geometry);
                    frontend.timing_changed(Timing::from(info.timing));
                }
                true
            }
            ffi::ENVIRONMENT_SET_CONTROLLER_INFO => {
                // SAFETY: the command takes an array of
                // `retro_controller_info` ended by a null list.
                self.ports = unsafe { ports(data.cast::<ffi::ControllerInfo>()) };
                true
            }
            ffi::ENVIRONMENT_SET_MEMORY_MAPS => {
                // SAFETY: the command takes a `const struct retro_memory_map *`.
                self.memory_blocks = unsafe { memory_blocks(data.cast::<ffi::MemoryMap>()) };
                self.memory_blocks_changed = true;
                true
            }
            ffi::ENVIRONMENT_SET_DISK_CONTROL_INTERFACE => {
                // SAFETY: the command takes a
                // `const struct retro_disk_control_callback *`.
                let callbacks = unsafe { read(data.cast::<ffi::DiskControlCallback>()) };
                self.disk_control = callbacks.and_then(|base| DiskControl::from_raw(base, None));
                self.disk_control.is_some()
            }
            ffi::ENVIRONMENT_GET_DISK_CONTROL_INTERFACE_VERSION => {
                // SAFETY: the command takes `unsigned *`.
                unsafe { write(data.cast::<c_uint>(), 1) };
                true
            }
            ffi::ENVIRONMENT_SET_DISK_CONTROL_EXT_INTERFACE => {
                // SAFETY: the command takes a
                // `const struct retro_disk_control_ext_callback *`.
                let callbacks = unsafe { read(data.cast::<ffi::DiskControlExtCallback>()) };
                self.disk_control = callbacks
                    .and_then(|ext| DiskControl::from_raw(ext.base, ext.set_initial_image));
                self.disk_control.is_some()
            }
            // Only a running game ends the host: a core that cannot load one
            // says so from `retro_load_game`.
            ffi::ENVIRONMENT_SHUTDOWN => match frontend {
                Some(frontend) => {
                    frontend.powered_off();
                    true
                }
                None => false,
            },
            // Accepted and not needed: the host maps controllers by
            // position and keeps no performance policy.
            ffi::ENVIRONMENT_SET_PERFORMANCE_LEVEL
            | ffi::ENVIRONMENT_SET_INPUT_DESCRIPTORS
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

    /// Records the rendering context the core asks for, when the host provides it.
    ///
    /// # Safety
    /// `callback` is null or a valid `retro_hw_render_callback`.
    unsafe fn set_hardware(&mut self, callback: *mut ffi::HwRenderCallback) -> bool {
        // SAFETY: guaranteed by the caller.
        let Some(callback) = (unsafe { callback.as_mut() }) else {
            return false;
        };
        let Some(request) = HardwareRequest::from_raw(callback) else {
            tracing::warn!(
                context = callback.context_type,
                major = callback.version_major,
                minor = callback.version_minor,
                "the core asks for a rendering context the host does not provide"
            );
            return false;
        };
        callback.get_current_framebuffer = Some(current_framebuffer);
        callback.get_proc_address = Some(proc_address);
        self.hardware = Some(request);
        true
    }

    /// Records the core's declaration of its options, which replaces any
    /// earlier one, and warns about each override it does not declare.
    ///
    /// # Safety
    /// `list` is null or an array of `retro_variable` ended by a null key.
    unsafe fn set_variables(&mut self, mut list: *const ffi::Variable) {
        self.declared.clear();
        // SAFETY: guaranteed by the caller; the array ends with a null key.
        while let Some(entry) = unsafe { list.as_ref() } {
            // SAFETY: keys are NUL-terminated strings; a null key ends the
            // array.
            let Some(key) = (unsafe { c_str(entry.key) }) else {
                break;
            };
            // SAFETY: values are null or NUL-terminated strings.
            match unsafe { c_str(entry.value) }.and_then(declared_values) {
                Some(values) => {
                    if let Some(value) = self.overrides.get(key).filter(|v| !values.contains(v)) {
                        tracing::warn!(
                            key = %key.to_string_lossy(),
                            value = %value.to_string_lossy(),
                            "the core does not declare this value for the option"
                        );
                    }
                    self.declared.insert(key.to_owned(), values);
                }
                None => tracing::warn!(key = %key.to_string_lossy(), "malformed core option"),
            }
            // SAFETY: the entry is not the terminator, so the next one exists.
            list = unsafe { list.add(1) };
        }
        for key in self.undeclared_overrides() {
            tracing::warn!(key = %key.to_string_lossy(), "the core declares no such option");
        }
    }

    /// Whether `message` differs from the one before it.
    fn is_new_message(&mut self, message: &CStr) -> bool {
        let is_new = self.message.as_deref() != Some(message);
        if is_new {
            self.message = Some(message.to_owned());
        }
        is_new
    }

    /// The override keys the core's last declaration lacks.
    fn undeclared_overrides(&self) -> impl Iterator<Item = &CString> {
        self.overrides
            .keys()
            .filter(|key| !self.declared.contains_key(*key))
    }

    /// Answers a request for an option: the manifest's value when the core
    /// lists it, else the core's default.
    ///
    /// # Safety
    /// `variable` is null or a valid `retro_variable` whose key is a
    /// NUL-terminated string.
    unsafe fn get_variable(&mut self, variable: *mut ffi::Variable) -> bool {
        // SAFETY: guaranteed by the caller.
        let Some(variable) = (unsafe { variable.as_mut() }) else {
            return false;
        };
        // SAFETY: guaranteed by the caller.
        let Some(key) = (unsafe { c_str(variable.key) }) else {
            return false;
        };
        let Some(values) = self.declared.get(key) else {
            if self.overrides.contains_key(key) && self.reported.insert(key.to_owned()) {
                tracing::warn!(
                    key = %key.to_string_lossy(),
                    "the core requests an option it has not declared"
                );
            }
            return false;
        };
        let value = self
            .overrides
            .get(key)
            .and_then(|wanted| values.iter().find(|value| *value == wanted))
            .or_else(|| values.first());
        match value {
            Some(value) => {
                variable.value = value.as_ptr();
                true
            }
            None => false,
        }
    }
}

/// The blocks of the map a core declares.
///
/// # Safety
/// `map` is null or a `retro_memory_map` with an array of `num_descriptors`.
unsafe fn memory_blocks(map: *const ffi::MemoryMap) -> Vec<Block> {
    // SAFETY: guaranteed by the caller.
    let map = unsafe { map.as_ref() }.filter(|map| !map.descriptors.is_null());
    map.map_or_else(Vec::new, |map| {
        // SAFETY: guaranteed by the caller.
        unsafe { std::slice::from_raw_parts(map.descriptors, map.num_descriptors as usize) }
            .to_vec()
    })
}

/// The devices of each port the core declares.
///
/// # Safety
/// `list` is null or an array of `retro_controller_info` ended by one whose
/// `types` is null; each `types` is an array of `num_types` descriptions.
unsafe fn ports(mut list: *const ffi::ControllerInfo) -> Ports {
    let mut ports = Vec::new();
    // SAFETY: guaranteed by the caller; the array ends with a null list.
    while let Some(port) = unsafe { list.as_ref() }.filter(|port| !port.types.is_null()) {
        // SAFETY: guaranteed by the caller.
        let types = unsafe { std::slice::from_raw_parts(port.types, port.num_types as usize) };
        // Some cores count the null description that ends their array.
        let devices = types.iter().filter(|device| !device.desc.is_null());
        ports.push(devices.map(|device| device.id).collect());
        // SAFETY: the entry is not the terminator, so the next one exists.
        list = unsafe { list.add(1) };
    }
    Ports(ports)
}

/// The values of a legacy option, `"Description; default|other|..."`, the
/// default first.
fn declared_values(declaration: &CStr) -> Option<Vec<CString>> {
    let declaration = declaration.to_bytes();
    let separator = declaration.windows(2).position(|w| w == b"; ")?;
    let values = declaration[separator + 2..]
        .split(|&b| b == b'|')
        .map(|value| CString::new(value).ok())
        .collect::<Option<Vec<_>>>()?;
    (!values.is_empty()).then_some(values)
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

    fn values(declaration: &CStr) -> Option<Vec<String>> {
        declared_values(declaration).map(|values| {
            values
                .into_iter()
                .map(|v| v.into_string().unwrap_or_default())
                .collect()
        })
    }

    #[test]
    fn the_first_listed_value_is_the_default() {
        assert_eq!(
            values(c"Color correction; OFF|GBA|Auto"),
            Some(vec!["OFF".into(), "GBA".into(), "Auto".into()])
        );
        assert_eq!(values(c"Solar sensor level; 0"), Some(vec!["0".to_owned()]));
        assert_eq!(values(c"No values"), None);
    }

    /// The core declares `keys` and nothing else, each with values `a|b`.
    fn declare(environment: &mut Environment, keys: &[&CStr]) {
        let mut list: Vec<_> = keys
            .iter()
            .map(|key| ffi::Variable {
                key: key.as_ptr(),
                value: c"Option; a|b".as_ptr(),
            })
            .collect();
        list.push(ffi::Variable {
            key: std::ptr::null(),
            value: std::ptr::null(),
        });
        // SAFETY: `list` is an array of `retro_variable` ended by a null key.
        unsafe { environment.set_variables(list.as_ptr()) };
    }

    fn undeclared(environment: &Environment) -> Vec<String> {
        let mut keys: Vec<_> = environment
            .undeclared_overrides()
            .map(|key| key.to_string_lossy().into_owned())
            .collect();
        keys.sort();
        keys
    }

    #[test]
    fn a_redeclaration_is_checked_against_the_overrides_again() {
        let overrides = ["one=a", "two=b"].iter().filter_map(|o| o.parse().ok());
        let mut environment =
            Environment::new(CString::default(), CString::default(), overrides.collect());
        assert_eq!(undeclared(&environment), ["one", "two"]);
        declare(&mut environment, &[c"one", c"two"]);
        assert!(undeclared(&environment).is_empty());
        declare(&mut environment, &[c"two"]);
        assert_eq!(undeclared(&environment), ["one"]);
    }

    #[test]
    fn an_overridden_option_requested_before_it_is_declared_is_reported_once() {
        let overrides = ["one=a"].iter().filter_map(|o| o.parse().ok());
        let mut environment =
            Environment::new(CString::default(), CString::default(), overrides.collect());
        let mut request = |key: &CStr| {
            let mut variable = ffi::Variable {
                key: key.as_ptr(),
                value: std::ptr::null(),
            };
            // SAFETY: `variable` is a valid `retro_variable` with a NUL-terminated key.
            unsafe { environment.get_variable(&mut variable) }
        };
        assert!(!request(c"one"));
        assert!(!request(c"one"));
        assert!(!request(c"other"));
        assert_eq!(environment.reported.len(), 1);
    }

    /// Declares `key` with `declaration` as a core does, and reads it back.
    fn declare_and_read(overrides: &[&str], key: &CStr, declaration: &CStr) -> Option<String> {
        let overrides = overrides.iter().filter_map(|o| o.parse().ok()).collect();
        let mut environment = Environment::new(CString::default(), CString::default(), overrides);
        let list = [
            ffi::Variable {
                key: key.as_ptr(),
                value: declaration.as_ptr(),
            },
            ffi::Variable {
                key: std::ptr::null(),
                value: std::ptr::null(),
            },
        ];
        // SAFETY: `list` is an array of `retro_variable` ended by a null key.
        unsafe { environment.set_variables(list.as_ptr()) };
        let mut variable = ffi::Variable {
            key: key.as_ptr(),
            value: std::ptr::null(),
        };
        // SAFETY: `variable` is a valid `retro_variable` with a NUL-terminated key.
        let found = unsafe { environment.get_variable(&mut variable) };
        found.then(|| {
            // SAFETY: a found variable's value is a NUL-terminated string.
            unsafe { CStr::from_ptr(variable.value) }
                .to_string_lossy()
                .into_owned()
        })
    }

    #[test]
    fn an_override_replaces_the_default_when_the_core_declares_its_value() {
        let value = declare_and_read(&["mode=b"], c"mode", c"Mode; a|b|c");
        assert_eq!(value.as_deref(), Some("b"));
    }

    #[test]
    fn an_override_the_core_does_not_declare_leaves_the_default() {
        let value = declare_and_read(&["mode=z"], c"mode", c"Mode; a|b|c");
        assert_eq!(value.as_deref(), Some("a"));
        let value = declare_and_read(&[], c"mode", c"Mode; a|b|c");
        assert_eq!(value.as_deref(), Some("a"));
    }

    #[test]
    fn an_option_is_a_key_and_a_value() {
        assert!("mode=b".parse::<OptionOverride>().is_ok());
        assert!("mode=".parse::<OptionOverride>().is_ok());
        assert!("mode".parse::<OptionOverride>().is_err());
        assert!("=b".parse::<OptionOverride>().is_err());
    }

    #[test]
    fn the_controllers_of_each_port_are_those_the_core_declares() {
        let description = |desc: Option<&CStr>, id| ffi::ControllerDescription {
            desc: desc.map_or(std::ptr::null(), CStr::as_ptr),
            id,
        };
        let first = [
            description(Some(c"Pad"), 1),
            description(Some(c"Sticks"), 261),
            description(None, 0),
        ];
        let second = [description(Some(c"Pad"), 1)];
        let info = |types: &[ffi::ControllerDescription]| ffi::ControllerInfo {
            types: types.as_ptr(),
            num_types: types.len() as c_uint,
        };
        let end = ffi::ControllerInfo {
            types: std::ptr::null(),
            num_types: 0,
        };
        let mut list = [info(&first), info(&second), end];
        let mut environment = Environment::new(CString::default(), CString::default(), Vec::new());
        // SAFETY: the command takes an array of `retro_controller_info` ended
        // by a null list.
        let answered = unsafe {
            environment.handle(
                ffi::ENVIRONMENT_SET_CONTROLLER_INFO,
                list.as_mut_ptr().cast(),
                None,
            )
        };
        assert!(answered);
        assert_eq!(
            environment.ports.0,
            [HashSet::from([1, 261]), HashSet::from([1])]
        );
    }

    #[test]
    fn the_player_has_a_name() {
        let mut environment = Environment::new(CString::default(), CString::default(), Vec::new());
        let mut name: *const c_char = std::ptr::null();
        // SAFETY: the command takes a `const char **`.
        let answered = unsafe {
            environment.handle(ffi::ENVIRONMENT_GET_USERNAME, (&raw mut name).cast(), None)
        };
        assert!(answered);
        // SAFETY: the answer is null or a static NUL-terminated string.
        assert_eq!(unsafe { c_str(name) }, Some(PLAYER_NAME));
    }

    #[test]
    fn cores_are_told_that_messages_are_not_shown() {
        let mut environment = Environment::new(CString::default(), CString::default(), Vec::new());
        let mut version: c_uint = 1;
        // SAFETY: the command takes an `unsigned *`.
        let answered = unsafe {
            environment.handle(
                ffi::ENVIRONMENT_GET_MESSAGE_INTERFACE_VERSION,
                (&raw mut version).cast(),
                None,
            )
        };
        assert!(answered);
        assert_eq!(version, 0);
    }

    #[test]
    fn a_core_is_told_to_draw_with_opengl_es_3_and_nothing_else() {
        let mut environment = Environment::new(CString::default(), CString::default(), Vec::new());
        let mut kind: c_uint = 0;
        // SAFETY: the command takes an `unsigned *`.
        let others = unsafe {
            environment.handle(
                ffi::ENVIRONMENT_GET_PREFERRED_HW_RENDER,
                (&raw mut kind).cast(),
                None,
            )
        };
        assert_eq!((kind, others), (ffi::HW_CONTEXT_OPENGLES3, false));
    }

    #[test]
    fn a_picture_larger_than_the_framebuffer_is_refused() {
        let mut environment = Environment::new(CString::default(), CString::default(), Vec::new());
        let mut declare = |width, height| {
            let mut info = ffi::SystemAvInfo::default();
            (info.geometry.max_width, info.geometry.max_height) = (width, height);
            environment.framebuffer = Some((400, 480));
            // SAFETY: the command takes a `struct retro_system_av_info *`.
            unsafe {
                environment.handle(
                    ffi::ENVIRONMENT_SET_SYSTEM_AV_INFO,
                    (&raw mut info).cast(),
                    None,
                )
            }
        };
        assert!(declare(400, 480));
        assert!(!declare(401, 480) && !declare(400, 481));
    }

    #[test]
    fn a_core_without_a_running_game_turns_nothing_off() {
        let mut environment = Environment::new(CString::default(), CString::default(), Vec::new());
        // SAFETY: the command takes no data.
        let answered =
            unsafe { environment.handle(ffi::ENVIRONMENT_SHUTDOWN, std::ptr::null_mut(), None) };
        assert!(!answered);
    }

    #[test]
    fn a_repeated_message_is_logged_once() {
        let mut environment = Environment::new(CString::default(), CString::default(), Vec::new());
        let new = [c"crashed", c"crashed", c"loaded", c"crashed"]
            .map(|message| environment.is_new_message(message));
        assert_eq!(new, [true, false, true, true]);
    }

    #[test]
    fn the_rumble_interface_is_answered_and_refuses_outside_a_frame() {
        let mut environment = Environment::new(CString::default(), CString::default(), Vec::new());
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
