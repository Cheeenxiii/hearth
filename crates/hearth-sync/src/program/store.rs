//! The store and the services of the shell, as the node of the program calls them.

use std::fs::File;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use hearth_peer::{
    CoverSize, GameKey, GameList, Item, Layout, Marks, Offer, Overview, Player, PublicKey,
    Reception, SaveHead, SaveKey, SaveOffer, Services, Statements, Store, StoreError, StoreResult,
    Wanted,
};
use hearth_save::Digest;
use serde::Serialize;

use crate::frame::{Frame, FrameError, Kind};
use crate::link::{ASKS_AT_ONCE, CALLS_AT_ONCE, Held, Load, Outbox, Pending};
use crate::message::{ASK_TIME, Ask, Call, Reply};

pub(crate) struct Remote {
    outbox: Outbox,
    pending: Pending<Waiter>,
    load: Arc<Load>,
}

/// Who waits for a reply, and the room that its question takes until then.
struct Waiter {
    reply: mpsc::SyncSender<Frame>,
    _held: Held,
}

/// Why a question has no reply.
#[derive(Debug, thiserror::Error)]
enum Unanswered {
    #[error("the shell is gone")]
    Gone,
    #[error("the shell did not answer in time")]
    TooLate,
    #[error(transparent)]
    Frame(#[from] FrameError),
}

impl From<Unanswered> for StoreError {
    fn from(error: Unanswered) -> Self {
        Self::Other(error.to_string())
    }
}

impl Remote {
    pub(crate) fn new(outbox: Outbox) -> Self {
        Self {
            outbox,
            pending: Pending::new(CALLS_AT_ONCE + ASKS_AT_ONCE),
            load: Arc::default(),
        }
    }

    /// Gives a reply to whoever waits for it.
    pub(crate) fn answered(&self, reply: Frame) -> Result<(), FrameError> {
        let waiter = self.pending.take(reply.id).ok_or(FrameError::OutOfTurn)?;
        // Refused by a call that was given up.
        let _ = waiter.reply.try_send(reply);
        Ok(())
    }

    /// The shell is gone: nobody waits for it any more.
    pub(crate) fn end(&self) {
        self.pending.end();
        self.load.end();
    }

    fn question(
        &self,
        kind: Kind,
        said: &impl Serialize,
        bytes: Vec<u8>,
        limit: Option<Duration>,
    ) -> Result<Frame, Unanswered> {
        let mut frame = Frame::new(kind, 0, said)?.with_bytes(bytes)?;
        let held = self.load.wait(&frame).ok_or(Unanswered::Gone)?;
        let (sender, reply) = mpsc::sync_channel(1);
        let waiter = Waiter {
            reply: sender,
            _held: held,
        };
        frame.id = self.pending.add(waiter).ok_or(Unanswered::Gone)?;
        self.outbox.send(frame);
        match limit {
            Some(limit) => reply.recv_timeout(limit).map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => Unanswered::TooLate,
                mpsc::RecvTimeoutError::Disconnected => Unanswered::Gone,
            }),
            None => reply.recv().map_err(|_| Unanswered::Gone),
        }
    }

    fn call(&self, call: &Call, bytes: Vec<u8>) -> StoreResult<(Reply, Frame)> {
        let frame = self.question(Kind::Call, call, bytes, call.time_limit())?;
        match frame.said() {
            Ok(Reply::Failed(fault)) => Err(fault.into()),
            Ok(reply) => Ok((reply, frame)),
            Err(error) => Err(StoreError::Other(error.to_string())),
        }
    }

    /// Calls, and takes what `expected` finds in the reply.
    fn get<T>(&self, call: &Call, expected: impl FnOnce(Reply) -> Option<T>) -> StoreResult<T> {
        let (reply, _) = self.call(call, Vec::new())?;
        expected(reply).ok_or_else(misplaced)
    }

    fn done(&self, call: &Call) -> StoreResult<()> {
        self.get(call, |reply| (reply == Reply::Done).then_some(()))
    }

    fn file(&self, call: &Call) -> StoreResult<File> {
        let (_, frame) = self.call(call, Vec::new())?;
        frame.file.map(File::from).ok_or_else(misplaced)
    }
}

fn misplaced() -> StoreError {
    StoreError::Other("the shell answered something else".to_owned())
}

/// The value of one kind of reply.
macro_rules! get {
    ($remote:expr, $call:expr, $kind:ident) => {
        $remote.get(&$call, |reply| match reply {
            Reply::$kind(value) => Some(value),
            _ => None,
        })
    };
}

impl Store for Remote {
    fn overview(&self) -> StoreResult<Overview> {
        get!(self, Call::Overview, Overview)
    }

    fn devices(&self) -> StoreResult<Statements> {
        get!(self, Call::Devices, Devices)
    }

    fn learn_devices(&self, statements: Statements) -> StoreResult<()> {
        self.done(&Call::LearnDevices(statements))
    }

    fn players(&self) -> StoreResult<Vec<Player>> {
        get!(self, Call::Players, Players)
    }

