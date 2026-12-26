//! Carries what the list of transfers asks: each transfer that has its turn is
//! brought by its origin on a thread of its own, and the library keeps the list
//! ([ADR 0051](../../../docs/adr/0051-one-place-to-add-games-and-apps.md)).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use hearth_library::{
    Carrier, Game, Hold, Interrupt, Library, Transfer, TransferFailure, TransferId,
    TransferProgress,
};
use tracing::{error, warn};

use crate::importer::Report;
use crate::io_priority;
use crate::state::{Input, TransferEvent, TransferRun, TransferStep, TransferStopped};
use crate::throttle::{PROGRESS_INTERVAL, Throttle};

/// Between two writes of how far a transfer is: what a power cut may lose.
const RECORD_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub enum Command {
    /// Starts a transfer, or goes on with it.
    Start(TransferId, TransferRun),
    /// Interrupts it; its partial files stay.
    Interrupt(TransferId),
    /// Writes down what carries it and what holds it back.
    Record {
        id: TransferId,
        carrier: Carrier,
        hold: Option<Hold>,
    },
    /// Interrupts it, deletes its partial files and forgets it.
    Remove(TransferId),
}

/// Where transfers come from.
pub trait Origin: Send + Sync + 'static {
    /// Brings what `transfer` asks for into the library, from where it stopped if
    /// it can, and tells how far it is. Returns the game, also when an earlier run
    /// brought it already and was cut before it could tell, or else why it stopped,
    /// which does not count once it is interrupted.
    ///
    /// After [`TransferStopped::OriginGone`] or a drive that it needs, whoever
    /// follows the origin reports [`Input::TransferOriginBack`] once it is there.
    fn bring(
        &self,
        transfer: &Transfer,
        interrupt: &Interrupt,
        tell: &dyn Fn(TransferStep),
    ) -> Result<Game, TransferStopped>;

    /// Deletes the partial files of a transfer that no longer runs, if it has any.
    fn discard(&self, transfer: &Transfer);
}

struct Run {
    interrupt: Arc<Interrupt>,
    thread: JoinHandle<()>,
}

impl Run {
    /// Waits until nothing brings the transfer any more.
    fn end(self) {
        self.interrupt.stop();
        if self.thread.join().is_err() {
            error!("an origin panicked");
        }
    }
}

pub struct Transfers<O, R, A> {
    library: Arc<Library>,
    origin: Arc<O>,
    /// The last run of each transfer, ended or not.
    runs: HashMap<TransferId, Run>,
    report: R,
    /// Keeps the console awake until what it returns is dropped.
    stay_awake: A,
}

