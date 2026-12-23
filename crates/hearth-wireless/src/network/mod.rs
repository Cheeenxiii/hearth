//! Wi-Fi and wired networks, through NetworkManager.
//!
//! [`serve`] follows NetworkManager and reports a [`State`] each time something the player
//! can see changes. NetworkManager owns everything: the known networks are its profiles,
//! and it reconnects to them by itself. What Hearth adds:
//!
//! - **A network is known once it has worked.** Joining a network creates a volatile profile,
//!   which NetworkManager neither writes to disk, nor connects by itself, and deletes when the
//!   attempt ends. The profile is saved once the connection is up. A new password for a known
//!   network goes the same way: the profile it replaces is deleted after the new one is saved.
//! - **No secret agent.** Passwords are stored in the profiles, which only root reads. When a
//!   password is refused, NetworkManager asks the agents for another one; as there is none, the
//!   attempt fails at once for want of secrets, which is how a wrong password is recognised.
//! - **A network left stays left.** NetworkManager would come back to it after a restart or a
//!   sleep, so leaving it turns off the `autoconnect` of its profile, and using it again turns
//!   it back on, once, as the connection comes up: turned off later, it is being left.
//! - **One wired profile**, whose presence is the "wired connection" setting.

mod bus;
mod client;
mod model;
mod profile;
mod state;
#[cfg(test)]
mod tests;

pub use client::serve;
pub use state::{
    Command, Connection, Event, Failure, InvalidPassphrase, InvalidSsid, JoinFailure, Link,
    Network, NetworkId, Passphrase, Refusal, Security, Signal, Ssid, State, Wifi, Wired, WiredLink,
};