    fn learn_players(&self, players: Vec<Player>) -> StoreResult<()> {
        self.done(&Call::LearnPlayers(players))
    }

    fn marks(&self) -> StoreResult<Vec<Marks>> {
        get!(self, Call::Marks, Marks)
    }

    fn learn_marks(&self, marks: Vec<Marks>) -> StoreResult<()> {
        self.done(&Call::LearnMarks(marks))
    }

    fn layouts(&self) -> StoreResult<Vec<Layout>> {
        get!(self, Call::Layouts, Layouts)
    }

    fn learn_layouts(&self, layouts: Vec<Layout>) -> StoreResult<()> {
        self.done(&Call::LearnLayouts(layouts))
    }

    fn saves(&self) -> StoreResult<Vec<SaveHead>> {
        get!(self, Call::Saves, Saves)
    }

    fn lacking(&self, heads: Vec<SaveHead>) -> StoreResult<Vec<SaveKey>> {
        get!(self, Call::Lacking(heads), Lacking)
    }

    fn earlier_saves(&self, of: &SaveKey) -> StoreResult<Vec<SaveOffer>> {
        get!(self, Call::EarlierSaves(of.clone()), EarlierSaves)
    }

    fn games(&self, device: &PublicKey) -> StoreResult<Option<GameList>> {
        get!(self, Call::Games(*device), Games)
    }

    fn learn_games(&self, device: &PublicKey, list: GameList) -> StoreResult<()> {
        let device = *device;
        self.done(&Call::LearnGames { device, list })
    }

    fn lacking_covers(&self, device: &PublicKey) -> StoreResult<Vec<GameKey>> {
        get!(self, Call::LackingCovers(*device), LackingCovers)
    }

    fn cover(&self, game: &GameKey, size: CoverSize) -> StoreResult<Option<Vec<u8>>> {
        let game = game.clone();
        match self.call(&Call::Cover { game, size }, Vec::new())? {
            (Reply::Cover(is_there), frame) => Ok(is_there.then_some(frame.bytes)),
            _ => Err(misplaced()),
        }
    }

    fn learn_cover(&self, game: &GameKey, size: CoverSize, image: Vec<u8>) -> StoreResult<()> {
        let game = game.clone();
        match self.call(&Call::LearnCover { game, size }, image)? {
            (Reply::Done, _) => Ok(()),
            _ => Err(misplaced()),
        }
    }

    fn wanted(&self) -> StoreResult<Vec<Wanted>> {
        get!(self, Call::Wanted, Wanted)
    }

    fn learn_wanted(&self, wanted: Vec<Wanted>) -> StoreResult<()> {
        self.done(&Call::LearnWanted(wanted))
    }

    fn offer(&self, item: &Item) -> StoreResult<Option<Offer>> {
        get!(self, Call::Offer(item.clone()), Offer)
    }

    fn source(&self, item: &Item, digest: &Digest) -> StoreResult<File> {
        self.file(&Call::Source {
            item: item.clone(),
            digest: *digest,
        })
    }

    fn receive(&self, from: &PublicKey, offer: Offer) -> StoreResult<Reception> {
        get!(
            self,
            {
                let offer = Box::new(offer);
                Call::Receive { from: *from, offer }
            },
            Reception
        )
    }

    fn sink(&self, item: &Item, digest: &Digest) -> StoreResult<File> {
        self.file(&Call::Sink {
            item: item.clone(),
            digest: *digest,
        })
    }

    fn received(&self, item: &Item, digest: &Digest) -> StoreResult<()> {
        self.done(&Call::Received {
            item: item.clone(),
            digest: *digest,
        })
    }

    fn commit(&self, item: &Item) -> StoreResult<()> {
        self.done(&Call::Commit(item.clone()))
    }

    fn abandon(&self, item: &Item) -> StoreResult<()> {
        self.done(&Call::Abandon(item.clone()))
    }

    fn take_game(&self, from: &PublicKey, game: &GameKey) -> StoreResult<bool> {
        let game = game.clone();
        get!(self, Call::TakeGame { from: *from, game }, Is)
    }

    fn keeps_game(&self, game: &GameKey) -> StoreResult<bool> {
        get!(self, Call::KeepsGame(game.clone()), Is)
    }

    fn remove_game(&self, game: &GameKey) -> StoreResult<bool> {
        get!(self, Call::RemoveGame(game.clone()), Is)
    }
}

impl Services for Remote {
    fn answer(&self, from: &PublicKey, service: &str, body: &str) -> Option<String> {
        let ask = Ask {
            from: *from,
            service: service.to_owned(),
            body: body.to_owned(),
        };
        match self.question(Kind::Ask, &ask, Vec::new(), Some(ASK_TIME)) {
            Ok(frame) => match frame.said() {
                Ok(Reply::Told(told)) => told,
                _ => None,
            },
            Err(error) => {
                tracing::warn!(%error, "a request of another device has no answer");
                None
            }
        }
    }
}
