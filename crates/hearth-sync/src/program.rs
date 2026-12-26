//! The end of the program: it runs the node of the console, whose store and services are
//! those of the shell.

pub(crate) mod store;

use std::io;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use hearth_peer::{Event, KeyError, Node, NodeSettings, TransportError};
use tokio::sync::mpsc;

use crate::frame::{End, Frame, FrameError, Kind};
use crate::link::{Outbox, read_within};
use crate::message::{Answered, Asked, Command, Start, Started};
use store::Remote;

/// How long the shell takes at most to say how to start. It does so as it connects.
const STARTING: Duration = Duration::from_secs(10);

/// How long the node takes at most to leave the network.
const LEAVING: Duration = Duration::from_secs(3);

/// Threads for the calls of the store and the files. The calls under way are as many at
/// most, and nearly all of them only wait for the shell.
const BLOCKING_THREADS: usize = 48;

/// Why the program ends before the shell leaves.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the link with the shell is over")]
    Link(#[from] FrameError),
    #[error(transparent)]
    Key(#[from] KeyError),
    #[error(transparent)]
    Network(#[from] TransportError),
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// What the shell tells the node.
enum Told {
    Command(Command),
    Request(u64, Asked),
}

/// Runs the node on `link` until the shell leaves.
pub fn serve(link: UnixStream) -> Result<(), Error> {
    let first = read_within(&link, End::Program, Some(STARTING))?;
    if first.kind != Kind::Start {
        return Err(FrameError::OutOfTurn.into());
    }
    link.set_read_timeout(None)?;
    let start: Start = first.said().map_err(FrameError::from)?;
    let settings = start.settings()?;

    let outbox = Outbox::open(link.try_clone()?)?;
    let remote = Arc::new(Remote::new(outbox.clone()));
    let (sender, told) = mpsc::unbounded_channel();
    let reader = thread::Builder::new().name("sync-link".to_owned()).spawn({
        let remote = Arc::clone(&remote);
        move || {
            let end = read(&link, &remote, &sender);
            // Whoever waits for the shell stops waiting, and the node is told by the end of
            // the channel.
            remote.end();
            end
        }
    })?;

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(BLOCKING_THREADS)
        .enable_all()
        .build()?;
    let result = runtime.block_on(run(settings, &remote, &outbox, told));
    runtime.shutdown_timeout(LEAVING);
    result?;
    // The node only stops once the reader has.
    match reader.join() {
        Ok(Ok(()) | Err(FrameError::Ended)) => Ok(()),
        Ok(Err(error)) => Err(error.into()),
        Err(_) => Err(io::Error::other("the thread that reads the link failed").into()),
    }
}

/// Reads what the shell says until it leaves.
fn read(
    link: &UnixStream,
    remote: &Remote,
    told: &mpsc::UnboundedSender<Told>,
) -> Result<(), FrameError> {
    loop {
        let frame = Frame::read(link, End::Program)?;
        let next = match frame.kind {
            Kind::Reply => {
                remote.answered(frame)?;
                continue;
            }
            Kind::Command => Told::Command(frame.said()?),
            Kind::Request => Told::Request(frame.id, frame.said()?),
            _ => return Err(FrameError::OutOfTurn),
        };
        if told.send(next).is_err() {
            return Ok(());
        }
    }
}

async fn run(
    settings: NodeSettings,
    remote: &Arc<Remote>,
    outbox: &Outbox,
    mut told: mpsc::UnboundedReceiver<Told>,
) -> Result<(), Error> {
    let started = Node::start(settings, Arc::clone(remote) as _, Arc::clone(remote) as _).await;
    let (node, mut events) = match started {
        Ok(started) => started,
        Err(error) => {
            say(
                outbox,
                Kind::Started,
                0,
                &Started::Failed(error.to_string()),
            );
            // The shell reads why, and leaves.
            let _ =
                tokio::time::timeout(LEAVING, async { while told.recv().await.is_some() {} }).await;
            return Err(error.into());
        }
    };
    say(outbox, Kind::Started, 0, &Started::Port(node.port()));
    loop {
        tokio::select! {
            next = told.recv() => match next {
                Some(Told::Command(command)) => obey(&node, command),
                Some(Told::Request(id, asked)) => {
                    let (node, outbox) = (node.clone(), outbox.clone());
                    tokio::spawn(async move {
                        let answer = node.request(&asked.device, asked.request).await;
                        answer_request(&outbox, id, &answer.into());
                    });
                }
                None => break,
            },
            Some(event) = events.recv() => tell(outbox, &event),
        }
    }
    if tokio::time::timeout(LEAVING, node.stop()).await.is_err() {
        tracing::warn!("the node is slow to leave the network");
    }
    Ok(())
}

fn obey(node: &Node, command: Command) {
    match command {
        Command::DevicesChanged => node.devices_changed(),
        Command::SetFriends(friends) => node.set_friends(friends),
        Command::Changed => node.changed(),
        Command::OpenPairing => node.open_pairing(),
        Command::ClosePairing => node.close_pairing(),
        Command::Pair(with) => node.pair(with),
        Command::PairAt(address) => node.pair_at(address),
        Command::AnswerPairing(digits_are_the_same) => node.answer_pairing(digits_are_the_same),
        Command::Fetch(game) => node.fetch(game),
        Command::StopFetching { game, forget } => node.stop_fetching(&game, forget),
        Command::HoldGames(held) => node.hold_games(held),
    }
}

fn tell(outbox: &Outbox, event: &Event) {
    say(outbox, Kind::Event, 0, event);
}

fn answer_request(outbox: &Outbox, id: u64, answered: &Answered) {
    match Frame::new(Kind::Answer, id, answered) {
        Ok(frame) => outbox.send(frame),
        Err(_) => say(outbox, Kind::Answer, id, &Answered::Misunderstood),
    }
}

fn say(outbox: &Outbox, kind: Kind, id: u64, said: &impl serde::Serialize) {
    match Frame::new(kind, id, said) {
        Ok(frame) => outbox.send(frame),
        Err(error) => tracing::warn!(%error, ?kind, "the shell cannot be told"),
    }
}
