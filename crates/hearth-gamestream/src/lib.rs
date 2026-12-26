//! The computers whose games are played on the console
//! ([ADR 0066](../../../docs/adr/0066-games-of-a-computer.md)): finding one on the home
//! network, pairing with it, asking what it has and what is open on it, and playing a game of it.
//!
//! The program on the computer is Sunshine, or another that speaks its protocol. All that a
//! computer answers comes from outside of the console, and is checked and bounded here.

pub mod computer;
pub mod discovery;
mod error;
mod hex;
pub mod host;
mod http;
pub mod library;
pub mod pairing;
mod random;
pub mod stream;
pub mod wake;

pub use error::{Error, Result};
