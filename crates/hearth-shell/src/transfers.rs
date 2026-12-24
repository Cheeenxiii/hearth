//! Carries what the list of transfers asks: each transfer that has its turn is
//! brought by its origin on a thread of its own, and the library keeps the list
//! ([ADR 0051](../../../docs/adr/0051-one-place-to-add-games-and-apps.md)).

use std::collections::HashMap;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use hearth_library::{Carrier, Game, Interrupt, Library, Transfer, TransferFailure, TransferId};
use tracing::{error, warn};

use crate::importer::Report;
use crate::io_priority;
use crate::state::{Input, TransferEvent};

#[derive(Debug, Clone)]
pub enum Command {
    /// Starts a transfer, or goes on with it.
    Start(TransferId),
    /// Interrupts it; its partial files stay.
    Interrupt(TransferId),
    /// Writes it down.
    Record(Transfer),
    /// Interrupts it, deletes its partial files and forgets it.
    Remove(TransferId),
}

/// Where transfers come from.
pub trait Origin: Send + Sync + 'static {
    /// Brings what `transfer` asks for into the library, from where it stopped if
    /// it can, and tells how far it is. Returns the game, or else what became of
    /// the transfer, which does not count once it is interrupted.
    fn bring(
        &self,
        transfer: &Transfer,
        interrupt: &Interrupt,
        tell: &dyn Fn(TransferEvent),
    ) -> Result<Game, TransferEvent>;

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
        match self.library.transfers() {
            Ok(kept) => (self.report)(Input::Transfers(kept)),
            Err(error) => error!(%error, "cannot read the transfers"),
        }
        while let Ok(command) = commands.recv().await {
            self.execute(command);
        }
    }

    fn execute(&mut self, command: Command) {
        match command {
            Command::Start(id) => self.start(id),
            Command::Interrupt(id) => {
                if let Some(run) = self.runs.get(&id) {
                    run.interrupt.stop();
                }
            }
            Command::Record(transfer) => {
                let Transfer {
                    id,
                    carrier,
                    progress,
                    hold,
                    ..
                } = transfer;
                if let Err(error) = self.library.record_transfer(id, carrier, progress, hold) {
                    error!(%error, "cannot record a transfer");
                }
            }
            Command::Remove(id) => self.remove(id),
        }
    }

    fn start(&mut self, id: TransferId) {
        let failed = {
            let report = self.report.clone();
            move || {
                let failure = TransferEvent::Failed(TransferFailure::CannotPrepare);
                report(Input::Transfer(id, failure));
            }
        };
        let transfer = match self.library.transfer(id) {
            Ok(Some(transfer)) => transfer,
            Ok(None) => return error!("a transfer that is not in the library cannot start"),
            Err(error) => {
                error!(%error, "cannot read a transfer");
                return failed();
            }
        };
        let interrupt = Arc::new(Interrupt::new());
        let before = self.runs.remove(&id);
        let spawned = thread::Builder::new().name("transfer".into()).spawn({
            let origin = Arc::clone(&self.origin);
            let interrupt = Arc::clone(&interrupt);
            let report = self.report.clone();
            let stay_awake = self.stay_awake.clone();
            move || {
                if let Some(before) = before {
                    before.end();
                }
                if let Err(error) = io_priority::set_idle() {
                    warn!(%error, "a transfer runs at the normal I/O priority");
                }
                let awake = (transfer.carrier == Carrier::Drive).then(stay_awake);
                let tell = |event| {
                    if interrupt.get().is_none() {
                        report(Input::Transfer(id, event));
                    }
                };
                let brought = origin.bring(&transfer, &interrupt, &tell);
                drop(awake);
                match brought {
                    Ok(game) => {
                        report(Input::Import(Report::Imported(game)));
                        report(Input::Transfer(id, TransferEvent::Done));
                    }
                    Err(event) => tell(event),
                }
            }
        });
        match spawned {
            Ok(thread) => {
                self.runs.insert(id, Run { interrupt, thread });
            }
            Err(error) => {
                error!(%error, "cannot start a transfer");
                failed();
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::Duration;

    use hearth_library::{DISC_READER, Need, TransferProgress, TransferRequest};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const LIMIT: Duration = Duration::from_secs(10);
    const HALF: TransferProgress = TransferProgress {
        received: 5,
        to_write: 5,
    };

    /// Tells half of a transfer, then waits for the test to say how it ends.
    struct Script {
        ends: Mutex<Receiver<TransferEvent>>,
        discarded: Sender<TransferId>,
    }

    impl Origin for Script {
        fn bring(
            &self,
            _: &Transfer,
            interrupt: &Interrupt,
            tell: &dyn Fn(TransferEvent),
        ) -> Result<Game, TransferEvent> {
            tell(TransferEvent::Progress(HALF));
            let ends = self.ends.lock().unwrap_or_else(|held| held.into_inner());
            loop {
                match ends.recv_timeout(Duration::from_millis(5)) {
                    Ok(end) => return Err(end),
                    Err(_) if interrupt.get().is_some() => {
                        return Err(TransferEvent::Failed(TransferFailure::DamagedFile));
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
            .add_transfer(&TransferRequest {
                title: "A game".to_owned(),
                cover: None,
                origin: "A drive".to_owned(),
                subject: String::new(),
                carrier: Carrier::Drive,
                resumable: false,
                size: 10,
                room: 10,
            })?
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
        let begun = Input::Transfer(id, TransferEvent::Progress(HALF));

        transfers.execute(Command::Start(id));
        assert_eq!(reports.recv_timeout(LIMIT)?, begun);
        transfers.execute(Command::Interrupt(id));
        transfers.execute(Command::Start(id));
        assert_eq!(
            reports.recv_timeout(LIMIT)?,
            begun,
            "the end of the interrupted run does not count"
        );
        let needs = TransferEvent::Needs(Need::Drive);
        end.send(needs)?;
        assert_eq!(reports.recv_timeout(LIMIT)?, Input::Transfer(id, needs));

        transfer.progress = HALF;
        transfers.execute(Command::Record(transfer.clone()));
        assert_eq!(library.transfers()?, [transfer]);

        transfers.execute(Command::Remove(id));
        assert_eq!(discards.recv_timeout(LIMIT)?, id);
        for _ in 0..1000 {
            if library.transfers()?.is_empty() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(5));
        }
        Err("the transfer is still in the library".into())
    }
}
