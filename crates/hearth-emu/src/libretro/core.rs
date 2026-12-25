//! Loading a core and routing its callbacks.
//!
//! libretro callbacks carry no user data, so the core reaches the host
//! through a thread-local pointer that is set only while the host calls into
//! the core on this thread. A callback that arrives outside such a call, or
//! from another thread, finds no context and is answered as unsupported; the one
//! for the framebuffer alone is answered from any thread.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_uint, c_void};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use anyhow::{Context as _, bail, ensure};
use libloading::Library;

use super::controllers::Controller;
use super::drive::DiskControl;
use super::environment::{Environment, OptionOverride};
use super::ffi;
use super::hardware::{Hardware, HardwareContext, HardwareFrame};
use super::{Frame, FrameFormat, Frontend, Geometry, Memory, RumbleEffect, Timing};

thread_local! {
    static ACTIVE: Cell<*mut Session<'static>> = const { Cell::new(ptr::null_mut()) };
}

/// The framebuffer of the core's rendering context, 0 without one. It is not
/// in the session: a core may ask for it from a thread of its own, as PPSSPP
/// does from the one that runs the console.
static FRAMEBUFFER: AtomicU32 = AtomicU32::new(0);

/// What callbacks may reach during one call into the core.
struct Session<'a> {
    environment: &'a mut Environment,
    frontend: Option<&'a mut (dyn Frontend + 'a)>,
    hardware: Option<&'a mut Hardware>,
}

struct Api {
    init: unsafe extern "C" fn(),
    deinit: unsafe extern "C" fn(),
    api_version: unsafe extern "C" fn() -> c_uint,
    get_system_info: unsafe extern "C" fn(*mut ffi::SystemInfo),
    get_system_av_info: unsafe extern "C" fn(*mut ffi::SystemAvInfo),
    set_environment: unsafe extern "C" fn(ffi::EnvironmentFn),
    set_video_refresh: unsafe extern "C" fn(ffi::VideoRefreshFn),
    set_audio_sample: unsafe extern "C" fn(ffi::AudioSampleFn),
    set_audio_sample_batch: unsafe extern "C" fn(ffi::AudioSampleBatchFn),
    set_input_poll: unsafe extern "C" fn(ffi::InputPollFn),
    set_input_state: unsafe extern "C" fn(ffi::InputStateFn),
    set_controller_port_device: unsafe extern "C" fn(c_uint, c_uint),
    run: unsafe extern "C" fn(),
    load_game: unsafe extern "C" fn(*const ffi::GameInfo) -> bool,
    unload_game: unsafe extern "C" fn(),
    get_memory_data: unsafe extern "C" fn(c_uint) -> *mut c_void,
    get_memory_size: unsafe extern "C" fn(c_uint) -> usize,
}

/// A loaded core library, initialized and holding no game.
pub struct CoreLibrary {
    api: Api,
    environment: Box<Environment>,
    /// The rendering context of a core that draws with the GPU.
    hardware: Option<Hardware>,
    /// Whether the core was asked for another disc than the first.
    pub(super) starts_with_disc: bool,
    // Dropped last: every function pointer in `api` points into it.
    _library: Library,
}

/// How the core wants its content.
pub struct ContentNeeds {
    pub need_fullpath: bool,
}

/// A core with its game loaded.
pub struct Core {
    pub(super) library: CoreLibrary,
    // Content handed by address must outlive the loaded game.
    _content: Option<Vec<u8>>,
    /// The console's memory, once [`Core::console_memory`] found it.
    console_memory: Option<hearth_rcheevos::Memory>,
    _path: CString,
}