impl<O, R, A, H> Transfers<O, R, A>
where
    O: Origin,
    R: Fn(Input) + Clone + Send + 'static,
    A: Fn() -> H + Clone + Send + 'static,
{
    pub fn new(library: Arc<Library>, origin: O, report: R, stay_awake: A) -> Self {
        Self {
            library,
            origin: Arc::new(origin),
            runs: HashMap::new(),
            report,
            stay_awake,
        }
    }

    /// Reports the transfers that the library kept, and serves commands until the
    /// channel closes.
    pub async fn serve(mut self, commands: async_channel::Receiver<Command>) {
        let library = Arc::clone(&self.library);
        match blocking::unblock(move || kept(&library)).await {
            Ok(kept) => (self.report)(Input::Transfers(kept)),
            Err(error) => error!(%error, "cannot read the transfers"),
        }
        while let Ok(command) = commands.recv().await {
            self.execute(command).await;
        }
    }

    async fn execute(&mut self, command: Command) {
        match command {
            Command::Start(id, run) => self.start(id, run),
            Command::Interrupt(id) => {
                if let Some(run) = self.runs.get(&id) {
                    run.interrupt.stop();
                }
            }
            Command::Record { id, carrier, hold } => {
                let library = Arc::clone(&self.library);
                let recorded =
                    blocking::unblock(move || library.record_transfer(id, carrier, hold)).await;
                if let Err(error) = recorded {
                    error!(%error, "cannot record a transfer");
                }
            }
            Command::Remove(id) => self.remove(id),
        }
    }

    fn start(&mut self, id: TransferId, run: TransferRun) {
        let interrupt = Arc::new(Interrupt::new());
        let before = self.runs.remove(&id);
        let spawned = thread::Builder::new().name("transfer".into()).spawn({
            let library = Arc::clone(&self.library);
            let origin = Arc::clone(&self.origin);
            let interrupt = Arc::clone(&interrupt);
            let report = self.report.clone();
            let stay_awake = self.stay_awake.clone();
            move || {
                // It may still write how far it went.
                if let Some(before) = before {
                    before.end();
                }
                if let Err(error) = io_priority::set_idle() {
                    warn!(%error, "a transfer runs at the normal I/O priority");
                }
                let event = match bring(&library, &*origin, id, &interrupt, &stay_awake, &|step| {
                    report(Input::Transfer(id, run, TransferEvent::Step(step)));
                }) {
                    Ok(game) => {
                        report(Input::Import(Report::Imported(game)));
                        TransferEvent::Done
                    }
                    Err(stopped) => TransferEvent::Stopped(stopped),
                };
                report(Input::Transfer(id, run, event));
            }
        });
        match spawned {
            Ok(thread) => {
                self.runs.insert(id, Run { interrupt, thread });
            }
            Err(error) => {
                error!(%error, "cannot start a transfer");
                let failure = TransferStopped::Failed(TransferFailure::CannotPrepare);
                (self.report)(Input::Transfer(id, run, TransferEvent::Stopped(failure)));
            }
        }
    }

    fn remove(&mut self, id: TransferId) {
        let run = self.runs.remove(&id);
        if let Some(run) = &run {
            run.interrupt.stop();
        }
        let (library, origin) = (Arc::clone(&self.library), Arc::clone(&self.origin));
        blocking::unblock(move || {
            if let Some(run) = run {
                run.end();
            }
            let removed = library.transfer(id).and_then(|transfer| {
                if let Some(transfer) = transfer {
                    origin.discard(&transfer);
                }
                library.remove_transfer(id)
            });
            if let Err(error) = removed {
                error!(%error, "cannot remove a transfer");
            }
        })
        .detach();
    }
}

/// The transfers that the library kept, those that a power cut stopped included.
fn kept(library: &Library) -> hearth_library::Result<Vec<Transfer>> {
    let mut kept = library.transfers()?;
    for transfer in &mut kept {
        if !transfer.resumable && transfer.progress.received > 0 {
            transfer.progress = transfer.progress.from_the_start();
            library.record_progress(transfer.id, transfer.progress)?;
        }
    }
    Ok(kept)
}

