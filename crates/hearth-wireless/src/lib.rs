//! Bluetooth devices and networks, for the shell: a client of BlueZ and one of
//! NetworkManager, both on the system bus. Neither holds a state of its own: what the
//! services report is the truth, and what the player asks for is a request to them.

pub mod bluetooth;
mod errors;
mod names;
pub mod network;
#[cfg(test)]
mod test_log;
