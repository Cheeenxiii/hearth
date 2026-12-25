//! The `RecoveryController` QObject, implemented in `crate::controller`.

use crate::controller::RecoveryControllerRust;

#[cxx_qt::bridge(namespace = "hearth")]
pub mod ffi {
    // SAFETY: the enums of the bridge of hearth-design, declared with its
    // header.
    #[namespace = "hearth::Controller"]
    unsafe extern "C++" {
        include!("hearth-design/src/bridge.cxxqt.h");
        type ButtonLabels = hearth_design::bridge::ButtonLabels;
        type Direction = hearth_design::bridge::Direction;
    }

    // SAFETY: the types of hearth-shell-client, declared with its headers.
    unsafe extern "C++" {
        include!("hearth-shell-client/shell_client.h");
        type Button = hearth_shell_client::Button;
        type ShellClient = hearth_shell_client::ShellClient;
    }

    // SAFETY: defined in cpp/controller_factory.cpp with this signature; it only
    // constructs the object.
    unsafe extern "C++" {
        include!("hearth-recovery/controller_factory.h");
        #[rust_name = "new_recovery_controller"]
        fn newRecoveryController(setup: RecoverySetup) -> UniquePtr<RecoveryController>;
    }

    /// The state that a new `RecoveryController` takes over.
    struct RecoverySetup {
        state: Box<RecoveryControllerRust>,
    }

    // SAFETY: the declarations below are generated into C++ by cxx-qt and
    // implemented in Rust.
    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_uncreatable]
        #[base = ShellClient]
        // Whether the client has something to show.
        #[qproperty(bool, shown)]
        // The boot scene shows, not the failure screen.
        #[qproperty(bool, shutting_down)]
        // The focused row: 0 for Restart, 1 for Factory reset.
        #[qproperty(i32, row)]
        #[qproperty(bool, confirming)]
        // The focused button of the dialog: 0 for Cancel, 1 for Erase.
        #[qproperty(i32, answer)]
        // A request holds the screen until its answer.
        #[qproperty(bool, pending)]
        #[qproperty(ButtonLabels, button_labels)]
        #[qproperty(bool, confirms_right)]
        type RecoveryController = super::RecoveryControllerRust;

        /// `Effect::Press`.
        #[qsignal]
        fn element_pressed(self: Pin<&mut RecoveryController>);
        /// `Effect::Boundary`.
        #[qsignal]
        fn boundary_reached(self: Pin<&mut RecoveryController>, direction: Direction);

        #[inherit]
        #[qsignal]
        fn show_requested(self: Pin<&mut RecoveryController>);

        #[cxx_override]
        fn press(self: Pin<&mut RecoveryController>, button: Button, controller: i64);
        #[cxx_override]
        fn foreground(self: Pin<&mut RecoveryController>, game: bool);
        #[cxx_override]
        fn hints(self: Pin<&mut RecoveryController>, labels: ButtonLabels, confirms_right: bool);
        #[cxx_override]
        fn drawn(self: Pin<&mut RecoveryController>);
    }

    impl cxx_qt::Threading for RecoveryController {}
    impl cxx_qt::Constructor<(RecoverySetup,), NewArguments = (RecoverySetup,)> for RecoveryController {}
    impl UniquePtr<RecoveryController> {}
}

pub use ffi::{RecoveryController, RecoverySetup, new_recovery_controller};
