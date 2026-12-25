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

    // SAFETY: a type of cxx-qt-lib, declared with the header that defines it.
    #[namespace = ""]
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
    }

    // SAFETY: defined in cpp/recovery_host.cpp with this signature; it only
    // constructs the object.
    unsafe extern "C++" {
        include!("hearth-recovery/recovery_host.h");
        #[rust_name = "new_recovery_controller"]
        fn newRecoveryController(setup: RecoverySetup) -> UniquePtr<RecoveryController>;
    }

    /// The state that a new `RecoveryController` takes over.
    struct RecoverySetup {
        state: Box<RecoveryControllerRust>,
    }

    /// `crate::state::Button`.
    enum Button {
        Accept,
        Back,
        Up,
        Down,
        Left,
        Right,
        Home,
    }

    // SAFETY: the declarations below are generated into C++ by cxx-qt and
    // implemented in Rust.
    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_uncreatable]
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
        // The connectors of the panels of the machine.
        #[qproperty(QStringList, built_in_panels)]
        type RecoveryController = super::RecoveryControllerRust;

        /// `Effect::Press`.
        #[qsignal]
        fn element_pressed(self: Pin<&mut RecoveryController>);
        /// `Effect::Boundary`.
        #[qsignal]
        fn boundary_reached(self: Pin<&mut RecoveryController>, direction: Direction);

        fn press(self: Pin<&mut RecoveryController>, button: Button);
        /// Whether a game is in front.
        fn foreground(self: Pin<&mut RecoveryController>, game: bool);
        /// The primary output shows the first frame of its window.
        fn drawn(self: &RecoveryController);
    }

    impl cxx_qt::Threading for RecoveryController {}
    impl cxx_qt::Constructor<(RecoverySetup,), NewArguments = (RecoverySetup,)> for RecoveryController {}
    impl UniquePtr<RecoveryController> {}
}

pub use ffi::{Button, RecoveryController, RecoverySetup, new_recovery_controller};