impl CoreLibrary {
    /// Opens the core at `path` and calls `retro_init`.
    pub fn open(path: &Path, environment: Environment) -> anyhow::Result<CoreLibrary> {
        // SAFETY: loading a libretro core runs its static initializers. The
        // core comes from the image's read-only /usr, named by the engine
        // manifest; running its code is the purpose of this process.
        let library = unsafe { Library::new(path) }
            .with_context(|| format!("cannot load the core {}", path.display()))?;
        let api = Api::resolve(&library)?;
        // SAFETY: `api_version` takes no argument and has no precondition.
        let version = unsafe { (api.api_version)() };
        if version != ffi::API_VERSION {
            bail!(
                "the core implements libretro API {version}, not {}",
                ffi::API_VERSION
            );
        }
        let mut library = CoreLibrary {
            api,
            environment: Box::new(environment),
            hardware: None,
            starts_with_disc: false,
            _library: library,
        };
        let set_environment = library.api.set_environment;
        // SAFETY: the environment callback is a valid `extern "C"` function
        // for the life of the process, and libretro requires it before
        // `retro_init`. Cores declare their options and ask for what they
        // need from inside this call, so it runs with the environment.
        library.call(None, || unsafe { set_environment(environment_callback) });
        let init = library.api.init;
        // SAFETY: called once, after `set_environment`, as libretro requires.
        library.call(None, || unsafe { init() });
        // After `retro_init`, as RetroArch does: some cores create the
        // machine these callbacks belong to in `retro_init`.
        // SAFETY: the callbacks are valid `extern "C"` functions for the life
        // of the process, and libretro requires them before the first
        // `retro_run`.
        unsafe {
            (library.api.set_video_refresh)(video_refresh);
            (library.api.set_audio_sample)(audio_sample);
            (library.api.set_audio_sample_batch)(audio_sample_batch);
            (library.api.set_input_poll)(input_poll);
            (library.api.set_input_state)(input_state);
        }
        Ok(library)
    }

    /// The core's name and whether it reads content from a path.
    pub fn system_info(&self) -> (String, ContentNeeds) {
        let mut info = ffi::SystemInfo {
            library_name: ptr::null(),
            library_version: ptr::null(),
            valid_extensions: ptr::null(),
            need_fullpath: false,
            block_extract: false,
        };
        // SAFETY: `info` is a valid out-pointer; libretro allows this call
        // at any time after the library is loaded.
        unsafe { (self.api.get_system_info)(&mut info) };
        let name = [info.library_name, info.library_version]
            .iter()
            .filter(|p| !p.is_null())
            // SAFETY: non-null strings from `retro_get_system_info` are
            // NUL-terminated and static for the life of the library.
            .map(|p| unsafe { CStr::from_ptr(*p) }.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        (
            name,
            ContentNeeds {
                need_fullpath: info.need_fullpath,
            },
        )
    }

    /// Loads the game, with its first disc when the one asked for cannot be
    /// read. `data` is the content file's bytes, for cores that do not read it
    /// from its path.
    pub fn load(mut self, path: &Path, data: Option<Vec<u8>>) -> anyhow::Result<Core> {
        let c_path = CString::new(path.as_os_str().as_encoded_bytes())
            .context("the content path contains a NUL byte")?;
        let info = ffi::GameInfo {
            path: c_path.as_ptr(),
            data: data.as_ref().map_or(ptr::null(), |d| d.as_ptr().cast()),
            size: data.as_ref().map_or(0, Vec::len),
            meta: ptr::null(),
        };
        let load_game = self.api.load_game;
        self.environment.loading = true;
        // SAFETY: `info` and the strings and bytes it points to outlive the
        // call, and stay alive in `Core` while the game is loaded.
        let mut loaded = self.call(None, || unsafe { load_game(&info) });
        if !loaded && self.starts_with_disc {
            tracing::warn!("the game does not load with the disc asked for");
            // SAFETY: as above. The core holds no game: the call before failed.
            loaded = self.call(None, || unsafe { load_game(&info) });
        }
        self.environment.loading = false;
        ensure!(loaded, "the core refused the content");
        Ok(Core {
            library: self,
            _content: data,
            console_memory: None,
            _path: c_path,
        })
    }

    fn call<'s, R>(
        &'s mut self,
        frontend: Option<&'s mut (dyn Frontend + 's)>,
        f: impl FnOnce() -> R,
    ) -> R {
        let mut session = Session {
            environment: &mut self.environment,
            frontend,
            hardware: self.hardware.as_mut(),
        };
        let _active = Activation::new((&raw mut session).cast());
        f()
    }

    /// Calls into the core's disc drive, if it has one.
    pub(super) fn with_disk_control<R>(&mut self, f: impl FnOnce(DiskControl) -> R) -> Option<R> {
        let control = self.environment.disk_control?;
        Some(self.call(None, || f(control)))
    }

    /// Makes the host's context current again after a call into the core, and
    /// returns what the core drew.
    fn leave_hardware(&mut self) -> anyhow::Result<Option<HardwareFrame>> {
        let (Some(hardware), Some(request)) = (&mut self.hardware, &self.environment.hardware)
        else {
            return Ok(None);
        };
        hardware.context.leave()?;
        hardware.frame(request.bottom_left_origin)
    }

    /// Takes the core's rendering context back, once the core has released
    /// what it made in it. Without a context to enter, the core has nothing
    /// left to release and is not told.
    fn stop_hardware(&mut self) -> anyhow::Result<()> {
        let Some(hardware) = &mut self.hardware else {
            return Ok(());
        };
        let entered = hardware.context.enter();
        let request = self.environment.hardware;
        if entered.is_ok()
            && let Some(destroy) = request.and_then(|request| request.destroy)
        {
            // SAFETY: the context is current and goes after this call.
            self.call(None, || unsafe { destroy() });
        }
        FRAMEBUFFER.store(0, Ordering::Relaxed);
        let hardware = self.hardware.take();
        entered?;
        hardware.map_or(Ok(()), |mut hardware| hardware.context.leave())
    }
}

