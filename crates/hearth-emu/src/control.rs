//! `org.hearth.Game1` over peer-to-peer D-Bus.
//!
//! The engine listens on a Unix socket in the unit's runtime directory and
//! serves the interface to every connection it accepts; the shell is the
//! only expected client, and may reconnect after a restart. Method calls
//! never touch engine state: they travel to the main thread as [`Request`]s
//! and the D-Bus reply waits for [`Request::reply`]. Properties are read
//! from a shared copy of the last [`Status`] the main thread reported.

use std::io::ErrorKind;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::Context;
use futures_channel::oneshot;
use zbus::connection::Builder;
use zbus::{Connection, Guid, interface};

/// Object path of the game interface.
const PATH: &str = "/org/hearth/Game1";

/// Pause before accepting again after an accept error such as running out of
/// file descriptors, so that a persistent error cannot spin a core.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// Whether the engine is emulating.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Frames are being emulated.
    Running,
    /// Emulation is stopped, audio corked and the save written.
    Paused,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Paused => "paused",
        }
    }
}

/// What the engine reports to its clients.
#[derive(Clone, Copy, Debug)]
pub struct Status {
    /// Current state.
    pub state: State,
    /// Time the game has been running since the engine started, pauses
    /// excluded.
    pub play_time: Duration,
}

/// What a client asked the engine to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// `Pause()`.
    Pause,
    /// `Resume()`.
    Resume,
}

/// A method call waiting for the main thread.
///
/// The interface raises no errors of its own: a request the main thread
/// drops without replying, because the engine is exiting, is never
/// answered, and the call fails when the process exit closes the
/// connection. A caller is never told that a pause succeeded unless it did.
#[derive(Debug)]
pub struct Request {
    command: Command,
    reply: oneshot::Sender<Status>,
}

impl Request {
    /// The command to obey.
    pub fn command(&self) -> Command {
        self.command
    }

    /// Completes the call with the engine's status after obeying it.
    pub fn reply(self, status: Status) {
        // The client may have disconnected meanwhile; the status is still
        // published to the other connections by the call's task, which is
        // gone too in that case, so there is nothing left to do.
        let _ = self.reply.send(status);
    }
}

/// The status and the live connections, shared by all connections.
#[derive(Debug)]
struct Shared {
    status: Mutex<Status>,
    connections: Mutex<Connections>,
}

/// Live connections, each with an id so that one can be dropped by identity
/// (peer-to-peer connections have no unique name).
#[derive(Debug, Default)]
struct Connections {
    next_id: u64,
    live: Vec<(u64, Connection)>,
}

impl Shared {
    fn status(&self) -> Status {
        *lock(&self.status)
    }

    fn register(&self, connection: Connection) {
        let mut connections = lock(&self.connections);
        connections.live.retain(|(_, c)| !c.is_closed());
        let id = connections.next_id;
        connections.next_id += 1;
        connections.live.push((id, connection));
    }

    /// Stores `new` and announces what changed on every live connection.
    async fn publish(&self, new: Status) {
        let old = std::mem::replace(&mut *lock(&self.status), new);
        let state_changed = old.state != new.state;
        let play_time_changed = old.play_time.as_secs() != new.play_time.as_secs();
        if !state_changed && !play_time_changed {
            return;
        }
        let connections = lock(&self.connections).live.clone();
        for (id, connection) in connections {
            if let Err(error) = announce(&connection, state_changed, play_time_changed).await {
                tracing::debug!(%error, "dropping a control connection that cannot be written to");
                lock(&self.connections).live.retain(|(live, _)| *live != id);
            }
        }
    }
}

