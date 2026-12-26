//! One gamepad for each client, from its first message until its connection
//! closes.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::time::{Duration, Instant};

use anyhow::Context;
use hearth_remote_pad::{Kind, Labels, MESSAGE_MAX, Reply, Request, State, Vibration};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::net::{RecvFlags, SendFlags, SocketFlags, accept_with, recv, send};

use crate::motors::{Demand, Motors};

/// How long the program stays without a client. The service manager starts it
/// again for the next one.
pub const IDLE: Duration = Duration::from_secs(30);

/// A gamepad that the kernel can have, or has. `AsFd` tells when there are
/// demands.
pub trait Gamepad: AsFd {
    /// Has the kernel announce the gamepad, at rest; returns its number.
    fn create(&mut self, kind: Kind, labels: Labels) -> io::Result<u32>;
    fn set_state(&mut self, state: &State) -> io::Result<()>;
    /// What was asked of its motors since the last call. Whoever asks waits for
    /// this call.
    fn demands(&mut self) -> io::Result<Vec<Demand>>;
    /// The gamepad goes, with all it held; another can be created.
    fn destroy(&mut self) -> io::Result<()>;
}

/// The gamepad of a client.
struct Played<G> {
    gamepad: G,
    motors: Motors,
    /// What the client was last told of its motors.
    told: Vibration,
    /// Whether it had no room for a message: nothing is sent until it has.
    full: bool,
}

struct Client<G> {
    socket: OwnedFd,
    /// None before its first message.
    played: Option<Played<G>>,
}

/// Why a client goes.
enum Gone {
    Left,
    /// It sent what is no message, or not the one expected.
    Unknown,
    /// The console has no gamepad for it.
    Refused,
    Failed(io::Error),
}

impl From<Errno> for Gone {
    fn from(errno: Errno) -> Self {
        match errno {
            Errno::PIPE | Errno::CONNRESET => Self::Left,
            errno => Self::Failed(errno.into()),
        }
    }
}

pub struct Server<G> {
    listener: OwnedFd,
    /// The gamepads that no client has. The one that left first is taken first.
    free: VecDeque<G>,
    clients: Vec<Client<G>>,
    /// As many again as there are gamepads, so that one too many is told.
    clients_max: usize,
}

impl<G: Gamepad> Server<G> {
    /// Serves the clients of `listener` with `gamepads`, one each at most.
    pub fn new(listener: OwnedFd, gamepads: Vec<G>) -> Self {
        Self {
            listener,
            clients_max: gamepads.len() * 2,
            free: gamepads.into(),
            clients: Vec::new(),
        }
    }

    /// Serves until no client is left for `idle`.
    pub fn run(&mut self, idle: Duration) -> anyhow::Result<()> {
        let mut idle_since = Instant::now();
        loop {
            let now = Instant::now();
            let deadline = if self.clients.is_empty() {
                let deadline = idle_since + idle;
                if now >= deadline {
                    return Ok(());
                }
                Some(deadline)
            } else {
                idle_since = now;
                self.next_change(now)
            };
            self.serve(deadline)?;
        }
    }

    /// When the motors of a gamepad change by themselves.
    fn next_change(&self, now: Instant) -> Option<Instant> {
        self.clients
            .iter()
            .filter_map(|client| client.played.as_ref())
            .filter_map(|played| played.motors.at(now).1)
            .min()
    }

    /// Waits for something to do until `deadline`, and does it.
    fn serve(&mut self, deadline: Option<Instant>) -> anyhow::Result<()> {
        let mut polled = Vec::new();
        for client in &self.clients {
            let mut wanted = PollFlags::IN;
            if client.played.as_ref().is_some_and(|played| played.full) {
                wanted |= PollFlags::OUT;
            }
            polled.push(PollFd::new(&client.socket, wanted));
            if let Some(played) = &client.played {
                polled.push(PollFd::new(&played.gamepad, PollFlags::IN));
            }
        }
        if self.clients.len() < self.clients_max {
            polled.push(PollFd::new(&self.listener, PollFlags::IN));
        }
        let timeout = deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
            .map(Timespec::try_from)
            .transpose()?;
        match poll(&mut polled, timeout.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(errno) => return Err(errno).context("cannot wait for the clients"),
        }
        let mut ready: VecDeque<PollFlags> = polled.iter().map(PollFd::revents).collect();
        let mut next = || ready.pop_front().unwrap_or(PollFlags::empty());

        let mut gone = Vec::new();
        for (index, client) in self.clients.iter_mut().enumerate() {
            let from_client = next();
            let from_gamepad = client.played.as_ref().map(|_| next());
            let served = client
                .take_demands(from_gamepad.is_some_and(|ready| !ready.is_empty()))
                .and_then(|()| {
                    if from_client.contains(PollFlags::OUT)
                        && let Some(played) = &mut client.played
                    {
                        played.full = false;
                    }
                    if from_client.intersects(!PollFlags::OUT) {
                        client.take_request(&mut self.free)?;
                    }
                    client.tell_vibration(Instant::now())
                });
            if let Err(reason) = served {
                gone.push((index, reason));
            }
        }
        for (index, reason) in gone.into_iter().rev() {
            self.leave(index, reason)?;
        }
        if !next().is_empty() {
            self.accept()?;
        }
        Ok(())
    }

