//! `org.hearth.Game1` over peer-to-peer D-Bus.
//!
//! The engine listens on a Unix socket in the unit's runtime directory and
//! serves the interface to every connection it accepts; the shell is the
//! only expected client, and may reconnect after a restart. Method calls
//! and property writes never touch engine state: they travel to the main
//! thread as [`Request`]s and the D-Bus reply waits for [`Request::reply`].
//! A write of the current value travels too: a write before it may still be
//! on its way, and the last one must win.
//! Properties are read from a shared copy of the last [`Status`] the main
//! thread reported. The main thread stores every status itself, in order,
//! and queues what changed for every live connection; each connection has a
//! thread of its own that announces the queued changes, so the main thread
//! never waits for a D-Bus write and a client that stops reading stalls only
//! its own connection. Every property change is announced that way and only
//! that way: the picture setters leave the announcement to the queue.
//! The lists of achievements grow, so they are kept beside the status, which
//! is copied at every report, and only touched when one of them changes.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::io::ErrorKind;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use futures_channel::{mpsc as queue, oneshot};
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use zbus::connection::Builder;
use zbus::object_server::{Interface, InterfaceRef};
use zbus::{Connection, Guid, Variant, fdo, interface};

use crate::achievements::AchievementProgress;
use crate::discs::DiscStatus;
use crate::save_error::SaveError;
use crate::settings::{Picture, PictureSettings, Surround};

/// Object path of the game interface.
const PATH: &str = "/org/hearth/Game1";

/// Pause before accepting again after an accept error such as running out of
/// file descriptors, so that a persistent error cannot spin a core.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// Whether the game runs, as the engine last reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The game runs.
    Running,
    /// `Pause()` was obeyed.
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

/// Whether the console keeps up with a game, by the last times that it was played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    InTime,
    Slow,
}

impl Speed {
    fn as_str(self) -> &'static str {
        match self {
            Speed::InTime => "in-time",
            Speed::Slow => "slow",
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
    /// Why the game's save is not on the storage, if it is not.
    pub save_error: Option<SaveError>,
    /// How the picture is drawn.
    pub picture: PictureSettings,
    /// Whether games may make controllers vibrate.
    pub vibration: bool,
    /// The discs of the game.
    pub discs: DiscStatus,
    /// Whether this console keeps up with the game, once it was played enough to tell.
    pub speed: Option<Speed>,
    /// Whether the console does work of its own, which can hold the game back.
    pub console_busy: bool,
}

/// What a client asked the engine to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// `Pause()`.
    Pause,
    /// `Resume()`.
    Resume,
    /// A write of `Picture`.
    Picture(Picture),
    /// A write of `Surround`.
    Surround(Surround),
    /// A write of `FillScreen`.
    FillScreen(bool),
    /// A write of `Vibration`.
    Vibration(bool),
    /// A write of `Disc`, one of the game's.
    Disc(u32),
    /// A write of `ConsoleBusy`.
    ConsoleBusy(bool),
}

/// A method call or property write waiting for the main thread.
///
/// The one error the interface raises is `InvalidArgs` for a value no
/// property takes, which never reaches the main thread. A request the main
/// thread drops without replying, because the engine is exiting, is never
/// answered, and the call fails when the process exit closes the
/// connection. A caller is never told that a pause succeeded unless it did.
#[derive(Debug)]
pub struct Request {
    command: Command,
    shared: Arc<Shared>,
    done: oneshot::Sender<()>,
}

impl Request {
    /// The command to obey.
    pub fn command(&self) -> Command {
        self.command
    }

    /// Completes the call with the engine's status after obeying it. The
    /// status is stored before the call returns, so the caller reads it.
    pub fn reply(self, status: Status) {
        self.shared.update(|stored| *stored = status);
        // The client may have disconnected meanwhile; the status is
        // published all the same.
        let _ = self.done.send(());
    }
}

/// Stores the status the main thread reports on its own and has its changes
/// announced. Only the main thread holds it, next to the [`Request`]s it
/// answers, so the statuses are stored in the order it reports them.
#[derive(Debug)]
pub struct Publisher {
    shared: Arc<Shared>,
}

impl Publisher {
    /// Stores `save_error` at once and has the change announced on every
    /// live connection, without waiting for the announcement. The play time
    /// stays what the last pause reported, as the interface promises.
    pub fn publish_save_error(&self, save_error: Option<SaveError>) {
        self.shared.update(|stored| stored.save_error = save_error);
    }

