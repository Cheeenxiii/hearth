//! Both ends of the link between the shell and `hearth-sync`, the program that alone faces
//! the network of the home (`protocols/sync-link.md`).
//!
//! The shell keeps the library, the settings and the key that names the console. The program
//! holds the transport key, runs the [`Node`](hearth_peer::Node), and asks the shell for all
//! that the node reads and writes: [`Client`] is the end of the shell, [`program::serve`]
//! that of the program. The shell trusts nothing of what it is told: a program that parses
//! what the network sends may have been taken over by it.

mod frame;
mod lease;
mod link;
mod message;
mod pairing;
pub mod program;
mod shell;
#[cfg(test)]
mod tests;

pub use frame::FrameError;
pub use shell::{Client, Notice, SOCKET_NAME};