    fn accept(&mut self) -> anyhow::Result<()> {
        let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
        match accept_with(&self.listener, flags) {
            Ok(socket) => self.clients.push(Client {
                socket,
                played: None,
            }),
            // The client left meanwhile.
            Err(Errno::AGAIN | Errno::INTR | Errno::CONNABORTED) => {}
            Err(errno) => return Err(errno).context("cannot accept a client"),
        }
        Ok(())
    }

    /// The client at `index` goes, and its gamepad with it. One that the kernel
    /// does not take back ends the program, which takes them all back.
    fn leave(&mut self, index: usize, reason: Gone) -> anyhow::Result<()> {
        let client = self.clients.swap_remove(index);
        match reason {
            Gone::Left => {}
            Gone::Unknown => eprintln!("a client sent an unknown message; closing its connection"),
            Gone::Refused => {
                eprintln!("no gamepad is left for a client");
                // One that left without reading the answer needs none.
                let _ = send(&client.socket, &Reply::Refused.encode(), SEND);
            }
            Gone::Failed(error) => eprintln!("cannot serve a client: {error}"),
        }
        if let Some(mut played) = client.played {
            played
                .gamepad
                .destroy()
                .context("cannot remove a gamepad")?;
            println!("a controller of another device left");
            self.free.push_back(played.gamepad);
        }
        Ok(())
    }
}

const SEND: SendFlags = SendFlags::DONTWAIT.union(SendFlags::NOSIGNAL);

impl<G: Gamepad> Client<G> {
    /// Takes what was asked of the motors, if `ready`.
    fn take_demands(&mut self, ready: bool) -> Result<(), Gone> {
        if let Some(played) = &mut self.played
            && ready
        {
            let now = Instant::now();
            for demand in played.gamepad.demands().map_err(Gone::Failed)? {
                played.motors.demand(demand, now);
            }
        }
        Ok(())
    }

    /// Takes the next message of the client.
    fn take_request(&mut self, free: &mut VecDeque<G>) -> Result<(), Gone> {
        let mut message = [0; MESSAGE_MAX + 1];
        let length = match recv(&self.socket, &mut message[..], RecvFlags::DONTWAIT) {
            Ok((0, _)) => return Err(Gone::Left),
            Ok((length, _)) => length,
            Err(Errno::AGAIN | Errno::INTR) => return Ok(()),
            Err(errno) => return Err(errno.into()),
        };
        match (Request::decode(&message[..length]), &mut self.played) {
            (Some(Request::Connect { kind, labels }), None) => self.connect(kind, labels, free),
            (Some(Request::State(state)), Some(played)) => {
                played.gamepad.set_state(&state).map_err(Gone::Failed)
            }
            _ => Err(Gone::Unknown),
        }
    }

    fn connect(&mut self, kind: Kind, labels: Labels, free: &mut VecDeque<G>) -> Result<(), Gone> {
        let mut gamepad = free.pop_front().ok_or(Gone::Refused)?;
        let input = match gamepad.create(kind, labels) {
            Ok(input) => input,
            Err(error) => {
                eprintln!("the kernel refused a gamepad: {error}");
                free.push_back(gamepad);
                return Err(Gone::Refused);
            }
        };
        println!("input{input} is a controller of another device: {kind:?}, {labels:?}");
        self.played = Some(Played {
            gamepad,
            motors: Motors::default(),
            told: Vibration::default(),
            full: false,
        });
        send(&self.socket, &Reply::Connected { input }.encode(), SEND)?;
        Ok(())
    }

