//! hearth-recovery: the failure screen (`docs/design/lifecycle.md`,
//! "Unrecoverable failure"), which takes the shell's place when the shell
//! cannot start (ADR 0015).

pub mod bridge;
pub mod controller;
pub mod language;
pub mod state;
pub mod system;
