//! The C++ host of the shell's windows (`cpp/shell_host.h`): the
//! `hearth_shell_v1` connection on Qt's own `wl_display`, the home, HOME
//! menu and notice windows with their roles, keyboard input and the tick
//! timer.

use cxx::UniquePtr;
use cxx_qt::{CxxQtThread, Threading};

use crate::bridge::controller::ShellController;

#[cxx::bridge(namespace = "hearth")]
mod ffi {
    // SAFETY: the declarations match cpp/shell_host.h.
    unsafe extern "C++" {
        include!("hearth-shell/cpp/shell_host.h");
        include!("hearth-shell/src/bridge/controller.cxxqt.h");

        type ShellHost;
        type ShellController = crate::bridge::controller::ShellController;

        /// The host keeps a reference to the controller, which must outlive
        /// it. It calls the controller from the Qt event loop only: its
        /// slots on the controller's display effects are queued, so it never
        /// re-enters `ShellController::handle`.
        #[rust_name = "new_shell_host"]
        unsafe fn newShellHost(controller: Pin<&mut ShellController>) -> UniquePtr<ShellHost>;

        fn bind(self: Pin<&mut ShellHost>) -> bool;
        fn load(self: Pin<&mut ShellHost>) -> bool;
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
    /// Binds `hearth_shell_v1` for the controller.
    pub fn bind(mut controller: UniquePtr<ShellController>) -> Result<Self, HostError> {
        let pinned = controller.as_mut().ok_or(HostError::NoController)?;
        // SAFETY: `Host` owns the controller and drops it after the host,
        // its fields being dropped in order. The host calls the controller
        // only from the event loop, never while a call of the controller is
        // under way (`ShellHost::bind` in cpp/shell_host.cpp).
        let host = unsafe { ffi::new_shell_host(pinned) };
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

    /// Loads the views; the home screen shows once the compositor names the
    /// primary output.
    pub fn load(&mut self) -> Result<(), HostError> {
        if self.host.as_mut().is_some_and(|host| host.load()) {
            Ok(())
        } else {
            Err(HostError::Views)
        }
    }
}