    /// Tells the client what its motors do, if that changed and it has room for
    /// it: it is only ever told the present.
    fn tell_vibration(&mut self, now: Instant) -> Result<(), Gone> {
        let Some(played) = &mut self.played else {
            return Ok(());
        };
        let (vibration, _) = played.motors.at(now);
        if vibration == played.told || played.full {
            return Ok(());
        }
        match send(&self.socket, &Reply::Vibration(vibration).encode(), SEND) {
            Ok(_) => played.told = vibration,
            Err(Errno::AGAIN) => played.full = true,
            Err(errno) => return Err(errno.into()),
        }
        Ok(())
    }
}

/// The program between its clients, which are real ones, and gamepads that
/// remember what they were told. `tests/uinput.rs` has those of the kernel.
#[cfg(test)]
mod tests {
    use std::os::fd::BorrowedFd;
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread::{self, JoinHandle};

    use hearth_remote_pad::{Button, Controller, Error};
    use rustix::net::{
        AddressFamily, SocketAddrUnix, SocketType, bind, connect, listen, socket_with,
    };
    use rustix::pipe::pipe;

    use super::*;
    use crate::motors::Effect;

    const SHORT: Duration = Duration::from_millis(50);
    const TIMEOUT: Duration = Duration::from_secs(10);

    #[derive(Debug, PartialEq)]
    enum Told {
        Created(Kind, Labels),
        State(State),
        Destroyed,
    }

    /// A gamepad whose motors a test drives: each byte in its pipe is a demand.
    struct Recorder {
        told: Sender<Told>,
        ready: OwnedFd,
        demands: Receiver<Demand>,
    }

    struct Reader {
        told: Receiver<Told>,
        wake: OwnedFd,
        demands: Sender<Demand>,
    }

    fn recorder() -> anyhow::Result<(Recorder, Reader)> {
        let (told, heard) = channel();
        let (asked, demands) = channel();
        let (ready, wake) = pipe()?;
        Ok((
            Recorder {
                told,
                ready,
                demands,
            },
            Reader {
                told: heard,
                wake,
                demands: asked,
            },
        ))
    }

    impl Recorder {
        fn tell(&self, told: Told) -> io::Result<()> {
            self.told.send(told).map_err(io::Error::other)
        }
    }

    impl Reader {
        fn next(&self) -> anyhow::Result<Told> {
            Ok(self.told.recv_timeout(TIMEOUT)?)
        }

        fn ask(&self, demand: Demand) -> anyhow::Result<()> {
            self.demands.send(demand)?;
            rustix::io::write(&self.wake, &[0])?;
            Ok(())
        }
    }

