//! The C++ host of the shell's windows (`cpp/shell_host.h`): the
//! `hearth_shell_v1` connection on Qt's own `wl_display`, the home, quick
//! access and notice windows with their roles, keyboard input, the tick
//! timer and the service manager's readiness and watchdog.

use cxx::UniquePtr;
use cxx_qt::{CxxQtThread, Threading};

use crate::bridge::controller::ShellController;
use crate::importer::Finds;
use crate::state::ScanId;
use hearth_system::service::notify_watchdog;

#[cxx::bridge(namespace = "hearth")]
mod ffi {
    /// A cover on a USB drive.
    struct DriveCover {
        /// Its image file; empty without one.
        file: Vec<u8>,
        /// What it leaves out on each side when it shows, in thousandths of
        /// its size.
        left: u16,
        top: u16,
        right: u16,
        bottom: u16,
    }

    // SAFETY: the declarations match cpp/shell_host.h.
    unsafe extern "C++" {
        include!("hearth-shell/shell_host.h");
        include!("hearth-shell/src/bridge/controller.cxxqt.h");

        type ShellHost;
        type ShellController = crate::bridge::controller::ShellController;

        /// The host keeps a reference to the controller, which must outlive
        /// it. It calls the controller from the Qt event loop only: its
        /// slots on the controller's display effects are queued, so it never
        /// re-enters `ShellController::handle`.
        #[rust_name = "new_shell_host"]
        unsafe fn newShellHost(
            controller: Pin<&mut ShellController>,
            finds: Box<Finds>,
        ) -> UniquePtr<ShellHost>;

        fn bind(self: Pin<&mut ShellHost>) -> bool;
        fn load(self: Pin<&mut ShellHost>) -> bool;
        #[rust_name = "start_watchdog"]
        fn startWatchdog(self: Pin<&mut ShellHost>, interval_ms: i32);
    }

    extern "Rust" {
        /// The games found on USB drives.
        type Finds;

        /// The cover of the game at `position` in the scan `scan`.
        #[cxx_name = "cover"]
        fn drive_cover(self: &Finds, scan: u32, position: u32) -> DriveCover;

        /// On each tick of the watchdog timer.
        #[cxx_name = "notifyWatchdog"]
        fn notify_watchdog();
    }
}

impl Finds {
    fn drive_cover(&self, scan: u32, position: u32) -> ffi::DriveCover {
        let (file, trim) = usize::try_from(position)
            .ok()
            .and_then(|position| self.cover(ScanId(scan), position))
            .unwrap_or_default();
        ffi::DriveCover {
            file,
            left: trim.left,
            top: trim.top,
            right: trim.right,
            bottom: trim.bottom,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("the shell controller could not be created")]
    NoController,
    #[error("hearth_shell_v1 is unavailable: the shell runs only under hearth-compositor")]
    NoProtocol,
    #[error("the shell's views could not be loaded")]
    Views,
}

/// The controller and the host that serves it, dropped host first.
pub struct Host {
    host: UniquePtr<ffi::ShellHost>,
    controller: UniquePtr<ShellController>,
}

impl Host {
    /// Binds `hearth_shell_v1` for the controller; the views show the covers
    /// of `finds`.
    pub fn bind(
        mut controller: UniquePtr<ShellController>,
        finds: Finds,
    ) -> Result<Self, HostError> {
        let pinned = controller.as_mut().ok_or(HostError::NoController)?;
        // SAFETY: `Host` owns the controller and drops it after the host,
        // its fields being dropped in order. The host calls the controller
        // only from the event loop, never while a call of the controller is
        // under way (`ShellHost::bind` in cpp/shell_host.cpp).
        let host = unsafe { ffi::new_shell_host(pinned, Box::new(finds)) };
        let mut this = Self { host, controller };
        if this.host.as_mut().is_some_and(|host| host.bind()) {
            Ok(this)
        } else {
            Err(HostError::NoProtocol)
        }
    }

    /// For reports from other threads.
    pub fn qt_thread(&self) -> Option<CxxQtThread<ShellController>> {
        self.controller.as_ref().map(Threading::qt_thread)
    }

    /// Pings the service manager's watchdog every `interval_ms` from the Qt
    /// event loop.
    pub fn start_watchdog(&mut self, interval_ms: i32) {
        if let Some(host) = self.host.as_mut() {
            host.start_watchdog(interval_ms);
        }
    }

    /// Loads the boot scene, which shows once the compositor names the
    /// primary output; the first screen follows once the library is open, and
    /// readiness is reported on its first frame.
    pub fn load(&mut self) -> Result<(), HostError> {
        if self.host.as_mut().is_some_and(|host| host.load()) {
            Ok(())
        } else {
            Err(HostError::Views)
        }
    }
}
