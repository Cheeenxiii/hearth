//! hearth-system: what the shell and the recovery client both ask of the
//! system (ADR 0015): its bus, its units, the service manager they run under,
//! its journal, and its language, with the translations of the interface.

pub mod bus;
pub mod journal;
pub mod language;
pub mod service;
pub mod system_units;
