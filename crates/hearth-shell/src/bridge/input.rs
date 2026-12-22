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
        L3 = 16,
        R3 = 17,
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

    /// The `Qt::Key` values the shell maps; cxx asserts that they match Qt's.
    #[namespace = "Qt"]
    #[repr(i32)]
    enum Key {
        #[cxx_name = "Key_Escape"]
        Escape = 0x0100_0000,
        #[cxx_name = "Key_Return"]
        Return = 0x0100_0004,
        #[cxx_name = "Key_Enter"]
        Enter = 0x0100_0005,
        #[cxx_name = "Key_Backspace"]
        Backspace = 0x0100_0003,
        #[cxx_name = "Key_Delete"]
        Delete = 0x0100_0007,
        #[cxx_name = "Key_Home"]
        Home = 0x0100_0010,
        #[cxx_name = "Key_End"]
        End = 0x0100_0011,
        #[cxx_name = "Key_Left"]
        Left = 0x0100_0012,
        #[cxx_name = "Key_Up"]
        Up = 0x0100_0013,
        #[cxx_name = "Key_Right"]
        Right = 0x0100_0014,
        #[cxx_name = "Key_Down"]
        Down = 0x0100_0015,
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

    // SAFETY: `Qt::Key` is an existing enum; declaring it only makes cxx
    // check the values above against Qt's header.
    #[namespace = "Qt"]
    unsafe extern "C++" {
        include!(<QtCore/qnamespace.h>);
        type Key;
    }
}

pub use ffi::{DisplayInfo, GameButton, Key, ShellAction, SystemKey};
