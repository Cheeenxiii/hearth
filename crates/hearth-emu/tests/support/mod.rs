//! What the level 2 and cores test targets share: the real `hearth-compositor`
//! headless engine, a private PipeWire graph, the shell's side of the
//! protocols and a client of `org.hearth.Game1`, around the real `hearth-emu`.

#![allow(dead_code, reason = "each test target uses part of the harness")]

pub mod game_client;
pub mod harness;
pub mod pipewire;
pub mod shell;