impl Drop for CoreLibrary {
    fn drop(&mut self) {
        let deinit = self.api.deinit;
        // SAFETY: `retro_init` ran in `open`; this is its matching call.
        self.call(None, || unsafe { deinit() });
    }
}

impl Core {
    /// Audio and video timing and geometry, valid after loading.
    pub fn av_info(&mut self) -> (Geometry, Timing) {
        let mut info = ffi::SystemAvInfo::default();
        let get = self.library.api.get_system_av_info;
        // SAFETY: `info` is a valid out-pointer and a game is loaded.
        self.library.call(None, || unsafe { get(&mut info) });
        (Geometry::from(info.geometry), Timing::from(info.timing))
    }

    pub fn frame_format(&self) -> FrameFormat {
        let environment = &self.library.environment;
        match environment.hardware {
            Some(_) => FrameFormat::Gpu,
            None => FrameFormat::Memory(environment.pixel_format),
        }
    }

    /// Connects `controllers`, the last one winning for each player. If the
    /// core does not declare that one, this is logged and the player keeps the
    /// core's own.
    pub fn connect(&mut self, controllers: &[Controller]) {
        let chosen: BTreeMap<_, _> = controllers.iter().map(|c| (c.port, c)).collect();
        for &Controller { port, device } in chosen.into_values() {
            if !self.library.environment.ports.accept(port, device) {
                tracing::warn!(
                    player = port + 1,
                    device,
                    "the core does not declare this controller for the player"
                );
                continue;
            }
            let set = self.library.api.set_controller_port_device;
            // SAFETY: a game is loaded, and the core declares the device for
            // the port.
            self.library.call(None, || unsafe { set(port, device) });
        }
    }

    /// The version of OpenGL ES of the rendering context the core asked for
    /// while it loaded, if it draws with the GPU. [`Core::start_hardware`] must
    /// give it one before it runs.
    pub fn hardware_version(&self) -> Option<(u32, u32)> {
        let request = self.library.environment.hardware?;
        Some(request.version)
    }

