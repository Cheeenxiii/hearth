//! A white fullscreen window, drawn by the processor, which is one text field.

use std::fs::File;
use std::io::Write as _;
use std::os::fd::AsFd as _;

use anyhow::{Context, Result, anyhow};
use rustix::fs::MemfdFlags;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_compositor::WlCompositor,
    wl_keyboard::{self, KeyState, WlKeyboard},
    wl_registry::WlRegistry,
    wl_seat::WlSeat,
    wl_shm,
    wl_shm::WlShm,
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    zwp_text_input_v3::{self, ZwpTextInputV3},
};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};

const BYTES_PER_PIXEL: i32 = 4;

/// The code of the Enter key in a `wl_keyboard`.
const ENTER: u32 = 28;

struct Window {
    shm: WlShm,
    surface: WlSurface,
    /// The size to draw next, in pixels.
    size: (i32, i32),
    configured: Result<bool>,
    /// The text of the field that the compositor has not applied yet.
    committed: String,
    /// What was typed and not yet told, Enter as a new line.
    typed: String,
    closed: bool,
}

/// Shows the window until the compositor closes it. Calls `shown` once its first picture is
/// with the compositor, and `typed` with what is typed into it.
pub fn show(
    shown: impl FnOnce() -> Result<()>,
    mut typed: impl FnMut(&str) -> Result<()>,
) -> Result<()> {
    let connection = Connection::connect_to_env().context("no Wayland compositor")?;
    let (globals, mut queue) = registry_queue_init::<Window>(&connection)?;
    let handle = queue.handle();
    let compositor: WlCompositor = globals.bind(&handle, 1..=4, ())?;
    let shell: XdgWmBase = globals.bind(&handle, 1..=1, ())?;
    let seat: WlSeat = globals.bind(&handle, 1..=1, ())?;
    seat.get_keyboard(&handle, ());
    let text_inputs: ZwpTextInputManagerV3 = globals.bind(&handle, 1..=1, ())?;
    text_inputs.get_text_input(&seat, &handle, ());
    let surface = compositor.create_surface(&handle, ());
    let toplevel = shell
        .get_xdg_surface(&surface, &handle, ())
        .get_toplevel(&handle, ());
    toplevel.set_title("Test program".to_owned());
    toplevel.set_fullscreen(None);
    surface.commit();

    let mut window = Window {
        shm: globals.bind(&handle, 1..=1, ())?,
        surface,
        size: (1280, 720),
        configured: Ok(false),
        committed: String::new(),
        typed: String::new(),
        closed: false,
    };
    while !std::mem::replace(&mut window.configured, Ok(false))? {
        queue.blocking_dispatch(&mut window)?;
    }
    queue.roundtrip(&mut window)?;
    shown()?;
    while !window.closed {
        queue.blocking_dispatch(&mut window)?;
        std::mem::replace(&mut window.configured, Ok(false))?;
        let text = std::mem::take(&mut window.typed);
        if !text.is_empty() {
            typed(&text)?;
        }
    }
    Ok(())
}

impl Window {
    fn draw(&self, handle: &QueueHandle<Self>) -> Result<()> {
        let (width, height) = self.size;
        let length = width
            .checked_mul(height * BYTES_PER_PIXEL)
            .ok_or_else(|| anyhow!("a window of {width}x{height}"))?;
        let mut pixels = File::from(rustix::fs::memfd_create("picture", MemfdFlags::CLOEXEC)?);
        pixels.write_all(&vec![0xFF; usize::try_from(length)?])?;
        let pool = self.shm.create_pool(pixels.as_fd(), length, handle, ());
        let stride = width * BYTES_PER_PIXEL;
        let format = wl_shm::Format::Xrgb8888;
        let buffer = pool.create_buffer(0, width, height, stride, format, handle, ());
        pool.destroy();
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, width, height);
        self.surface.commit();
        Ok(())
    }
}

impl Dispatch<XdgSurface, ()> for Window {
    fn event(
        window: &mut Self,
        surface: &XdgSurface,
        event: xdg_surface::Event,
        (): &(),
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            window.configured = window.draw(handle).map(|()| true);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for Window {
    fn event(
        window: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xdg_toplevel::Event::Configure { width, height, .. } if width > 0 && height > 0 => {
                window.size = (width, height);
            }
            xdg_toplevel::Event::Close => window.closed = true,
            _ => {}
        }
    }
}

impl Dispatch<XdgWmBase, ()> for Window {
    fn event(
        _: &mut Self,
        shell: &XdgWmBase,
        event: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<ZwpTextInputV3, ()> for Window {
    fn event(
        window: &mut Self,
        text_input: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_text_input_v3::Event::Enter { .. } => {
                text_input.enable();
                text_input.commit();
            }
            zwp_text_input_v3::Event::Leave { .. } => {
                text_input.disable();
                text_input.commit();
            }
            zwp_text_input_v3::Event::CommitString { text } => {
                window.committed = text.unwrap_or_default();
            }
            zwp_text_input_v3::Event::Done { .. } => {
                window.typed.extend(window.committed.drain(..))
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Window {
    fn event(
        window: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Key {
            key: ENTER,
            state: WEnum::Value(KeyState::Pressed),
            ..
        } = event
        {
            window.typed.push('\n');
        }
    }
}

impl Dispatch<WlBuffer, ()> for Window {
    fn event(
        _: &mut Self,
        buffer: &WlBuffer,
        _: wayland_client::protocol::wl_buffer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Released, its one event: each picture has a buffer of its own.
        buffer.destroy();
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Window {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wayland_client::protocol::wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Window: WlCompositor);
delegate_noop!(Window: WlShmPool);
delegate_noop!(Window: ZwpTextInputManagerV3);
delegate_noop!(Window: ignore WlSeat);
delegate_noop!(Window: ignore WlShm);
delegate_noop!(Window: ignore WlSurface);
