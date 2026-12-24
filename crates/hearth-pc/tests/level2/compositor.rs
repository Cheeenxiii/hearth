//! Stands in for the compositor: a display, and `hearth_game_v1`.

use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use wayland_server::backend::ClientData;
use wayland_server::{Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New};

use self::protocol::hearth_game_v1::{HearthGameV1, Request};

const POLL: Duration = Duration::from_millis(5);

mod protocol {
    #![allow(
        missing_docs,
        non_upper_case_globals,
        non_camel_case_types,
        clippy::all
    )]

    use wayland_protocols::xdg::shell::server::*;
    use wayland_server;

    pub mod __interfaces {
        use wayland_protocols::xdg::shell::server::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../protocols/wayland/hearth-game-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("../../protocols/wayland/hearth-game-v1.xml");
}

/// The display that games are shown on.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub width: u32,
    pub height: u32,
}

/// Runs until it is dropped, which ends the connections it accepted.
pub struct Compositor {
    ended: Arc<AtomicBool>,
    offered: Arc<AtomicU32>,
    thread: Option<JoinHandle<()>>,
}

impl Compositor {
    pub fn listen(socket: &Path, shown: Shown) -> anyhow::Result<Compositor> {
        let listener = UnixListener::bind(socket)?;
        listener.set_nonblocking(true)?;
        let mut display = Display::<State>::new()?;
        display
            .handle()
            .create_global::<State, HearthGameV1, ()>(1, ());
        let ended = Arc::new(AtomicBool::new(false));
        let offered = Arc::new(AtomicU32::new(0));
        let mut state = State {
            shown,
            offered: Arc::clone(&offered),
        };
        let until = Arc::clone(&ended);
        let thread = thread::spawn(move || {
            while !until.load(Ordering::Relaxed) {
                if let Ok((stream, _)) = listener.accept() {
                    let _ = display.handle().insert_client(stream, Arc::new(NoData));
                }
                let _ = display.dispatch_clients(&mut state);
                let _ = display.flush_clients();
                thread::sleep(POLL);
            }
        });
        Ok(Compositor {
            ended,
            offered,
            thread: Some(thread),
        })
    }

    /// The height of the display that the game was offered last, 0 before.
    pub fn offered(&self) -> u32 {
        self.offered.load(Ordering::Relaxed)
    }
}

impl Drop for Compositor {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct NoData;

impl ClientData for NoData {}

struct State {
    shown: Shown,
    offered: Arc<AtomicU32>,
}

impl GlobalDispatch<HearthGameV1, ()> for State {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<HearthGameV1>,
        (): &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let game = data_init.init(resource, ());
        game.display_size(state.shown.width, state.shown.height);
    }
}

impl Dispatch<HearthGameV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        game: &HearthGameV1,
        request: Request,
        (): &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        match request {
            Request::SetDisplayHeight { height } => state.offered.store(height, Ordering::Relaxed),
            Request::CountFrames => {
                game.display_size(state.shown.width, state.shown.height);
                game.frames(0);
            }
            Request::Destroy | Request::SetScreen { .. } => {}
        }
    }
}
