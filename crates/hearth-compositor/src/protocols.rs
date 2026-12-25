//! Server side of Hearth's private Wayland protocols (`protocols/wayland/`).
#![allow(
    missing_docs,
    non_upper_case_globals,
    non_camel_case_types,
    clippy::all
)]

pub mod hearth_shell {
    use wayland_server;
    use wayland_server::protocol::*;

    pub mod __interfaces {
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/wayland/hearth-shell-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("../../protocols/wayland/hearth-shell-v1.xml");
}

pub mod hearth_capture {
    use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::*;
    use wayland_server;

    pub mod __interfaces {
        use smithay::reexports::wayland_protocols::ext::image_capture_source::v1::server::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/wayland/hearth-capture-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("../../protocols/wayland/hearth-capture-v1.xml");
}

pub mod hearth_game {
    use smithay::reexports::wayland_protocols::xdg::shell::server::*;
    use wayland_server;

    pub mod __interfaces {
        use smithay::reexports::wayland_protocols::xdg::shell::server::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/wayland/hearth-game-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("../../protocols/wayland/hearth-game-v1.xml");
}
