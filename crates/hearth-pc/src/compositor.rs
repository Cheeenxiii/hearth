//! The engine's own connection to the compositor, open as long as the game runs: through it the
//! engine offers the game a size of display and learns how many of its pictures were shown, and
//! its end tells that the compositor is gone.

use std::io::ErrorKind;
use std::os::fd::{AsFd as _, OwnedFd};

use anyhow::Context as _;
use hearth_engine::game_protocol::hearth_game_v1::{Event, HearthGameV1};
use wayland_client::backend::WaylandError;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};

/// The width and height of a display.
pub type Size = (u32, u32);

pub struct Compositor {
    connection: Connection,
    queue: EventQueue<Told>,
    told: Told,
    game: HearthGameV1,
}

/// What the compositor told.
#[derive(Debug, Default)]
struct Told {
    display: Option<Size>,
    frames: Option<u32>,
}

impl Compositor {
    pub fn connect() -> anyhow::Result<Compositor> {
        let connection = Connection::connect_to_env().context("cannot reach the compositor")?;
        let (globals, mut queue) = registry_queue_init::<Told>(&connection)?;
        let game = globals.bind(&queue.handle(), 1..=1, ())?;
        let mut told = Told::default();
        queue.roundtrip(&mut told)?;
        Ok(Compositor {
            connection,
            queue,
            told,
            game,
        })
    }

    /// The display the game is shown on, if there is one.
    pub fn display(&self) -> Option<Size> {
        self.told.display
    }

    /// Shows the programs that connect from now on displays of at most `height` lines.
    pub fn offer(&mut self, height: u32) -> anyhow::Result<()> {
        self.game.set_display_height(height);
        self.queue.roundtrip(&mut self.told)?;
        Ok(())
    }

    /// Asks how many pictures of the game were shown, which [`Compositor::read`] returns.
    pub fn count_frames(&self) -> anyhow::Result<()> {
        self.game.count_frames();
        Ok(self.connection.flush()?)
    }

    /// The file that is readable when the compositor told something, or is gone.
    pub fn readable(&self) -> anyhow::Result<OwnedFd> {
        Ok(self.connection.as_fd().try_clone_to_owned()?)
    }

    /// Reads what the compositor told: how many pictures of the game were shown, if it was
    /// asked. Fails when it is gone.
    pub fn read(&mut self) -> anyhow::Result<Option<u32>> {
        if let Some(guard) = self.queue.prepare_read() {
            match guard.read() {
                Ok(_) => {}
                Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.queue.dispatch_pending(&mut self.told)?;
        Ok(self.told.frames.take())
    }
}

impl Dispatch<HearthGameV1, ()> for Told {
    fn event(
        told: &mut Self,
        _: &HearthGameV1,
        event: Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            Event::DisplaySize { width, height } => told.display = Some((width, height)),
            Event::Frames { count } => told.frames = Some(count),
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Told {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
