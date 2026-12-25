//! Plays a game on another screen ([ADR 0092](../../../docs/adr/0092-play-on-another-screen.md)):
//! the session between the console where it runs and one device that shows it, a browser or
//! another Hearth, over WebRTC. The picture and the sound go one way, encoded; what is held on
//! the controllers and the fingers on the picture go the other.
//!
//! [`Host`] is the console where the game runs, [`Guest`] another Hearth that shows it. Each is
//! a session without sockets and without a clock: the caller gives it the datagrams that come
//! and the time, and asks it for what it wants next ([`Output`]). [`Running`] does so on a
//! thread, with real sockets.
//!
//! The caller brings the exchange that starts a session, an offer and its answer as text,
//! whichever way they travel; the certificate of this console; and the fingerprint of the one
//! other end that may connect. All that comes from the network is checked and bounded here.
//!
//! The words and the states that both ends exchange, and what a web page has to do, are in
//! `protocols/remote-play.md`.

mod audience;
mod controls;
mod error;
mod guest;
mod host;
mod identity;
mod message;
mod peer;
mod picture;
mod running;

pub use audience::{Audience, GUESTS, Order, Rates};
pub use controls::EXPIRY;
pub use error::{End, Error, Result};
pub use guest::{Guest, GuestEvent, GuestSettings};
pub use host::{Host, HostEvent, HostSettings};
pub use identity::{Fingerprint, Identity};
pub use message::{
    CONTROLLERS, CONTROLS, ControllerKind, ControllerState, FINGERS, Family, Finger, PROTOCOL,
    Reason, Touches, WORDS, button,
};
pub use peer::{ARRIVAL, Datagram, Output, SILENCE, Session};
pub use picture::{Codec, Picture, Sound};
pub use running::{Running, Sockets};