    /// Gives the core the rendering context it asked for; it may already call
    /// back into `frontend`. The core must be dropped before what `context`
    /// depends on.
    pub fn start_hardware(
        &mut self,
        mut context: Box<dyn HardwareContext>,
        frontend: &mut dyn Frontend,
    ) -> anyhow::Result<()> {
        let request = self.library.environment.hardware;
        let request = request.context("the core asked for no rendering context")?;
        context.enter()?;
        FRAMEBUFFER.store(context.framebuffer().get(), Ordering::Relaxed);
        self.library.environment.framebuffer = Some(context.size());
        self.library.hardware = Some(Hardware {
            context,
            drawn: None,
        });
        // SAFETY: the context the core asked for is current, and its functions
        // are reachable through the session.
        self.library
            .call(Some(frontend), || unsafe { (request.reset)() });
        self.library.leave_hardware().map(drop)
    }

    /// Runs one emulated frame, calling back into `frontend`, and returns the
    /// new frame if the core drew one with the GPU. Fails when the core cannot
    /// draw: its rendering context fails, or its frame does not fit there.
    pub fn run(&mut self, frontend: &mut dyn Frontend) -> anyhow::Result<Option<HardwareFrame>> {
        match &mut self.library.hardware {
            Some(hardware) => hardware.context.enter()?,
            None => ensure!(
                self.library.environment.hardware.is_none(),
                "the core has not been given its rendering context"
            ),
        }
        let run = self.library.api.run;
        // SAFETY: a game is loaded, every callback is set, and the rendering
        // context the core was given, if any, is current.
        self.library.call(Some(frontend), || unsafe { run() });
        self.library.leave_hardware()
    }

    /// Changes an option of the core in play, from one of its next frames on.
    pub fn change_option(&mut self, option: OptionOverride) {
        self.library.environment.change(option);
    }

    /// How long the GPU took to draw a frame, for each frame it was timed for, in
    /// order. The answer comes a few frames later.
    pub fn drawing_time(&mut self) -> Option<Duration> {
        self.library.hardware.as_mut()?.context.drawing_time()
    }

    /// A memory region of the game, if it has one.
    pub fn memory(&self, memory: Memory) -> Option<&[u8]> {
        let (pointer, size) = self.memory_region(memory)?;
        // SAFETY: libretro guarantees that the region is `size` bytes, owned
        // by the core and valid while the game is loaded; the borrow of
        // `self` keeps the host from running the core while the slice lives.
        Some(unsafe { std::slice::from_raw_parts(pointer, size) })
    }

    pub fn memory_mut(&mut self, memory: Memory) -> Option<&mut [u8]> {
        let (pointer, size) = self.memory_region(memory)?;
        // SAFETY: as in `memory`, and the mutable borrow of `self` makes
        // this the only slice of the region.
        Some(unsafe { std::slice::from_raw_parts_mut(pointer, size) })
    }

    /// The memory of the console, where its achievements look for it. A core can show it
    /// only after a few frames, and move it.
    pub fn console_memory(
        &mut self,
        console: hearth_rcheevos::Console,
    ) -> Option<&hearth_rcheevos::Memory> {
        let environment = &mut self.library.environment;
        if std::mem::take(&mut environment.memory_blocks_changed) {
            self.console_memory = None;
        }
        if self.console_memory.is_none() {
            let api = &self.library.api;
            let region = |id| {
                // SAFETY: as in `memory_region`.
                let (data, size) =
                    unsafe { ((api.get_memory_data)(id), (api.get_memory_size)(id)) };
                (data.cast::<u8>(), if data.is_null() { 0 } else { size })
            };
            let blocks = &self.library.environment.memory_blocks;
            // SAFETY: libretro guarantees that the regions are valid while the game is
            // loaded, and the blocks until the core describes them again, which is looked
            // at before each use. The result lives in `self`, whose borrow keeps the host
            // from running the core while it is read.
            self.console_memory = unsafe { hearth_rcheevos::Memory::new(console, blocks, &region) };
        }
        self.console_memory.as_ref()
    }