/// Has `origin` bring a transfer, tells how far it is and writes it down.
fn bring<H>(
    library: &Library,
    origin: &impl Origin,
    id: TransferId,
    interrupt: &Interrupt,
    stay_awake: &impl Fn() -> H,
    tell: &dyn Fn(TransferStep),
) -> Result<Game, TransferStopped> {
    let cannot_prepare = TransferStopped::Failed(TransferFailure::CannotPrepare);
    let transfer = library
        .transfer(id)
        .map_err(|error| error!(%error, "cannot read a transfer"))
        .and_then(|transfer| {
            transfer.ok_or_else(|| error!("a transfer that is not in the library cannot start"))
        })
        .map_err(|()| cannot_prepare)?;
    let record = |progress| {
        if let Err(error) = library.record_progress(id, progress) {
            error!(%error, "cannot record how far a transfer is");
        }
    };
    let awake = Cell::new((transfer.carrier == Carrier::Drive).then(stay_awake));
    let shown = RefCell::new(Throttle::new(PROGRESS_INTERVAL));
    let recorded = RefCell::new(Throttle::new(RECORD_INTERVAL));
    let unrecorded = Cell::new(None::<TransferProgress>);
    let last = Cell::new(transfer.progress);
    let brought = origin.bring(&transfer, interrupt, &|step| {
        match step {
            TransferStep::Progress(progress) => {
                unrecorded.set(Some(progress));
                last.set(progress);
                if recorded.borrow_mut().ready() {
                    unrecorded.take().map(record);
                }
                if !shown.borrow_mut().ready() {
                    return;
                }
            }
            // The drive is no longer read.
            TransferStep::Installing => drop(awake.take()),
        }
        tell(step);
    });
    if brought.is_ok() {
        // The room it took is no longer kept for it.
        record(TransferProgress {
            to_write: 0,
            ..last.get()
        });
    } else if transfer.resumable {
        unrecorded.take().map(record);
    } else {
        record(last.get().from_the_start());
    }
    brought
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::{Duration, SystemTime};

    use async_io::block_on;
    use hearth_games::{GameId, SystemId};
    use hearth_library::{DISC_READER, Need, Place, TransferRequest};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const LIMIT: Duration = Duration::from_secs(10);
    const HALF: TransferProgress = TransferProgress {
        received: 5,
        to_write: 5,
    };

    const MOST: TransferProgress = TransferProgress {
        received: 9,
        to_write: 1,
    };

    /// Tells half of a transfer and more, then waits for the test to say how it ends.
    struct Script {
        ends: Mutex<Receiver<TransferStopped>>,
        discarded: Sender<TransferId>,
    }

    impl Origin for Script {
        fn bring(
            &self,
            _: &Transfer,
            interrupt: &Interrupt,
            tell: &dyn Fn(TransferStep),
        ) -> Result<Game, TransferStopped> {
            tell(TransferStep::Progress(HALF));
            // Too soon after to be shown.
            tell(TransferStep::Progress(MOST));
            let ends = self.ends.lock().unwrap_or_else(|held| held.into_inner());
            loop {
                match ends.recv_timeout(Duration::from_millis(5)) {
                    Ok(end) => return Err(end),
                    Err(_) if interrupt.get().is_some() => {
                        return Err(TransferStopped::OriginGone);
                    }
                    Err(_) => {}
                }
            }
        }

        fn discard(&self, transfer: &Transfer) {
            // The test may have ended.
            let _ = self.discarded.send(transfer.id);
        }
    }

    #[test]
    fn a_transfer_is_brought_interrupted_and_removed() -> TestResult {
        let dir = tempfile::tempdir()?;
        let library = Arc::new(Library::open(
            &dir.path().join("library"),
            &dir.path().join("catalog"),
            Path::new(DISC_READER),
        )?);
        let mut transfer = library
            .add_transfer(
                &TransferRequest {
                    title: "A game".to_owned(),
                    cover: None,
                    origin: "A drive".to_owned(),
                    subject: String::new(),
                    carrier: Carrier::Drive,
                    resumable: true,
                    place: Place::Console,
                    size: 10,
                    room: 10,
                },
                &[],
            )?
            .ok_or("no room")?;
        let id = transfer.id;
        let (end, ends) = mpsc::channel();
        let (discarded, discards) = mpsc::channel();
        let (sender, reports) = mpsc::channel();
        let origin = Script {
            ends: Mutex::new(ends),
            discarded,
        };
        let report = move |input| {
            // The test may have ended.
            let _ = sender.send(input);
        };
        let mut transfers = Transfers::new(Arc::clone(&library), origin, report, || ());
        let mut execute = |command| block_on(transfers.execute(command));
        let told = |run, event| Input::Transfer(id, run, event);
        let begun = TransferEvent::Step(TransferStep::Progress(HALF));
        let more = TransferEvent::Step(TransferStep::Progress(MOST));
        // How far it is is told now and then: the second time may be too soon.
        let next = |run| loop {
            match reports.recv_timeout(LIMIT) {
                Ok(input) if input == told(run, more) => {}
                input => return input,
            }
        };
        let first = TransferRun::FIRST;
        let second = first.next();

        execute(Command::Start(id, first));
        assert_eq!(next(first)?, told(first, begun));
        execute(Command::Interrupt(id));
        execute(Command::Start(id, second));
        let gone = TransferEvent::Stopped(TransferStopped::OriginGone);
        assert_eq!(next(first)?, told(first, gone));
        assert_eq!(next(second)?, told(second, begun));
        let needs = TransferStopped::Needs(Need::Drive);
        end.send(needs)?;
        assert_eq!(next(second)?, told(second, TransferEvent::Stopped(needs)));

        let hold = Some(Hold::Needs(Need::Drive));
        execute(Command::Record {
            id,
            carrier: Carrier::Drive,
            hold,
        });
        transfer.progress = MOST;
        transfer.hold = hold;
        assert_eq!(library.transfers()?, [transfer]);

        execute(Command::Remove(id));
        assert_eq!(discards.recv_timeout(LIMIT)?, id);
        for _ in 0..1000 {
            if library.transfers()?.is_empty() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Err("the transfer is still in the library".into())
    }

    /// Brings a game, and last tells that a part is still to write.
    struct Ready(Game);

    impl Origin for Ready {
        fn bring(
            &self,
            _: &Transfer,
            _: &Interrupt,
            tell: &dyn Fn(TransferStep),
        ) -> Result<Game, TransferStopped> {
            tell(TransferStep::Progress(MOST));
            Ok(self.0.clone())
        }

        fn discard(&self, _: &Transfer) {}
    }

    #[test]
    fn a_transfer_that_is_brought_keeps_no_room() -> TestResult {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            &dir.path().join("library"),
            &dir.path().join("catalog"),
            Path::new(DISC_READER),
        )?;
        let request = TransferRequest {
            title: "A game".to_owned(),
            cover: None,
            origin: "A drive".to_owned(),
            subject: String::new(),
            carrier: Carrier::Drive,
            resumable: false,
            place: Place::Console,
            size: 10,
            room: 10,
        };
        let id = library.add_transfer(&request, &[])?.ok_or("no room")?.id;
        let game = Game {
            id: GameId::of_recipe("example"),
            system: SystemId::Native,
            title: request.title,
            place: request.place,
            files: None,
            installed: false,
            program: None,
            cover: None,
            size: request.size,
            added: SystemTime::UNIX_EPOCH,
            slow: false,
        };
        let interrupt = Interrupt::new();
        let brought = bring(
            &library,
            &Ready(game.clone()),
            id,
            &interrupt,
            &|| (),
            &|_| {},
        );
        assert_eq!(brought, Ok(game));
        let transfer = library.transfer(id)?.ok_or("no transfer")?;
        assert_eq!(transfer.progress.to_write, 0);
        Ok(())
    }

    #[test]
    fn a_transfer_that_a_power_cut_stopped_starts_over() -> TestResult {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            &dir.path().join("library"),
            &dir.path().join("catalog"),
            Path::new(DISC_READER),
        )?;
        for (resumable, progress) in [(true, MOST), (false, MOST.from_the_start())] {
            let request = TransferRequest {
                title: "A game".to_owned(),
                cover: None,
                origin: "A drive".to_owned(),
                subject: String::new(),
                carrier: Carrier::Drive,
                resumable,
                place: Place::Console,
                size: 10,
                room: 10,
            };
            let transfer = library.add_transfer(&request, &[])?.ok_or("no room")?;
            library.record_progress(transfer.id, MOST)?;
            let expected = vec![Transfer {
                progress,
                ..transfer.clone()
            }];
            assert_eq!(kept(&library)?, expected);
            assert_eq!(library.transfers()?, expected);
            library.remove_transfer(transfer.id)?;
        }
        Ok(())
    }
}
