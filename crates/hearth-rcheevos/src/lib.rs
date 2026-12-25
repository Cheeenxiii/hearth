//! Safe bindings to `rcheevos`, the library that evaluates achievements
//! ([ADR 0090](../../../docs/adr/0090-achievements.md)).

mod memory;
mod runtime;

pub use memory::{Block, Console, Memory};
pub use runtime::{Measured, NotUnderstood, Runtime};