async fn announce(connection: &Connection, state: bool, play_time: bool) -> zbus::Result<()> {
    let iface = connection
        .object_server()
        .interface::<_, Game>(PATH)
        .await?;
    let game = iface.get().await;
    if state {
        game.state_changed(iface.signal_emitter()).await?;
    }
    if play_time {
        game.play_time_changed(iface.signal_emitter()).await?;
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while holding these locks (a panic aborts the process),
    // so poisoning cannot be observed.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The interface instance of one connection.
struct Game {
    shared: Arc<Shared>,
    requests: calloop::channel::Sender<Request>,
}

impl Game {
    async fn forward(&self, command: Command) {
        let (reply, answer) = oneshot::channel();
        let answered = match self.requests.send(Request { command, reply }) {
            Ok(()) => answer.await.ok(),
            Err(_) => None,
        };
        match answered {
            Some(status) => self.shared.publish(status).await,
            None => {
                tracing::info!(?command, "the engine is exiting; the call ends with it");
                std::future::pending::<()>().await;
            }
        }
    }
}

#[interface(name = "org.hearth.Game1")]
impl Game {
    async fn pause(&self) {
        self.forward(Command::Pause).await;
    }

    async fn resume(&self) {
        self.forward(Command::Resume).await;
    }

    #[zbus(property)]
    async fn state(&self) -> String {
        self.shared.status().state.as_str().to_owned()
    }

    #[zbus(property)]
    async fn play_time(&self) -> u64 {
        self.shared.status().play_time.as_secs()
    }
}

/// The control socket; dropping it stops accepting and removes the socket
/// file. Connections already established keep being served until their peer
/// closes them or the process exits.
#[derive(Debug)]
pub struct Control {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    /// The listening socket, shut down to wake the acceptor.
    listener: OwnedFd,
    acceptor: Option<JoinHandle<()>>,
}

impl Control {
    /// Listens on `path` and serves every accepted connection. Method calls
    /// are forwarded through `requests`; the D-Bus reply is sent only when the
    /// main thread calls [`Request::reply`].
    ///
    /// Returns once the socket accepts connections. A socket left at `path`
    /// is replaced: the path lies in the unit's private runtime directory, so
    /// whatever socket is there is a leftover of an earlier engine. Anything
    /// else at that path is an error.
    pub fn listen(
        path: &Path,
        initial: Status,
        requests: calloop::channel::Sender<Request>,
    ) -> anyhow::Result<Control> {
        remove_stale_socket(path)?;
        let listener = UnixListener::bind(path)
            .with_context(|| format!("cannot listen on {}", path.display()))?;
        let shared = Arc::new(Shared {
            status: Mutex::new(initial),
            connections: Mutex::new(Connections::default()),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let wake = OwnedFd::from(
            listener
                .try_clone()
                .context("cannot duplicate the control socket")?,
        );
        let acceptor = std::thread::Builder::new()
            .name("game1-accept".into())
            .spawn({
                let stop = Arc::clone(&stop);
                move || accept_loop(&listener, &stop, &shared, &requests)
            })
            .context("cannot start the control accept thread")?;
        tracing::info!(path = %path.display(), "serving org.hearth.Game1");
        Ok(Control {
            path: path.to_owned(),
            stop,
            listener: wake,
            acceptor: Some(acceptor),
        })
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Shutting a listening socket down makes a blocked accept() fail at
        // once; the acceptor then sees `stop`.
        if let Err(error) = rustix::net::shutdown(&self.listener, rustix::net::Shutdown::Both) {
            tracing::warn!(%error, "cannot shut the control socket down");
        }
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
        if let Err(error) = std::fs::remove_file(&self.path) {
            tracing::warn!(%error, path = %self.path.display(), "cannot remove the control socket");
        }
    }
}

fn remove_stale_socket(path: &Path) -> anyhow::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_socket() => std::fs::remove_file(path)
            .with_context(|| format!("cannot remove the stale socket {}", path.display())),
        Ok(_) => anyhow::bail!("{} exists and is not a socket", path.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("cannot inspect {}", path.display())),
    }
}

fn accept_loop(
    listener: &UnixListener,
    stop: &AtomicBool,
    shared: &Arc<Shared>,
    requests: &calloop::channel::Sender<Request>,
) {
    loop {
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => {
                tracing::warn!(%error, "cannot accept a control connection");
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(ACCEPT_BACKOFF);
                continue;
            }
        };
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let game = Game {
            shared: Arc::clone(shared),
            requests: requests.clone(),
        };
        // The handshake waits for the peer, so it must not hold up accepting.
        let shared = Arc::clone(shared);
        let spawned = std::thread::Builder::new()
            .name("game1-handshake".into())
            .spawn(move || match zbus::block_on(handshake(stream, game)) {
                Ok(connection) => shared.register(connection),
                Err(error) => tracing::warn!(%error, "control handshake failed"),
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "cannot start a control handshake thread");
        }
    }
}

async fn handshake(stream: UnixStream, game: Game) -> zbus::Result<Connection> {
    Builder::unix_stream(stream)
        .server(Guid::generate())
        .p2p()
        .serve_at(PATH, game)
        .build()
        .await
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::mpsc;

    use calloop::EventLoop;
    use calloop::channel::{Channel, Event};
    use futures_util::StreamExt;
    use zbus::proxy;

    use super::*;

    #[proxy(
        interface = "org.hearth.Game1",
        default_service = "org.hearth.Game1",
        default_path = "/org/hearth/Game1"
    )]
    trait Game1 {
        fn pause(&self) -> zbus::Result<()>;
        fn resume(&self) -> zbus::Result<()>;
        #[zbus(property)]
        fn state(&self) -> zbus::Result<String>;
        #[zbus(property)]
        fn play_time(&self) -> zbus::Result<u64>;
    }

    /// Runs `future` on a helper thread so that a hang fails the test.
    fn run<F>(future: F)
    where
        F: Future<Output = zbus::Result<()>> + Send + 'static,
    {
        let (done, finished) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(zbus::block_on(future));
        });
        let outcome = finished.recv_timeout(Duration::from_secs(20));
        assert!(matches!(outcome, Ok(Ok(()))), "{outcome:?}");
    }

    /// How the fake main thread treats requests.
    #[derive(Clone, Copy)]
    enum Behaviour {
        Obey,
        Drop,
    }

    const PAUSED_AT: Duration = Duration::from_secs(42);

    /// Plays the engine's main thread: obeys requests, or drops them.
    fn fake_main(channel: Channel<Request>, behaviour: Behaviour) {
        std::thread::spawn(move || {
            let Ok(mut event_loop) = EventLoop::<bool>::try_new() else {
                return;
            };
            let inserted = event_loop
                .handle()
                .insert_source(channel, move |event, (), closed| {
                    let Event::Msg(request) = event else {
                        *closed = true;
                        return;
                    };
                    let status = match request.command() {
                        Command::Pause => Status {
                            state: State::Paused,
                            play_time: PAUSED_AT,
                        },
                        Command::Resume => Status {
                            state: State::Running,
                            play_time: PAUSED_AT,
                        },
                    };
                    match behaviour {
                        Behaviour::Obey => request.reply(status),
                        Behaviour::Drop => drop(request),
                    }
                })
                .is_ok();
            let mut closed = !inserted;
            while !closed && event_loop.dispatch(None, &mut closed).is_ok() {}
        });
    }

    fn serve(dir: &Path, behaviour: Behaviour) -> anyhow::Result<(Control, PathBuf)> {
        let path = dir.join("game.sock");
        let (sender, channel) = calloop::channel::channel();
        fake_main(channel, behaviour);
        let initial = Status {
            state: State::Running,
            play_time: Duration::from_millis(1500),
        };
        Ok((Control::listen(&path, initial, sender)?, path))
    }

    async fn client(path: &Path) -> zbus::Result<Game1Proxy<'static>> {
        let stream = UnixStream::connect(path)?;
        let connection = Builder::unix_stream(stream).p2p().build().await?;
        Game1Proxy::new(&connection).await
    }

    #[test]
    fn pause_and_resume_round_trip() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let game = client(&path).await?;
            assert_eq!(game.state().await?, "running");
            assert_eq!(game.play_time().await?, 1);
            game.pause().await?;
            assert_eq!(game.state().await?, "paused");
            assert_eq!(game.play_time().await?, 42);
            game.resume().await?;
            assert_eq!(game.state().await?, "running");
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn every_connection_hears_property_changes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let caller = client(&path).await?;
            let listener = client(&path).await?;
            let mut states = listener.receive_state_changed().await;
            let mut play_times = listener.receive_play_time_changed().await;
            // Both streams start with the current value.
            assert_eq!(
                states
                    .next()
                    .await
                    .ok_or(zbus::Error::InvalidReply)?
                    .get()
                    .await?,
                "running"
            );
            play_times.next().await;

            caller.pause().await?;
            let state = states.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(state.get().await?, "paused");
            let play_time = play_times.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(play_time.get().await?, 42);
            // The caller sees the new value as soon as its call returns.
            assert_eq!(caller.state().await?, "paused");
            Ok(())
        });
        Ok(())
    }

    /// Whether a `Pause()` on `path` is still unanswered after a while.
    fn pause_is_unanswered(path: &Path) -> bool {
        let (done, answered) = mpsc::channel();
        let path = path.to_owned();
        std::thread::spawn(move || {
            let _ = done.send(zbus::block_on(async { client(&path).await?.pause().await }));
        });
        answered.recv_timeout(Duration::from_millis(500)).is_err()
    }

    #[test]
    fn a_dropped_request_is_never_answered() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, path) = serve(dir.path(), Behaviour::Drop)?;
        assert!(pause_is_unanswered(&path));
        run(async move {
            assert_eq!(client(&path).await?.state().await?, "running");
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn a_call_to_a_vanished_main_thread_is_never_answered() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("game.sock");
        let (sender, channel) = calloop::channel::channel();
        drop(channel);
        let status = Status {
            state: State::Running,
            play_time: Duration::ZERO,
        };
        let _control = Control::listen(&path, status, sender)?;
        assert!(pause_is_unanswered(&path));
        Ok(())
    }

    #[test]
    fn dropping_removes_the_socket_and_a_stale_one_is_replaced() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (control, path) = serve(dir.path(), Behaviour::Obey)?;
        assert!(path.exists());
        drop(control);
        assert!(!path.exists());

        let stale = UnixListener::bind(&path)?;
        drop(stale);
        assert!(path.exists());
        let (_control, _) = serve(dir.path(), Behaviour::Obey)?;
        run(async move { client(&path).await?.pause().await });
        Ok(())
    }

    #[test]
    fn a_regular_file_is_not_replaced() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("game.sock");
        std::fs::write(&path, b"data")?;
        assert!(serve(dir.path(), Behaviour::Obey).is_err());
        assert!(path.exists());
        Ok(())
    }
}
