//! The `SelfTestController` QObject, implemented in `crate::controller`.

use crate::controller::SelfTestControllerRust;

#[cxx_qt::bridge(namespace = "hearth")]
pub mod ffi {
    // SAFETY: the enums of the bridge of hearth-design, declared with its
    // header.
    #[namespace = "hearth::Controller"]
    unsafe extern "C++" {
        include!("hearth-design/src/bridge.cxxqt.h");
        type ButtonLabels = hearth_design::bridge::ButtonLabels;
        type ControllerButton = hearth_design::bridge::ControllerButton;
        type Direction = hearth_design::bridge::Direction;
    }

    // SAFETY: the types of cxx-qt-lib, declared with their headers.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qlist.h");
        #[namespace = ""]
        type QList_u32 = cxx_qt_lib::QList<u32>;
        include!("cxx-qt-lib/qstringlist.h");
        #[namespace = ""]
        type QStringList = cxx_qt_lib::QStringList;
    }

    // SAFETY: the types of hearth-shell-client, declared with its headers.
    unsafe extern "C++" {
        include!("hearth-shell-client/shell_client.h");
        type Axis = hearth_shell_client::Axis;
        type Button = hearth_shell_client::Button;
        type ShellClient = hearth_shell_client::ShellClient;
    }

    // SAFETY: defined in cpp/controller_factory.cpp with this signature; it only
    // constructs the object.
    unsafe extern "C++" {
        include!("hearth-self-test/controller_factory.h");
        #[rust_name = "new_self_test_controller"]
        fn newSelfTestController(setup: SelfTestSetup) -> UniquePtr<SelfTestController>;
    }

    /// The state that a new `SelfTestController` takes over.
    struct SelfTestSetup {
        state: Box<SelfTestControllerRust>,
    }

    // Reached in QML as `SelfTest.<value>`.
    #[qml_element]
    qnamespace!("hearth::SelfTest");

    /// `crate::state::Scene`.
    #[qenum]
    #[namespace = "hearth::SelfTest"]
    enum Screen {
        Welcome,
        Picture,
        Sound,
        Vibration,
        NoController,
        PressControl,
        TurnStick,
        End,
        Leaving,
    }

    // SAFETY: the declarations below are generated into C++ by cxx-qt and
    // implemented in Rust.
    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_uncreatable]
        #[base = ShellClient]
        #[qproperty(Screen, screen)]
        // The place of the focused answer to a question.
        #[qproperty(i32, answer)]
        // The button to press.
        #[qproperty(ControllerButton, control)]
        // Whether the stick to turn is the right one.
        #[qproperty(bool, right_stick)]
        #[qproperty(bool, any_connected)]
        // Whether the control is asked for again, since the answer was another one.
        #[qproperty(bool, again)]
        // How many controls or sounds were asked for, this one included, and
        // how many there are.
        #[qproperty(i32, step)]
        #[qproperty(i32, steps)]
        // The seconds until the tests go on by themselves.
        #[qproperty(i32, seconds_left)]
        // The tests that did not pass, at the end.
        #[qproperty(i32, not_passed)]
        #[qproperty(ButtonLabels, button_labels)]
        #[qproperty(bool, confirms_right)]
        type SelfTestController = super::SelfTestControllerRust;

        /// `Effect::Press`.
        #[qsignal]
        fn element_pressed(self: Pin<&mut SelfTestController>);
        /// `Effect::Boundary`.
        #[qsignal]
        fn boundary_reached(self: Pin<&mut SelfTestController>, direction: Direction);

        #[inherit]
        #[qsignal]
        fn show_requested(self: Pin<&mut SelfTestController>);
        #[inherit]
        #[qsignal]
        fn input_requested(self: Pin<&mut SelfTestController>, controller: u32);
        #[inherit]
        #[qsignal]
        fn input_not_needed(self: Pin<&mut SelfTestController>);
        #[inherit]
        #[qsignal]
        fn vibration_requested(self: Pin<&mut SelfTestController>, controller: u32);
        #[inherit]
        #[qsignal]
        fn leave_requested(self: Pin<&mut SelfTestController>);

        #[cxx_override]
        fn press(self: Pin<&mut SelfTestController>, button: Button, controller: i64);
        #[cxx_override]
        fn foreground(self: Pin<&mut SelfTestController>, game: bool);
        #[cxx_override]
        fn hints(self: Pin<&mut SelfTestController>, labels: ButtonLabels, confirms_right: bool);
        #[cxx_override]
        fn drawn(self: Pin<&mut SelfTestController>);
        #[cxx_override]
        fn controllers(
            self: Pin<&mut SelfTestController>,
            ids: &QList_u32,
            names: &QStringList,
            vibrating: &QList_u32,
        );
        #[cxx_override]
        fn input_started(self: Pin<&mut SelfTestController>);
        #[cxx_override]
        fn raw_press(self: Pin<&mut SelfTestController>, button: ControllerButton);
        #[cxx_override]
        fn raw_axis(self: Pin<&mut SelfTestController>, axis: Axis, value: f64);
    }

    impl cxx_qt::Threading for SelfTestController {}
    impl cxx_qt::Constructor<(SelfTestSetup,), NewArguments = (SelfTestSetup,)> for SelfTestController {}
    impl UniquePtr<SelfTestController> {}
}

pub use ffi::{Screen, SelfTestController, SelfTestSetup, new_self_test_controller};
