//! hearth-system: what the shell and the recovery client both ask of the
//! system (ADR 0015): its bus, its units, the service manager they run under,
//! its journal, and its locale.

pub mod bus;
pub mod journal;
pub mod locale;
pub mod service;
pub mod system_units;