    /// Stores what the drive did on its own, announced like the save error.
    pub fn publish_discs(&self, discs: DiscStatus) {
        self.shared.update(|stored| stored.discs = discs);
    }

    /// Stores what the play showed, announced like the save error.
    pub fn publish_speed(&self, speed: Option<Speed>) {
        self.shared.update(|stored| stored.speed = speed);
    }

    /// Adds an achievement that the game has just unlocked, announced like the
    /// save error. One that was added before changes nothing.
    pub fn publish_unlocked(&self, achievement: u32, at: SystemTime) {
        let at = at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        self.shared.unlock(achievement, at);
    }

    /// Stores how far the player is in the achievements that count something,
    /// without those whose count is 0. For a pause: called before
    /// [`Request::reply`], it is announced before `Pause()` returns.
    pub fn publish_progress(&self, progress: Vec<AchievementProgress>) {
        self.shared.set_progress(progress);
    }
}

/// The properties whose value changed.
#[derive(Clone, Copy, Debug, Default)]
struct Changes {
    state: bool,
    play_time: bool,
    save_error: bool,
    picture: bool,
    surround: bool,
    fill_screen: bool,
    vibration: bool,
    disc: bool,
    disc_error: bool,
    speed: bool,
    console_busy: bool,
    unlocked: bool,
    progress: bool,
}

impl Changes {
    /// The achievements are not part of a status.
    fn between(old: Status, new: Status) -> Changes {
        Changes {
            state: old.state != new.state,
            play_time: old.play_time.as_secs() != new.play_time.as_secs(),
            save_error: old.save_error != new.save_error,
            picture: old.picture.picture != new.picture.picture,
            surround: old.picture.surround != new.picture.surround,
            fill_screen: old.picture.fill_screen != new.picture.fill_screen,
            vibration: old.vibration != new.vibration,
            disc: old.discs.disc != new.discs.disc,
            disc_error: old.discs.error != new.discs.error,
            speed: old.speed != new.speed,
            console_busy: old.console_busy != new.console_busy,
            unlocked: false,
            progress: false,
        }
    }

    fn any(self) -> bool {
        self.state
            || self.play_time
            || self.save_error
            || self.picture
            || self.surround
            || self.fill_screen
            || self.vibration
            || self.disc
            || self.disc_error
            || self.speed
            || self.console_busy
            || self.unlocked
            || self.progress
    }
}

/// What one connection's announcer does next, in order.
#[derive(Debug)]
enum Event {
    Changed(Changes),
    /// Answered once the changes before it are announced.
    Barrier(oneshot::Sender<()>),
}

/// The status and the queue of every live connection, shared by all
/// connections.
#[derive(Debug)]
struct Shared {
    inner: Mutex<Inner>,
}

#[derive(Debug)]
struct Inner {
    status: Status,
    /// The achievements unlocked since the engine started, oldest first, each
    /// with its time in seconds since 1 January 1970.
    unlocked: Vec<(u32, u64)>,
    progress: Vec<AchievementProgress>,
    /// One per connection; a connection whose announcer ended is dropped
    /// at the next change.
    queues: Vec<queue::UnboundedSender<Event>>,
}

impl Inner {
    /// Queues what changed for every live connection.
    fn announce(&mut self, changes: Changes) {
        if changes.any() {
            self.queues
                .retain(|queue| queue.unbounded_send(Event::Changed(changes)).is_ok());
        }
    }
}

impl Shared {
    fn status(&self) -> Status {
        lock(&self.inner).status
    }

    /// Adds a connection; it is queued every change from now on.
    fn subscribe(
        &self,
    ) -> (
        queue::UnboundedSender<Event>,
        queue::UnboundedReceiver<Event>,
    ) {
        let (sender, receiver) = queue::unbounded();
        lock(&self.inner).queues.push(sender.clone());
        (sender, receiver)
    }

    /// Changes the stored status and queues what changed for every live
    /// connection. Both happen under the lock, so every queue holds the
    /// changes in the order of the stores.
    fn update(&self, change: impl FnOnce(&mut Status)) {
        let mut inner = lock(&self.inner);
        let old = inner.status;
        change(&mut inner.status);
        let changes = Changes::between(old, inner.status);
        inner.announce(changes);
    }

