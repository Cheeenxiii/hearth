//! Sessions between a host and guests, over a network of this process whose losses, delays and
//! cuts are given, and once over the sockets of this machine.

mod audience;
mod codecs;
mod controls;
mod encoder;
mod loopback;
mod meeting;
mod network;
mod play;
mod stray;
