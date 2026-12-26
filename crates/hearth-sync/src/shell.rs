//! The end of the shell: it lets the program use the store, tells it what to do, and passes
//! on what happens.

mod sinks;
mod store;

use std::net::{Shutdown, SocketAddr};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{io, thread};

use async_channel::{Receiver, Sender};
use hearth_peer::{
    Answer, CandidateId, Event, Friend, GameKey, NodeSettings, PublicKey, Request, RequestError,
    Services, Store,
};

use crate::frame::{End, Frame, FrameError, Kind};
use crate::link::{Load, Outbox, Pending, lock, read_within};
use crate::message::{Answered, Asked, Command, Start, Started};
use crate::pairing::Pairing;
use store::Server;

/// The socket of the program, in the runtime directory of the user.
pub const SOCKET_NAME: &str = "hearth-sync";

/// How long the program takes at most to start and to open the network.
const STARTING: Duration = Duration::from_secs(60);

/// How long a request to another device takes at most. The node gives up well before.
const REQUEST_TIME: Duration = Duration::from_secs(300);

/// Requests that wait for an answer at once.
const REQUESTS_AT_ONCE: usize = 64;

/// Notices that wait for the shell to read them. The program waits beyond.
const NOTICES: usize = 256;

/// How long the shell waits before it connects again: twice as long each time, since a
/// program that fails as it starts, or upon what a device sends, would do so for ever.
const FIRST_DELAY: Duration = Duration::from_millis(250);
const LONGEST_DELAY: Duration = Duration::from_secs(120);

/// A program that stood this long starts again at once.
const STANDING: Duration = Duration::from_secs(600);

/// What the program tells the shell.
#[derive(Clone, PartialEq, Debug)]
pub enum Notice {
    /// The program is on the network, on this port, and knows nothing but the store: friends,
    /// games to bring and games to hold are to be told again.
    Started {
        port: u16,
    },
    Event(Event),
    /// The program is gone, and nobody is connected any more. Another one is on its way.
    Ended,
}

/// The program, for as long as this is kept: once dropped, the program ends, and nothing
/// listens on the network. Its methods are those of [`Node`](hearth_peer::Node), return at
/// once, and do nothing while the program is not there, which [`Notice::Started`] ends.
pub struct Client {
    shared: Arc<Shared>,
    notices: Sender<Notice>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Told once the client is dropped.
    dropped: Condvar,
}

#[derive(Default)]
struct State {
    is_over: bool,
    link: Option<UnixStream>,
    session: Option<Session>,
}

/// A program that has started.
struct Session {
    outbox: Outbox,
    requests: Arc<Pending<Sender<Frame>>>,
    pairing: Pairing,
}

impl Client {
    /// Has the program started by connecting to `socket`, again each time that it ends.
    pub fn start(
        socket: PathBuf,
        settings: &NodeSettings,
        store: Arc<dyn Store>,
        services: Arc<dyn Services>,
    ) -> io::Result<(Self, Receiver<Notice>)> {
        let (notices, receiver) = async_channel::bounded(NOTICES);
        let shared = Arc::new(Shared::default());
        let link = Link {
            socket,
            start: Start::new(settings),
            server: Arc::new(Server::new(store, services)),
            shared: Arc::clone(&shared),
            notices: notices.clone(),
        };
        thread::Builder::new()
            .name("sync-link".to_owned())
            .spawn(move || link.keep())?;
        Ok((Self { shared, notices }, receiver))
    }

    pub fn devices_changed(&self) {
        self.tell(&Command::DevicesChanged);
    }

    pub fn set_friends(&self, friends: Vec<Friend>) {
        self.tell(&Command::SetFriends(friends));
    }

    pub fn changed(&self) {
        self.tell(&Command::Changed);
    }

    pub fn open_pairing(&self) {
        self.tell(&Command::OpenPairing);
    }

    pub fn close_pairing(&self) {
        self.tell(&Command::ClosePairing);
    }

    pub fn pair(&self, with: CandidateId) {
        self.tell(&Command::Pair(with));
    }

    pub fn pair_at(&self, address: SocketAddr) {
        self.tell(&Command::PairAt(address));
    }

    pub fn answer_pairing(&self, digits_are_the_same: bool) {
        self.tell(&Command::AnswerPairing(digits_are_the_same));
    }

    pub fn fetch(&self, game: GameKey) {
        self.tell(&Command::Fetch(game));
    }

    pub fn stop_fetching(&self, game: GameKey, forget: bool) {
        self.tell(&Command::StopFetching { game, forget });
    }

    /// While true, games wait and saves go on: a game that uses the network is in front.
    /// Beside any other game, transfers go on, and give way by the weight of the program's
    /// slice, which gets less of the processor than a game.
    pub fn hold_games(&self, held: bool) {
        self.tell(&Command::HoldGames(held));
    }