    impl AsFd for Recorder {
        fn as_fd(&self) -> BorrowedFd<'_> {
            self.ready.as_fd()
        }
    }

    impl Gamepad for Recorder {
        fn create(&mut self, kind: Kind, labels: Labels) -> io::Result<u32> {
            self.tell(Told::Created(kind, labels))?;
            Ok(7)
        }

        fn set_state(&mut self, state: &State) -> io::Result<()> {
            self.tell(Told::State(*state))
        }

        fn demands(&mut self) -> io::Result<Vec<Demand>> {
            rustix::io::read(&self.ready, &mut [0; 1][..])?;
            Ok(self.demands.try_iter().collect())
        }

        fn destroy(&mut self) -> io::Result<()> {
            self.tell(Told::Destroyed)
        }
    }

    struct Running {
        directory: tempfile::TempDir,
        server: JoinHandle<anyhow::Result<()>>,
    }

    impl Running {
        fn start(gamepads: Vec<Recorder>) -> anyhow::Result<Self> {
            let directory = tempfile::tempdir()?;
            let listener = seqpacket()?;
            bind(
                &listener,
                &SocketAddrUnix::new(directory.path().join("socket"))?,
            )?;
            listen(&listener, 8)?;
            let server = thread::spawn(move || Server::new(listener, gamepads).run(SHORT));
            Ok(Self { directory, server })
        }

        fn socket(&self) -> PathBuf {
            self.directory.path().join("socket")
        }

        fn connect(&self) -> Result<Controller, Error> {
            Controller::connect_to(&self.socket(), Kind::Guest, Labels::Xbox)
        }

        /// The program ends by itself, without an error.
        fn end(self) -> anyhow::Result<()> {
            self.server
                .join()
                .map_err(|_| anyhow::anyhow!("the server panicked"))?
        }
    }

    fn seqpacket() -> rustix::io::Result<OwnedFd> {
        let flags = SocketFlags::CLOEXEC;
        socket_with(AddressFamily::UNIX, SocketType::SEQPACKET, flags, None)
    }

    #[test]
    fn every_state_reaches_the_gamepad_which_goes_with_its_client() -> anyhow::Result<()> {
        let (gamepad, reader) = recorder()?;
        let running = Running::start(vec![gamepad])?;
        let controller = running.connect()?;
        assert!(controller.device().ends_with("input7"));
        let pressed = State {
            buttons: [Button::South].into_iter().collect(),
            ..State::default()
        };
        // At once: the press is not lost to the release.
        controller.set_state(pressed)?;
        controller.set_state(State::default())?;
        drop(controller);
        assert_eq!(reader.next()?, Told::Created(Kind::Guest, Labels::Xbox));
        assert_eq!(reader.next()?, Told::State(pressed));
        assert_eq!(reader.next()?, Told::State(State::default()));
        assert_eq!(reader.next()?, Told::Destroyed);
        running.end()
    }

    #[test]
    fn a_message_out_of_place_ends_the_connection() -> anyhow::Result<()> {
        let hello = Request::Connect {
            kind: Kind::Remote,
            labels: Labels::Xbox,
        }
        .encode();
        let state = Request::State(State::default()).encode();
        let too_long = vec![2; 4096];
        let (gamepad, reader) = recorder()?;
        let running = Running::start(vec![gamepad])?;
        for messages in [
            vec![&state],
            vec![&too_long],
            vec![&hello, &hello],
            vec![&hello, &too_long],
        ] {
            let client = seqpacket()?;
            connect(&client, &SocketAddrUnix::new(running.socket())?)?;
            for message in &messages {
                send(&client, message, SendFlags::NOSIGNAL)?;
            }
            let mut reply = [0; MESSAGE_MAX];
            if messages[0] == &hello {
                assert!(recv(&client, &mut reply[..], RecvFlags::empty())?.0 > 0);
                assert!(matches!(reader.next()?, Told::Created(..)));
                assert_eq!(reader.next()?, Told::Destroyed);
            }
            assert_eq!(recv(&client, &mut reply[..], RecvFlags::empty())?.0, 0);
        }
        assert!(reader.told.try_recv().is_err());
        running.end()
    }

    #[test]
    fn one_client_too_many_is_told_and_the_next_has_the_free_gamepad() -> anyhow::Result<()> {
        let (gamepad, reader) = recorder()?;
        let running = Running::start(vec![gamepad])?;
        let first = running.connect()?;
        assert!(matches!(running.connect(), Err(Error::Refused)));
        first.set_state(State::default())?;
        drop(first);
        while reader.next()? != Told::Destroyed {}
        let second = running.connect()?;
        assert!(matches!(reader.next()?, Told::Created(..)));
        drop(second);
        running.end()
    }

    #[test]
    fn a_client_that_does_not_read_is_told_the_last_vibration() -> anyhow::Result<()> {
        let (gamepad, reader) = recorder()?;
        let running = Running::start(vec![gamepad])?;
        let controller = running.connect()?;
        let effect = |strong| Effect {
            vibration: Vibration { strong, weak: 0 },
            delay: Duration::ZERO,
            length: None,
        };
        reader.ask(Demand::Upload(0, effect(1)))?;
        reader.ask(Demand::Play(0, 1))?;
        // More than any socket holds.
        let last = 5000;
        for strong in 2..=last {
            reader.ask(Demand::Upload(0, effect(strong)))?;
        }
        // The gamepad still follows it meanwhile.
        controller.set_state(State::default())?;
        assert!(matches!(reader.next()?, Told::Created(..)));
        assert_eq!(reader.next()?, Told::State(State::default()));

        let deadline = Instant::now() + TIMEOUT;
        let mut told = None;
        while told.is_none_or(|told: Vibration| told.strong != last) {
            anyhow::ensure!(Instant::now() < deadline, "last told of {told:?}");
            told = controller.vibration()?.or(told);
        }
        drop(controller);
        running.end()
    }
}
