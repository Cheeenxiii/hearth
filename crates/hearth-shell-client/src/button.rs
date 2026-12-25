//! The buttons and axes, shared with the C++ side: apart from the bridge of the
//! host, whose header needs them.

#[cxx::bridge(namespace = "hearth")]
mod ffi {
    /// The buttons that mean something to every program in the shell's place.
    #[derive(Debug)]
    enum Button {
        Accept,
        Back,
        Up,
        Down,
        Left,
        Right,
        Home,
        /// The quick button, which some controllers have beside HOME.
        Quick,
    }

    /// An axis of the raw input, from -1 to 1 for a stick, right and down
    /// being positive, and from 0 to 1 for a trigger. Its values are those of
    /// `hearth_controller_input_v1.axis`.
    #[derive(Debug)]
    enum Axis {
        LeftX,
        LeftY,
        RightX,
        RightY,
        L2,
        R2,
    }
}

pub use ffi::{Axis, Button};