    /// One request to a device that is connected.
    pub async fn request(
        &self,
        device: &PublicKey,
        request: Request,
    ) -> Result<Answer, RequestError> {
        let (sender, answer) = async_channel::bounded(1);
        let asked = Asked {
            device: *device,
            request,
        };
        {
            let state = lock(&self.shared.state);
            let session = state.session.as_ref().ok_or(RequestError::Offline)?;
            let id = session.requests.add(sender).ok_or(RequestError::Lost)?;
            let frame = Frame::new(Kind::Request, id, &asked).map_err(|_| {
                session.requests.take(id);
                RequestError::TooLarge
            })?;
            session.outbox.send(frame);
        }
        let in_time = async { answer.recv().await.map_err(|_| RequestError::Lost) };
        let too_late = async {
            async_io::Timer::after(REQUEST_TIME).await;
            Err(RequestError::Lost)
        };
        let frame = futures_lite::future::or(in_time, too_late).await?;
        frame
            .said::<Answered>()
            .map_err(|_| RequestError::Misunderstood)?
            .into()
    }

    fn tell(&self, command: &Command) {
        let mut state = lock(&self.shared.state);
        let Some(session) = &mut state.session else {
            return;
        };
        if let Command::AnswerPairing(digits_are_the_same) = command {
            session.pairing.answer(*digits_are_the_same);
        }
        match Frame::new(Kind::Command, 0, command) {
            Ok(frame) => session.outbox.send(frame),
            Err(error) => tracing::error!(%error, "a command that hearth-sync cannot be told"),
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let mut state = lock(&self.shared.state);
        state.is_over = true;
        if let Some(link) = &state.link {
            // Fails when the program is already gone.
            let _ = link.shutdown(Shutdown::Both);
        }
        drop(state);
        self.shared.dropped.notify_all();
        self.notices.close();
    }
}

/// What the thread that reads the link holds.
struct Link {
    socket: PathBuf,
    start: Start,
    server: Arc<Server>,
    shared: Arc<Shared>,
    notices: Sender<Notice>,
}

impl Link {
    /// Connects until the client is dropped.
    fn keep(&self) {
        let mut delay = FIRST_DELAY;
        loop {
            let begin = Instant::now();
            let end = self.connect();
            let has_started = {
                let mut state = lock(&self.shared.state);
                state.link = None;
                if let Some(session) = state.session.take() {
                    session.requests.end();
                    true
                } else {
                    false
                }
            };
            if has_started {
                // Fails once the client is dropped.
                let _ = self.notices.send_blocking(Notice::Ended);
            }
            if begin.elapsed() >= STANDING {
                delay = FIRST_DELAY;
            }
            if self.is_dropped_within(delay) {
                return;
            }
            if let Err(error) = end {
                tracing::warn!(%error, "hearth-sync is gone, and is started again");
            }
            delay = (delay * 2).min(LONGEST_DELAY);
        }
    }

    fn is_dropped_within(&self, delay: Duration) -> bool {
        let (state, _) = self
            .shared
            .dropped
            .wait_timeout_while(lock(&self.shared.state), delay, |state| !state.is_over)
            .unwrap_or_else(PoisonError::into_inner);
        state.is_over
    }

    /// Serves one program until its end.
    fn connect(&self) -> Result<(), FrameError> {
        let link = UnixStream::connect(&self.socket)?;
        {
            let mut state = lock(&self.shared.state);
            if state.is_over {
                return Ok(());
            }
            state.link = Some(link.try_clone()?);
        }
        let outbox = Outbox::open(link.try_clone()?)?;
        let end = self.serve(&link, &outbox);
        // Those who still answer a call hold the outbox, which alone would keep the program.
        let _ = link.shutdown(Shutdown::Both);
        end
    }

    fn serve(&self, link: &UnixStream, outbox: &Outbox) -> Result<(), FrameError> {
        outbox.send(Frame::new(Kind::Start, 0, &self.start)?);
        let requests = Arc::new(Pending::new(REQUESTS_AT_ONCE));
        let load = Arc::new(Load::default());
        let begin = Instant::now();
        let mut has_started = false;
        loop {
            // The node reads the store before the program has started.
            let limit = (!has_started).then(|| STARTING.saturating_sub(begin.elapsed()));
            let frame = read_within(link, End::Shell, limit)?;
            match frame.kind {
                Kind::Started if !has_started => {
                    let port = match frame.said()? {
                        Started::Port(port) => port,
                        Started::Failed(error) => return Err(io::Error::other(error).into()),
                    };
                    has_started = true;
                    lock(&self.shared.state).session = Some(Session {
                        outbox: outbox.clone(),
                        requests: Arc::clone(&requests),
                        pairing: Pairing::default(),
                    });
                    self.notify(Notice::Started { port })?;
                }
                Kind::Event => {
                    let event: Event = frame.said()?;
                    let is_sound = lock(&self.shared.state)
                        .session
                        .as_mut()
                        .is_some_and(|session| session.pairing.hear(&event));
                    if !is_sound {
                        return Err(FrameError::OutOfTurn);
                    }
                    self.notify(Notice::Event(event))?;
                }
                Kind::Call | Kind::Ask => {
                    let held = load.hold(&frame).ok_or(FrameError::OutOfTurn)?;
                    self.server.answer(frame, held, outbox.clone());
                }
                Kind::Answer => {
                    let waiter = requests.take(frame.id).ok_or(FrameError::OutOfTurn)?;
                    // Refused by a request that was given up.
                    let _ = waiter.try_send(frame);
                }
                _ => return Err(FrameError::OutOfTurn),
            }
        }
    }

    fn notify(&self, notice: Notice) -> Result<(), FrameError> {
        self.notices
            .send_blocking(notice)
            .map_err(|_| FrameError::Ended)
    }
}
