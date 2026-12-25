//! The types that pass between the C++ host and the controller.

#[cxx::bridge(namespace = "hearth")]
pub mod ffi {
    /// `hearth_shell_v1.action`. The C++ side asserts at compile time that
    /// every value matches the protocol code generated from its XML.
    #[repr(u32)]
    enum ShellAction {
        Accept = 0,
        Back = 1,
        Context = 2,
        Action = 3,
        Option = 4,
        Select = 5,
        Up = 6,
        Down = 7,
        Left = 8,
        Right = 9,
        L1 = 10,
        R1 = 11,
        L2 = 12,
        R2 = 13,
        Guide = 14,
        Quick = 15,
        Capture = 16,
    }

    /// `hearth_shell_v1.system_key`, asserted like [`ShellAction`].
    #[repr(u32)]
    enum SystemKey {
        VolumeUp = 0,
        VolumeDown = 1,
        Power = 2,
        Mute = 3,
        BrightnessUp = 4,
        BrightnessDown = 5,
    }

    /// `hearth_shell_v1.game_button`, asserted like [`ShellAction`].
    #[repr(u32)]
    enum GameButton {
        South = 0,
        East = 1,
        North = 2,
        West = 3,
        L1 = 4,
        R1 = 5,
        L2 = 6,
        R2 = 7,
        L3 = 8,
        R3 = 9,
        Select = 10,
        Start = 11,
        Nothing = 12,
    }

    /// `hearth_controller_input_v1.button`, asserted like [`ShellAction`].
    #[repr(u32)]
    enum RawButton {
        South = 0,
        East = 1,
        North = 2,
        West = 3,
        L1 = 4,
        R1 = 5,
        L3 = 6,
        R3 = 7,
        Select = 8,
        Start = 9,
        DpadUp = 10,
        DpadDown = 11,
        DpadLeft = 12,
        DpadRight = 13,
    }

    /// `hearth_controller_input_v1.axis`, asserted like [`ShellAction`].
    #[repr(u32)]
    enum RawAxis {
        LeftX = 0,
        LeftY = 1,
        RightX = 2,
        RightY = 3,
        L2 = 4,
        R2 = 5,
    }

    /// A connected display: the events of its `hearth_display_v1`.
    struct DisplayInfo {
        id: u32,
        connector: QString,
        built_in: bool,
        /// Whether the display sent its identity; its parts are empty
        /// otherwise.
        identified: bool,
        make: QString,
        model: QString,
        serial: QString,
    }

    // SAFETY: a type from cxx-qt-lib, declared with the header that defines
    // it.
    #[namespace = ""]
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }
}

pub use ffi::{DisplayInfo, GameButton, RawAxis, RawButton, ShellAction, SystemKey};
