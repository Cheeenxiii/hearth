//! The C++ host of the windows (`cpp/recovery_host.h`): the `hearth_shell_v1`
//! connection on Qt's own `wl_display`, a window on every output, keyboard
//! input and the timer of the service manager's watchdog.

use cxx::UniquePtr;
use cxx_qt::{CxxQtThread, Threading};
use hearth_system::language::Language;
use hearth_system::service::notify_watchdog;

use crate::bridge::controller::RecoveryController;

#[cxx::bridge(namespace = "hearth")]
mod ffi {
    // SAFETY: the declarations match cpp/recovery_host.h.
    unsafe extern "C++" {
        include!("hearth-recovery/recovery_host.h");
        include!("hearth-recovery/src/bridge/controller.cxxqt.h");

        type RecoveryHost;
        type RecoveryController = crate::bridge::controller::RecoveryController;

        /// The host keeps a reference to the controller, which must outlive
        /// it. It calls the controller from the Qt event loop only.
        #[rust_name = "new_recovery_host"]
        unsafe fn newRecoveryHost(
            controller: Pin<&mut RecoveryController>,
        ) -> UniquePtr<RecoveryHost>;

        fn bind(self: Pin<&mut RecoveryHost>) -> bool;
        fn load(self: Pin<&mut RecoveryHost>, locale: &str, translation: &'static [u8]) -> bool;
        #[rust_name = "start_watchdog"]
        fn startWatchdog(self: Pin<&mut RecoveryHost>, interval_ms: i32);
    }

    extern "Rust" {
        /// On each tick of the watchdog timer.
        #[cxx_name = "notifyWatchdog"]
        fn notify_watchdog();
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("the controller could not be created")]
    NoController,
    #[error("hearth_shell_v1 is unavailable: the client runs only under hearth-compositor")]
    NoProtocol,
    #[error("the views could not be loaded")]
    Views,
}

/// The controller and the host that serves it, dropped host first.
pub struct Host {
    host: UniquePtr<ffi::RecoveryHost>,
    controller: UniquePtr<RecoveryController>,
}

impl Host {
    /// Loads the views, in this language, then binds `hearth_shell_v1`: the
    /// first events tell whether they show.
    pub fn start(
        mut controller: UniquePtr<RecoveryController>,
        language: Language,
    ) -> Result<Self, HostError> {
        let pinned = controller.as_mut().ok_or(HostError::NoController)?;
        // SAFETY: `Host` owns the controller and drops it after the host, its
        // fields being dropped in order. The host calls the controller only
        // from the event loop, never while a call of it is under way.
        let host = unsafe { ffi::new_recovery_host(pinned) };
        let mut this = Self { host, controller };
        let mut host = this.host.as_mut().ok_or(HostError::NoProtocol)?;
        if !host.as_mut().bind() {
            return Err(HostError::NoProtocol);
        }
        if !host.load(language.locale(), language.translation()) {
            return Err(HostError::Views);
        }
        Ok(this)
    }

    /// For reports from other threads.
    pub fn qt_thread(&self) -> Option<CxxQtThread<RecoveryController>> {
        self.controller.as_ref().map(Threading::qt_thread)
    }

    /// Pings the service manager's watchdog every `interval_ms` from the Qt
    /// event loop.
    pub fn start_watchdog(&mut self, interval_ms: i32) {
        if let Some(host) = self.host.as_mut() {
            host.start_watchdog(interval_ms);
        }
    }
}
