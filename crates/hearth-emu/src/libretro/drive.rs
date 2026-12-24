//! The disc drive of a console, through libretro's disk control interface.
#![allow(unsafe_code)]

use std::ffi::{CString, c_char, c_uint};
use std::path::Path;

use super::core::{Core, CoreLibrary};
use super::{Drive, ffi};

/// The functions of the core that change the disc.
#[derive(Clone, Copy)]
pub struct DiskControl {
    set_eject_state: unsafe extern "C" fn(bool) -> bool,
    get_image_index: unsafe extern "C" fn() -> c_uint,
    set_image_index: unsafe extern "C" fn(c_uint) -> bool,
    get_num_images: unsafe extern "C" fn() -> c_uint,
    set_initial_image: Option<SetInitialImage>,
}

type SetInitialImage = unsafe extern "C" fn(c_uint, *const c_char) -> bool;

impl DiskControl {
    pub(super) fn from_raw(
        callbacks: ffi::DiskControlCallback,
        set_initial_image: Option<SetInitialImage>,
    ) -> Option<DiskControl> {
        Some(DiskControl {
            set_eject_state: callbacks.set_eject_state?,
            get_image_index: callbacks.get_image_index?,
            set_image_index: callbacks.set_image_index?,
            get_num_images: callbacks.get_num_images?,
            set_initial_image,
        })
    }
}

impl CoreLibrary {
    /// Has the next load of the game be with `disc`, whose file is at `path`, in the drive in
    /// place of the first one; whether the core takes it. A load after that is with the first.
    pub fn start_with_disc(&mut self, disc: u32, path: &Path) -> bool {
        let Ok(path) = CString::new(path.as_os_str().as_encoded_bytes()) else {
            return false;
        };
        let taken = self.with_disk_control(|control| {
            control.set_initial_image.is_some_and(|set| {
                // SAFETY: the core gave the function for as long as it is loaded, and it is
                // for the time before a game loads; `path` outlives the call.
                unsafe { set(disc.saturating_sub(1), path.as_ptr()) }
            })
        });
        self.starts_with_disc = taken.unwrap_or(false);
        self.starts_with_disc
    }
}

// SAFETY, for every call below: the core gave the functions for as long as it
// is loaded, and `Core` has its game loaded; `with_disk_control` calls them on
// the thread that runs the core, between two frames.
impl Drive for Core {
    fn discs(&mut self) -> u32 {
        self.library
            .with_disk_control(|control| unsafe { (control.get_num_images)() })
            .unwrap_or(0)
    }

    fn disc(&mut self) -> u32 {
        self.library
            .with_disk_control(|control| unsafe {
                let index = (control.get_image_index)();
                (index < (control.get_num_images)()).then(|| index + 1)
            })
            .flatten()
            .unwrap_or(0)
    }

    fn open(&mut self) -> bool {
        self.library
            .with_disk_control(|control| unsafe { (control.set_eject_state)(true) })
            .unwrap_or(false)
    }

    fn close(&mut self, disc: u32) -> bool {
        self.library
            .with_disk_control(|control| unsafe {
                (control.set_image_index)(disc.saturating_sub(1))
                    && (control.set_eject_state)(false)
            })
            .unwrap_or(false)
    }
}
