//! hearth-self-test: the tests of a machine that need its player, shown in the
//! shell's place on the self-test drive (ADR 0061). A question that nobody
//! answers counts as blocked, so that the shell starts in the end whatever
//! works and whatever does not.

pub mod bridge;
pub mod controller;
pub mod outcomes;
pub mod state;
pub mod sticks;
