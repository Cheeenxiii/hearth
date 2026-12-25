//! Client side of `protocols/wayland/hearth-game-v1.xml`.
#![allow(
    missing_docs,
    non_upper_case_globals,
    non_camel_case_types,
    clippy::all
)]

use wayland_client;
use wayland_protocols::xdg::shell::client::*;

pub mod __interfaces {
    use wayland_protocols::xdg::shell::client::__interfaces::*;
    wayland_scanner::generate_interfaces!("../../protocols/wayland/hearth-game-v1.xml");
}
use self::__interfaces::*;

wayland_scanner::generate_client_code!("../../protocols/wayland/hearth-game-v1.xml");
