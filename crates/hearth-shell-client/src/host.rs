//! The C++ host of the windows (`cpp/window_host.h`): the `hearth_shell_v1`
//! connection on Qt's own `wl_display`, a window on every output, keyboard
//! input and the timer of the service manager's watchdog. The crate's only
//! unsafe code is here.

#![allow(unsafe_code)]

use std::pin::Pin;

use cxx::UniquePtr;
use cxx::memory::UniquePtrTarget;
use cxx_qt::casting::Upcast;
use cxx_qt::{CxxQtThread, Threading};
use hearth_system::service::notify_watchdog;

use crate::language::Language;

#[cxx::bridge(namespace = "hearth")]
mod ffi {
    // SAFETY: the declarations match cpp/window_host.h.
    unsafe extern "C++" {
        include!("hearth-shell-client/window_host.h");

        type WindowHost;
        type ShellClient;

        /// The host keeps a reference to the client, which must outlive it. It
        /// calls the client from the Qt event loop only.
        #[rust_name = "new_window_host"]
        unsafe fn newWindowHost(client: Pin<&mut ShellClient>) -> UniquePtr<WindowHost>;

        fn bind(self: Pin<&mut WindowHost>) -> bool;
        fn load(
            self: Pin<&mut WindowHost>,
            module: &str,
            window: &str,
            locale: &str,
            translation: &'static [u8],
        ) -> bool;
        #[rust_name = "start_watchdog"]
        fn startWatchdog(self: Pin<&mut WindowHost>, interval_ms: i32);
    }

    extern "Rust" {
        /// On each tick of the watchdog timer.
        #[cxx_name = "notifyWatchdog"]
        fn notify_watchdog();
    }
}

pub use ffi::ShellClient;

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("the controller could not be created")]
    NoController,
    #[error("hearth_shell_v1 is unavailable: the client runs only under hearth-compositor")]
    NoProtocol,
    #[error("the views could not be loaded")]
    Views,
}

/// The component of every window, which gets the properties `controller` and
/// `primary`, whether it is on the primary output.
#[derive(Debug, Clone, Copy)]
pub struct View {
    /// The QML module.
    pub module: &'static str,
    pub window: &'static str,
}

/// The controller of a program and the host that serves it, dropped host first.
pub struct Host<C: UniquePtrTarget> {
    host: UniquePtr<ffi::WindowHost>,
    controller: UniquePtr<C>,
}

impl<C: UniquePtrTarget + Upcast<ShellClient> + Threading> Host<C> {
    /// Binds `hearth_shell_v1`, then loads the views, in this language: the
    /// first events, which come with the event loop, tell whether they show.
    pub fn start(
        mut controller: UniquePtr<C>,
        view: View,
        language: Language,
    ) -> Result<Self, HostError> {
        let client: Pin<&mut ShellClient> = controller
            .as_mut()
            .ok_or(HostError::NoController)?
            .upcast_pin();
        // SAFETY: `Host` owns the controller and drops it after the host, its
        // fields being dropped in order. The host calls the controller only
        // from the event loop, never while a call of it is under way.
        let host = unsafe { ffi::new_window_host(client) };
        let mut this = Self { host, controller };
        let mut host = this.host.as_mut().ok_or(HostError::NoProtocol)?;
        if !host.as_mut().bind() {
            return Err(HostError::NoProtocol);
        }
        if !host.load(
            view.module,
            view.window,
            language.locale,
            language.translation,
        ) {
            return Err(HostError::Views);
        }
        Ok(this)
    }

    /// For reports from other threads.
    pub fn qt_thread(&self) -> Option<CxxQtThread<C>> {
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
