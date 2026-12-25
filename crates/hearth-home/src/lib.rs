//! The store and the rules of the home service
//! ([ADR 0085](../../../docs/adr/0085-the-home-service.md)).

pub mod control;
pub mod database;
mod disk;
pub mod games;
pub mod reach;
pub mod saves;
pub mod service;
pub mod settings;
mod shared;
pub mod shelf;
pub mod store;
