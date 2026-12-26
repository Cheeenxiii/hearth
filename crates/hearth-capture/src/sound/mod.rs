//! The sound of one game, alone, as another program of the console hears it.
//!
//! PipeWire joins the console's sound in the default sink, and the console's volume is that of
//! the sink. The capture is linked to the nodes of the game before it: it has the game at the
//! level the game plays, whatever the volume, without the interface or the music of another app.
//! The [nodes of the game](unit) are those of the processes of its unit.
//!
//! A [`Sound`] leaves the game audible on the console, or [takes](Mode::Take) its sound. It
//! leaves nothing behind: the nodes and the links are the connection's, and the sound server
//! removes them when the program ends, however it ends. The game then plays on the console
//! again.

mod graph;
mod queue;
mod tap;
mod unit;

use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use pipewire as pw;
use pw::channel::{Receiver, Sender, channel};
use rustix::io::Errno;

pub use queue::Blocks;

use graph::Graph;
use queue::Writer;
use tap::Tap;

/// Frames in a second.
pub const RATE: u32 = 48_000;
/// Samples in a frame: left, then right.
pub const CHANNELS: usize = 2;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot start the thread of the sound: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the sound server: {0}")]
    Server(#[from] pw::Error),
    #[error("cannot listen to the sound server")]
    Tap,
    #[error("the capture of the sound has ended")]
    Ended,
}

/// What the console plays of the game meanwhile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The same as without a capture.
    Listen,
    /// Nothing. A game that opens a new stream may be heard for the instant that the session
    /// manager takes to move it (see `docs/adr/0092-play-on-another-screen.md`).
    ///
    /// The session manager moves no stream that forbids it. One with `node.dont-move` stays
    /// audible. One with `node.dont-reconnect` too, and WirePlumber ends it with the capture, as
    /// it does when an output of the console is unplugged.
    Take,
}

/// A stretch of the game's sound, one cycle of the sound server: 256 frames, or what another
/// program needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block<'a> {
    /// When the cycle began in which the game gave this sound, on `CLOCK_MONOTONIC`. It is the
    /// clock of the graph, with the jitter of the instants at which the sound card wakes it.
    ///
    /// It jumps when the game played nothing in between.
    pub time: Duration,
    /// Whether it begins with the frame after the last one of the block before.
    pub follows: bool,
    /// Left and right in turn, at [`RATE`].
    pub samples: &'a [f32],
}

enum Command {
    SetMode(Mode, mpsc::Sender<Result<()>>),
    Quit,
}

/// The capture of one game's sound, until it is dropped.
pub struct Sound {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Sound {
    /// Captures what the processes of the systemd unit `unit` play, now and later. The sound
    /// server is that of the session.
    ///
    /// Its graph runs at [`RATE`], Hearth's: nothing is captured at another one.
    pub fn capture(unit: &str, mode: Mode) -> Result<(Sound, Blocks)> {
        let (writer, blocks) = queue::queue().map_err(std::io::Error::from)?;
        let (commands, received) = channel();
        let (ready, started) = mpsc::channel();
        let unit = unit.to_owned();
        let thread = thread::Builder::new()
            .name("sound-capture".into())
            .spawn(move || {
                if let Err(error) = serve(unit, writer, received, &ready) {
                    // Nobody waits for it any more if the capture had started.
                    let _ = ready.send(Err(error));
                }
            })?;
        // From here on, dropping it ends the thread.
        let sound = Sound {
            commands,
            thread: Some(thread),
        };
        started.recv().map_err(|_| Error::Ended)??;
        sound.set_mode(mode)?;
        Ok((sound, blocks))
    }

    /// Gives the sound back to the console, or takes it. The game plays on through it, and the
    /// capture has all of it.
    pub fn set_mode(&self, mode: Mode) -> Result<()> {
        let (reply, answer) = mpsc::channel();
        self.commands
            .send(Command::SetMode(mode, reply))
            .map_err(|_| Error::Ended)?;
        answer.recv().map_err(|_| Error::Ended)?
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        // It fails if the thread has ended, as it does without a sound server.
        let _ = self.commands.send(Command::Quit);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the thread of the sound panicked");
        }
    }
}

/// The thread of the capture, until it is told to quit or the server leaves.
fn serve(
    unit: String,
    writer: Writer,
    commands: Receiver<Command>,
    ready: &mpsc::Sender<Result<()>>,
) -> Result<()> {
    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let core = context.connect_rc(None)?;
    let _core_listener = core
        .add_listener_local()
        .error({
            let main_loop = main_loop.clone();
            move |id, seq, res, message| {
                tracing::warn!(id, seq, res, message, "PipeWire error");
                // Any other is about one object, such as a link whose node has just gone.
                if id == pw::core::PW_ID_CORE && res == -Errno::PIPE.raw_os_error() {
                    main_loop.quit();
                }
            }
        })
        .register();
    let registry = core.get_registry_rc()?;
    let tap = Tap::new(core.clone(), writer)?;
    let graph = Graph::follow(unit, core.clone(), &registry, tap);
    let _commands = commands.attach(main_loop.loop_(), {
        let main_loop = main_loop.clone();
        move |command| match command {
            // Whoever asked may have stopped waiting.
            Command::SetMode(mode, reply) => drop(reply.send(graph.set_mode(mode))),
            Command::Quit => main_loop.quit(),
        }
    });
    let _ = ready.send(Ok(()));
    main_loop.run();
    Ok(())
}
