//! Client side of `hearth-capture-v1` (`protocols/wayland/`).
#![allow(
    missing_docs,
    non_upper_case_globals,
    non_camel_case_types,
    clippy::all
)]

use wayland_client;
use wayland_protocols::ext::image_capture_source::v1::client::*;

pub mod __interfaces {
    use wayland_protocols::ext::image_capture_source::v1::client::__interfaces::*;
    wayland_scanner::generate_interfaces!("../../protocols/wayland/hearth-capture-v1.xml");
}
use self::__interfaces::*;

wayland_scanner::generate_client_code!("../../protocols/wayland/hearth-capture-v1.xml");