    fn unlock(&self, achievement: u32, at: u64) {
        let mut inner = lock(&self.inner);
        if inner.unlocked.iter().any(|&(id, _)| id == achievement) {
            return;
        }
        inner.unlocked.push((achievement, at));
        inner.announce(Changes {
            unlocked: true,
            ..Changes::default()
        });
    }

    fn set_progress(&self, progress: Vec<AchievementProgress>) {
        let mut inner = lock(&self.inner);
        if inner.progress == progress {
            return;
        }
        inner.progress = progress;
        inner.announce(Changes {
            progress: true,
            ..Changes::default()
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing panics while holding these locks (a panic aborts the process),
    // so poisoning cannot be observed.
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Announces the queued changes on `connection`, in order, until the
/// connection closes or cannot be written to.
async fn announce(connection: &Connection, mut events: queue::UnboundedReceiver<Event>) {
    loop {
        let next = pin!(events.next());
        let closed = pin!(connection.closed());
        let Either::Left((Some(event), _)) = select(next, closed).await else {
            return;
        };
        match event {
            Event::Changed(changes) => {
                if let Err(error) = emit(connection, changes).await {
                    tracing::debug!(%error, "dropping a control connection that cannot be written to");
                    return;
                }
            }
            Event::Barrier(done) => {
                let _ = done.send(());
            }
        }
    }
}

async fn emit(connection: &Connection, changes: Changes) -> zbus::Result<()> {
    let iface = connection
        .object_server()
        .interface::<_, Game>(PATH)
        .await?;
    let game = iface.get().await;
    if changes.state {
        game.state_changed(iface.signal_emitter()).await?;
    }
    if changes.play_time {
        game.play_time_changed(iface.signal_emitter()).await?;
    }
    if changes.save_error {
        game.save_error_changed(iface.signal_emitter()).await?;
    }
    let picture = game.shared.status().picture;
    if changes.picture {
        property_changed(&iface, "Picture", picture.picture.as_str().to_owned()).await?;
    }
    if changes.surround {
        property_changed(&iface, "Surround", picture.surround.as_str().to_owned()).await?;
    }
    if changes.fill_screen {
        property_changed(&iface, "FillScreen", picture.fill_screen).await?;
    }
    if changes.vibration {
        property_changed(&iface, "Vibration", game.shared.status().vibration).await?;
    }
    if changes.disc {
        property_changed(&iface, "Disc", game.shared.status().discs.disc).await?;
    }
    if changes.disc_error {
        game.disc_error_changed(iface.signal_emitter()).await?;
    }
    if changes.speed {
        game.speed_changed(iface.signal_emitter()).await?;
    }
    if changes.console_busy {
        property_changed(&iface, "ConsoleBusy", game.shared.status().console_busy).await?;
    }
    if changes.unlocked {
        game.unlocked_changed(iface.signal_emitter()).await?;
    }
    if changes.progress {
        game.progress_changed(iface.signal_emitter()).await?;
    }
    Ok(())
}

/// Announces `value` as the new value of `property` with `PropertiesChanged`.
/// The settings properties have no generated announcement, since a setter
/// must not announce: the write is announced once, in order, by the queue.
async fn property_changed(
    iface: &InterfaceRef<Game>,
    property: &str,
    value: impl Into<Variant<'_>>,
) -> zbus::Result<()> {
    fdo::Properties::properties_changed(
        iface.signal_emitter(),
        Game::name(),
        HashMap::from([(property, value.into())]),
        Cow::Borrowed(&[]),
    )
    .await
}

/// The interface instance of one connection.
struct Game {
    shared: Arc<Shared>,
    requests: calloop::channel::Sender<Request>,
    /// The queue of this connection's announcer.
    queue: queue::UnboundedSender<Event>,
}

impl Game {
    async fn forward(&self, command: Command) {
        let (done, answer) = oneshot::channel();
        let request = Request {
            command,
            shared: Arc::clone(&self.shared),
            done,
        };
        let answered = match self.requests.send(request) {
            Ok(()) => answer.await.is_ok(),
            Err(_) => false,
        };
        if answered {
            self.announced().await;
        } else {
            tracing::info!(?command, "the engine is exiting; the call ends with it");
            std::future::pending::<()>().await;
        }
    }

    /// Returns once this connection has announced everything stored before
    /// the call. A call replies only then: a client that caches properties
    /// from the announcements must have the new status when its call
    /// returns.
    async fn announced(&self) {
        let (done, announced) = oneshot::channel();
        if self.queue.unbounded_send(Event::Barrier(done)).is_ok() {
            let _ = announced.await;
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

    #[zbus(property)]
    async fn save_error(&self) -> String {
        self.shared
            .status()
            .save_error
            .map_or("", SaveError::as_str)
            .to_owned()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    async fn picture(&self) -> String {
        self.shared.status().picture.picture.as_str().to_owned()
    }

    #[zbus(property)]
    async fn set_picture(&self, value: String) -> fdo::Result<()> {
        let picture = Picture::parse(&value).ok_or_else(|| invalid("Picture", &value))?;
        self.forward(Command::Picture(picture)).await;
        Ok(())
    }

    #[zbus(property(emits_changed_signal = "false"))]
    async fn surround(&self) -> String {
        self.shared.status().picture.surround.as_str().to_owned()
    }

    #[zbus(property)]
    async fn set_surround(&self, value: String) -> fdo::Result<()> {
        let surround = Surround::parse(&value).ok_or_else(|| invalid("Surround", &value))?;
        self.forward(Command::Surround(surround)).await;
        Ok(())
    }

    #[zbus(property(emits_changed_signal = "false"))]
    async fn fill_screen(&self) -> bool {
        self.shared.status().picture.fill_screen
    }

    #[zbus(property)]
    async fn set_fill_screen(&self, value: bool) {
        self.forward(Command::FillScreen(value)).await;
    }

    #[zbus(property(emits_changed_signal = "false"))]
    async fn vibration(&self) -> bool {
        self.shared.status().vibration
    }

    #[zbus(property)]
    async fn set_vibration(&self, value: bool) {
        self.forward(Command::Vibration(value)).await;
    }

    #[zbus(property(emits_changed_signal = "const"))]
    async fn discs(&self) -> u32 {
        self.shared.status().discs.discs
    }

    #[zbus(property(emits_changed_signal = "false"))]
    async fn disc(&self) -> u32 {
        self.shared.status().discs.disc
    }

    #[zbus(property)]
    async fn set_disc(&self, value: u32) -> fdo::Result<()> {
        if !(1..=self.shared.status().discs.discs).contains(&value) {
            return Err(invalid("Disc", &value));
        }
        self.forward(Command::Disc(value)).await;
        Ok(())
    }

    #[zbus(property)]
    async fn disc_error(&self) -> bool {
        self.shared.status().discs.error
    }

    #[zbus(property)]
    async fn speed(&self) -> String {
        self.shared
            .status()
            .speed
            .map_or("", Speed::as_str)
            .to_owned()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    async fn console_busy(&self) -> bool {
        self.shared.status().console_busy
    }

    #[zbus(property)]
    async fn set_console_busy(&self, value: bool) {
        self.forward(Command::ConsoleBusy(value)).await;
    }

    #[zbus(property)]
    async fn unlocked(&self) -> Vec<(u32, u64)> {
        lock(&self.shared.inner).unlocked.clone()
    }

    #[zbus(property)]
    async fn progress(&self) -> Vec<(u32, u32, u32)> {
        lock(&self.shared.inner)
            .progress
            .iter()
            .map(|progress| (progress.id, progress.value, progress.target))
            .collect()
    }
}

fn invalid(property: &str, value: &(impl fmt::Debug + ?Sized)) -> fdo::Error {
    fdo::Error::InvalidArgs(format!("{value:?} is not a value of {property}"))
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
    /// Returns the control socket and the [`Publisher`] for the status the
    /// main thread reports on its own, once the socket accepts connections. A
    /// socket left at `path` is replaced: the path lies in the unit's private
    /// runtime directory, so whatever socket is there is a leftover of an
    /// earlier engine. Anything else at that path is an error.
    pub fn listen(
        path: &Path,
        initial: Status,
        requests: calloop::channel::Sender<Request>,
    ) -> anyhow::Result<(Control, Publisher)> {
        remove_stale_socket(path)?;
        let listener = UnixListener::bind(path)
            .with_context(|| format!("cannot listen on {}", path.display()))?;
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                status: initial,
                unlocked: Vec::new(),
                progress: Vec::new(),
                queues: Vec::new(),
            }),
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
                let shared = Arc::clone(&shared);
                move || accept_loop(&listener, &stop, &shared, &requests)
            })
            .context("cannot start the control accept thread")?;
        tracing::info!(path = %path.display(), "serving org.hearth.Game1");
        Ok((
            Control {
                path: path.to_owned(),
                stop,
                listener: wake,
                acceptor: Some(acceptor),
            },
            Publisher { shared },
        ))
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
            Err(_) if stop.load(Ordering::SeqCst) => return,
            Err(error) => {
                tracing::warn!(%error, "cannot accept a control connection");
                std::thread::sleep(ACCEPT_BACKOFF);
                continue;
            }
        };
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let (queue, events) = shared.subscribe();
        let game = Game {
            shared: Arc::clone(shared),
            requests: requests.clone(),
            queue,
        };
        // The thread lives as long as its connection: the handshake waits
        // for the peer, so it must not hold up accepting, and a client that
        // stops reading must stall nobody else.
        let spawned = std::thread::Builder::new()
            .name("game1-connection".into())
            .spawn(move || {
                zbus::block_on(async {
                    match handshake(stream, game).await {
                        Ok(connection) => announce(&connection, events).await,
                        Err(error) => tracing::warn!(%error, "control handshake failed"),
                    }
                });
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "cannot start a control connection thread");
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
    use futures_util::future::join;
    use futures_util::{FutureExt, StreamExt};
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
        #[zbus(property)]
        fn save_error(&self) -> zbus::Result<String>;
        #[zbus(property)]
        fn picture(&self) -> zbus::Result<String>;
        #[zbus(property)]
        fn set_picture(&self, value: &str) -> zbus::Result<()>;
        #[zbus(property)]
        fn surround(&self) -> zbus::Result<String>;
        #[zbus(property)]
        fn set_surround(&self, value: &str) -> zbus::Result<()>;
        #[zbus(property)]
        fn fill_screen(&self) -> zbus::Result<bool>;
        #[zbus(property)]
        fn set_fill_screen(&self, value: bool) -> zbus::Result<()>;
        #[zbus(property)]
        fn vibration(&self) -> zbus::Result<bool>;
        #[zbus(property)]
        fn set_vibration(&self, value: bool) -> zbus::Result<()>;
        #[zbus(property)]
        fn disc(&self) -> zbus::Result<u32>;
        #[zbus(property)]
        fn set_disc(&self, value: u32) -> zbus::Result<()>;
        #[zbus(property)]
        fn disc_error(&self) -> zbus::Result<bool>;
        #[zbus(property)]
        fn speed(&self) -> zbus::Result<String>;
        #[zbus(property)]
        fn console_busy(&self) -> zbus::Result<bool>;
        #[zbus(property)]
        fn set_console_busy(&self, value: bool) -> zbus::Result<()>;
        #[zbus(property)]
        fn unlocked(&self) -> zbus::Result<Vec<(u32, u64)>>;
        #[zbus(property)]
        fn progress(&self) -> zbus::Result<Vec<(u32, u32, u32)>>;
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
                    let mut status = initial();
                    match request.command() {
                        Command::Pause => {
                            status.state = State::Paused;
                            status.play_time = PAUSED_AT;
                        }
                        Command::Resume => status.play_time = PAUSED_AT,
                        Command::Picture(picture) => status.picture.picture = picture,
                        Command::Surround(surround) => status.picture.surround = surround,
                        Command::FillScreen(fill_screen) => {
                            status.picture.fill_screen = fill_screen
                        }
                        Command::Vibration(vibration) => status.vibration = vibration,
                        Command::Disc(disc) => status.discs.disc = disc,
                        Command::ConsoleBusy(busy) => status.console_busy = busy,
                    }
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

    fn initial() -> Status {
        Status {
            state: State::Running,
            play_time: Duration::from_millis(1500),
            save_error: None,
            picture: PictureSettings::default(),
            vibration: true,
            discs: DiscStatus {
                discs: 2,
                disc: 1,
                error: false,
            },
            speed: None,
            console_busy: false,
        }
    }

    fn serve(dir: &Path, behaviour: Behaviour) -> anyhow::Result<(Control, Publisher, PathBuf)> {
        let path = dir.join("game.sock");
        let (sender, channel) = calloop::channel::channel();
        fake_main(channel, behaviour);
        let (control, publisher) = Control::listen(&path, initial(), sender)?;
        Ok((control, publisher, path))
    }

    async fn client(path: &Path) -> zbus::Result<Game1Proxy<'static>> {
        let stream = UnixStream::connect(path)?;
        let connection = Builder::unix_stream(stream).p2p().build().await?;
        Game1Proxy::new(&connection).await
    }

    #[test]
    fn pause_and_resume_round_trip() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, _publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let game = client(&path).await?;
            assert_eq!(game.state().await?, "running");
            assert_eq!(game.play_time().await?, 1);
            assert_eq!(game.save_error().await?, "");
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
    fn picture_settings_are_written_through_the_main_thread() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, _publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let game = client(&path).await?;
            assert_eq!(game.picture().await?, "sharp");
            assert_eq!(game.surround().await?, "black");
            assert!(!game.fill_screen().await?);
            game.set_picture("soft").await?;
            assert_eq!(game.picture().await?, "soft");
            game.set_surround("blurred").await?;
            assert_eq!(game.surround().await?, "blurred");
            game.set_fill_screen(true).await?;
            assert!(game.fill_screen().await?);
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn vibration_is_written_through_the_main_thread() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, _publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let caller = client(&path).await?;
            let listener = client(&path).await?;
            let mut heard = listener.receive_vibration_changed().await;
            heard.next().await;
            assert!(caller.vibration().await?);
            caller.set_vibration(false).await?;
            assert!(!caller.vibration().await?);
            let change = heard.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert!(!change.get().await?);
            caller.set_vibration(true).await?;
            assert!(caller.vibration().await?);
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn work_of_the_console_is_written_and_a_slow_game_announced() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let game = client(&path).await?;
            let mut heard = game.receive_speed_changed().await;
            let first = heard.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(first.get().await?, "");
            publisher.publish_speed(Some(Speed::Slow));
            let change = heard.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(change.get().await?, "slow");
            assert!(!game.console_busy().await?);
            game.set_console_busy(true).await?;
            assert!(game.console_busy().await?);
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn a_disc_that_does_not_go_in_is_announced() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let caller = client(&path).await?;
            let mut discs = caller.receive_disc_changed().await;
            let mut errors = caller.receive_disc_error_changed().await;
            discs.next().await;
            errors.next().await;
            caller.set_disc(2).await?;
            let change = discs.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(change.get().await?, 2);

            publisher.publish_discs(DiscStatus {
                error: true,
                ..initial().discs
            });
            let failed = errors.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert!(failed.get().await?);
            let change = discs.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(change.get().await?, 1);
            assert!(caller.set_disc(3).await.is_err());
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn a_value_no_property_takes_is_an_invalid_argument() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, _publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let game = client(&path).await?;
            for refused in [
                game.set_picture("crisp").await,
                game.set_picture("Soft").await,
                game.set_surround("").await,
            ] {
                assert!(
                    matches!(&refused, Err(zbus::Error::FDO(error))
                        if matches!(**error, fdo::Error::InvalidArgs(_))),
                    "{refused:?}"
                );
            }
            assert_eq!(game.picture().await?, "sharp");
            assert_eq!(game.surround().await?, "black");
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn the_last_of_two_writes_in_flight_wins() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("game.sock");
        let (sender, requests) = calloop::channel::channel::<Request>();
        let _control = Control::listen(&path, initial(), sender)?;
        let (arrived, first_arrived) = oneshot::channel();
        // Answers no request before both have arrived.
        std::thread::spawn(move || {
            let mut arrived = Some(arrived);
            let mut received = Vec::new();
            while received.len() < 2 {
                let Ok(request) = requests.recv() else { return };
                received.push(request);
                if let Some(arrived) = arrived.take() {
                    let _ = arrived.send(());
                }
            }
            for request in received {
                let Command::Picture(picture) = request.command() else {
                    return;
                };
                let mut status = initial();
                status.picture.picture = picture;
                request.reply(status);
            }
        });
        run(async move {
            let game = client(&path).await?;
            let first = game.set_picture("soft");
            let second = async {
                let _ = first_arrived.await;
                // The value in force, since the first write is unanswered.
                game.set_picture("sharp").await
            };
            let (first, second) = join(first, second).await;
            first?;
            second?;
            assert_eq!(game.picture().await?, "sharp");
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn every_connection_hears_property_changes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, _publisher, path) = serve(dir.path(), Behaviour::Obey)?;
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

    #[test]
    fn a_picture_change_is_announced_once_to_every_connection() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, _publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let caller = client(&path).await?;
            let listener = client(&path).await?;
            let mut heard = listener.receive_picture_changed().await;
            let mut own = caller.receive_picture_changed().await;
            heard.next().await;
            own.next().await;

            caller.set_picture("soft").await?;
            for stream in [&mut heard, &mut own] {
                let change = stream.next().await.ok_or(zbus::Error::InvalidReply)?;
                assert_eq!(change.get().await?, "soft");
            }

            // Writing the value it already has announces nothing, and a
            // write is announced once: the next announcement is the next
            // change.
            caller.set_picture("soft").await?;
            caller.set_picture("sharp").await?;
            for stream in [&mut heard, &mut own] {
                let change = stream.next().await.ok_or(zbus::Error::InvalidReply)?;
                assert_eq!(change.get().await?, "sharp");
                assert!(stream.next().now_or_never().is_none());
            }
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn an_unprompted_publication_is_announced() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let listener = client(&path).await?;
            let mut errors = listener.receive_save_error_changed().await;
            assert_eq!(
                errors
                    .next()
                    .await
                    .ok_or(zbus::Error::InvalidReply)?
                    .get()
                    .await?,
                ""
            );
            publisher.publish_save_error(Some(SaveError::NoSpace));
            let change = errors.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(change.get().await?, "no-space");
            assert_eq!(listener.save_error().await?, "no-space");
            publisher.publish_save_error(Some(SaveError::Failed));
            let change = errors.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(change.get().await?, "failed");
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn achievements_are_announced_as_they_are_unlocked() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let listener = client(&path).await?;
            let mut heard = listener.receive_unlocked_changed().await;
            let first = heard.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(first.get().await?, []);

            let at = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);
            publisher.publish_unlocked(7, at(1_800_000_000));
            let change = heard.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(change.get().await?, [(7, 1_800_000_000)]);

            // The first time counts, and announces nothing again.
            publisher.publish_unlocked(7, at(1_800_000_001));
            publisher.publish_unlocked(3, at(1_800_000_002));
            let both = [(7, 1_800_000_000), (3, 1_800_000_002)];
            let change = heard.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(change.get().await?, both);
            assert!(heard.next().now_or_never().is_none());

            // A shell that connects late misses nothing.
            assert_eq!(client(&path).await?.unlocked().await?, both);
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn progress_is_known_when_the_pause_returns() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("game.sock");
        let (sender, requests) = calloop::channel::channel::<Request>();
        let (_control, publisher) = Control::listen(&path, initial(), sender)?;
        std::thread::spawn(move || {
            while let Ok(request) = requests.recv() {
                publisher.publish_progress(vec![AchievementProgress {
                    id: 7,
                    value: 37,
                    target: 100,
                }]);
                request.reply(initial());
            }
        });
        run(async move {
            let game = client(&path).await?;
            let mut heard = game.receive_progress_changed().await;
            let first = heard.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(first.get().await?, []);
            game.pause().await?;
            assert_eq!(game.progress().await?, [(7, 37, 100)]);
            assert!(heard.next().now_or_never().is_some());
            // The same progress announces nothing.
            game.pause().await?;
            assert!(heard.next().now_or_never().is_none());
            Ok(())
        });
        Ok(())
    }

    #[test]
    fn a_save_error_alone_keeps_the_play_time() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (_control, publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        run(async move {
            let listener = client(&path).await?;
            let mut play_times = listener.receive_play_time_changed().await;
            let mut errors = listener.receive_save_error_changed().await;
            play_times.next().await;
            errors.next().await;
            publisher.publish_save_error(Some(SaveError::Failed));
            errors.next().await.ok_or(zbus::Error::InvalidReply)?;
            assert_eq!(listener.play_time().await?, 1);
            // Announcements arrive in order: PlayTime would be here already.
            assert!(play_times.next().now_or_never().is_none());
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
        let (_control, _publisher, path) = serve(dir.path(), Behaviour::Drop)?;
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
        let _control = Control::listen(&path, initial(), sender)?;
        assert!(pause_is_unanswered(&path));
        Ok(())
    }

    #[test]
    fn dropping_removes_the_socket_and_a_stale_one_is_replaced() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (control, _publisher, path) = serve(dir.path(), Behaviour::Obey)?;
        assert!(path.exists());
        drop(control);
        assert!(!path.exists());

        let stale = UnixListener::bind(&path)?;
        drop(stale);
        assert!(path.exists());
        let (_control, _publisher, _) = serve(dir.path(), Behaviour::Obey)?;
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