    fn memory_region(&self, memory: Memory) -> Option<(*mut u8, usize)> {
        let id = match memory {
            Memory::SaveRam => ffi::MEMORY_SAVE_RAM,
            Memory::Rtc => ffi::MEMORY_RTC,
        };
        let api = &self.library.api;
        // SAFETY: both calls are valid while a game is loaded. They run
        // without a session: a core has no reason to call back from them,
        // and a callback would be answered as unsupported.
        let (pointer, size) = unsafe { ((api.get_memory_data)(id), (api.get_memory_size)(id)) };
        (!pointer.is_null() && size > 0).then_some((pointer.cast::<u8>(), size))
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Err(error) = self.library.stop_hardware() {
            tracing::error!("cannot release the core's rendering context: {error:#}");
        }
        let unload = self.library.api.unload_game;
        // SAFETY: the game is loaded; this is its matching unload, before
        // the library's `retro_deinit`.
        self.library.call(None, || unsafe { unload() });
    }
}

impl Api {
    fn resolve(library: &Library) -> anyhow::Result<Api> {
        macro_rules! symbol {
            ($name:literal) => {
                // SAFETY: the symbol is a function with the signature that
                // libretro.h declares for it; the pointer is used only while
                // `library` is loaded, which `CoreLibrary` guarantees.
                *unsafe { library.get(concat!($name, "\0").as_bytes()) }
                    .with_context(|| format!("the core lacks {}", $name))?
            };
        }
        Ok(Api {
            init: symbol!("retro_init"),
            deinit: symbol!("retro_deinit"),
            api_version: symbol!("retro_api_version"),
            get_system_info: symbol!("retro_get_system_info"),
            get_system_av_info: symbol!("retro_get_system_av_info"),
            set_environment: symbol!("retro_set_environment"),
            set_video_refresh: symbol!("retro_set_video_refresh"),
            set_audio_sample: symbol!("retro_set_audio_sample"),
            set_audio_sample_batch: symbol!("retro_set_audio_sample_batch"),
            set_input_poll: symbol!("retro_set_input_poll"),
            set_input_state: symbol!("retro_set_input_state"),
            set_controller_port_device: symbol!("retro_set_controller_port_device"),
            run: symbol!("retro_run"),
            load_game: symbol!("retro_load_game"),
            unload_game: symbol!("retro_unload_game"),
            get_memory_data: symbol!("retro_get_memory_data"),
            get_memory_size: symbol!("retro_get_memory_size"),
        })
    }
}

/// Makes a session reachable by callbacks until dropped.
struct Activation {
    previous: *mut Session<'static>,
}

impl Activation {
    fn new(session: *mut Session<'static>) -> Activation {
        Activation {
            previous: ACTIVE.replace(session),
        }
    }
}

impl Drop for Activation {
    fn drop(&mut self) {
        ACTIVE.set(self.previous);
    }
}

/// Runs `f` with the session of the call in progress on this thread.
fn with_session<R>(f: impl FnOnce(&mut Session<'_>) -> R) -> Option<R> {
    let session = ACTIVE.get();
    if session.is_null() {
        return None;
    }
    // SAFETY: `ACTIVE` is non-null only inside `CoreLibrary::call`, on this
    // thread, where it points to a live `Session` that nothing else borrows
    // while the core runs. Callbacks do not nest.
    Some(f(unsafe { &mut *session }))
}

unsafe extern "C" fn environment_callback(command: c_uint, data: *mut c_void) -> bool {
    with_session(|session| {
        let command = command & !ffi::ENVIRONMENT_EXPERIMENTAL;
        let frontend = session
            .frontend
            .as_mut()
            .map(|f| &mut **f as &mut dyn Frontend);
        // SAFETY: libretro defines the type `data` points to for each
        // command; `Environment::handle` reads it accordingly.
        unsafe { session.environment.handle(command, data, frontend) }
    })
    .unwrap_or(false)
}

unsafe extern "C" fn video_refresh(
    data: *const c_void,
    width: c_uint,
    height: c_uint,
    pitch: usize,
) {
    with_session(|session| {
        if data == ffi::HW_FRAME_BUFFER_VALID {
            if let Some(hardware) = session.hardware.as_deref_mut() {
                hardware.drawn = Some((width, height));
            }
            return;
        }
        let format = session.environment.pixel_format;
        let Some(frontend) = session.frontend.as_deref_mut() else {
            return;
        };
        if data.is_null() {
            frontend.video_frame(None);
            return;
        }
        let Some(len) = Frame::byte_len(format, width, height, pitch) else {
            return;
        };
        // SAFETY: libretro guarantees `height` rows of `pitch` bytes at
        // `data`, valid for the duration of this callback; `byte_len`
        // checked that the last row fits within them.
        let pixels = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) };
        frontend.video_frame(Some(Frame {
            pixels,
            width,
            height,
            pitch,
            format,
        }));
    });
}

unsafe extern "C" fn audio_sample(left: i16, right: i16) {
    with_session(|session| {
        if let Some(frontend) = session.frontend.as_deref_mut() {
            frontend.audio(&[left, right]);
        }
    });
}

unsafe extern "C" fn audio_sample_batch(data: *const i16, frames: usize) -> usize {
    with_session(|session| {
        let Some(frontend) = session.frontend.as_deref_mut() else {
            return 0;
        };
        if data.is_null() {
            return 0;
        }
        let Some(len) = frames.checked_mul(2) else {
            return 0;
        };
        // SAFETY: libretro guarantees `frames` interleaved stereo frames at
        // `data` for the duration of this callback.
        frontend.audio(unsafe { std::slice::from_raw_parts(data, len) });
        frames
    })
    .unwrap_or(0)
}

unsafe extern "C" fn input_poll() {
    with_session(|session| {
        if let Some(frontend) = session.frontend.as_deref_mut() {
            frontend.poll_input();
        }
    });
}

unsafe extern "C" fn input_state(port: c_uint, device: c_uint, index: c_uint, id: c_uint) -> i16 {
    with_session(|session| {
        session
            .frontend
            .as_deref()
            .map_or(0, |frontend| frontend.input(port, device, index, id))
    })
    .unwrap_or(0)
}

/// The `set_rumble_state` of the interface the core asked for.
pub(super) unsafe extern "C" fn set_rumble_state(
    port: c_uint,
    effect: c_uint,
    strength: u16,
) -> bool {
    with_session(|session| {
        let (Some(effect), Some(frontend)) = (
            RumbleEffect::from_raw(effect),
            session.frontend.as_deref_mut(),
        ) else {
            return false;
        };
        frontend.set_rumble(port, effect, strength)
    })
    .unwrap_or(false)
}

/// The `get_current_framebuffer` given to a core that draws with the GPU.
pub(super) unsafe extern "C" fn current_framebuffer() -> usize {
    FRAMEBUFFER.load(Ordering::Relaxed) as usize
}

/// The `get_proc_address` given to a core that draws with the GPU.
pub(super) unsafe extern "C" fn proc_address(name: *const c_char) -> *const c_void {
    with_session(|session| {
        // SAFETY: libretro defines `name` as a NUL-terminated string.
        let name = unsafe { c_str(name) }?;
        Some(session.hardware.as_deref()?.context.proc_address(name))
    })
    .flatten()
    .unwrap_or(ptr::null())
}

/// Reads a NUL-terminated string a core passed in.
///
/// # Safety
/// `pointer` is null or points to a NUL-terminated string valid for `'a`.
pub(super) unsafe fn c_str<'a>(pointer: *const c_char) -> Option<&'a CStr> {
    // SAFETY: guaranteed by the caller.
    (!pointer.is_null()).then(|| unsafe { CStr::from_ptr(pointer) })
}
