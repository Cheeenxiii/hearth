//! The games being brought here. Each has a task, which waits until a device that has this
//! version answers, tries every such device, and goes on where it stopped once one comes back.
//! A transfer never goes from one version to another: the key of a game names its files.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout_at};

use crate::hub::{Hub, lock, raised};
use crate::key::PublicKey;
use crate::node::{Event, Part, TransferFailure, TransferState};
use crate::session::Session;
use crate::shared::GameKey;
use crate::store::Item;
use crate::transfer::{self, Failure, Step};

/// Games received at once: a device that is slow does not hold up the game of another.
const AT_ONCE: usize = 2;

/// Between two events about the progress of a game.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// How long the devices may take to say whether they have a game, and the others once one has
/// said so.
const PATIENCE: Duration = Duration::from_secs(10);
const PATIENCE_WITH_THE_OTHERS: Duration = Duration::from_millis(500);

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LONGEST_RETRY: Duration = Duration::from_secs(60);

pub(crate) struct Jobs {
    state: Mutex<State>,
    /// Changes when a device came, left, or may have other games.
    moves: watch::Sender<u64>,
    places: Semaphore,
}

#[derive(Default)]
struct State {
    are_held: bool,
    jobs: BTreeMap<GameKey, Arc<Job>>,
}

struct Job {
    game: GameKey,
    /// The one device that it comes from: a friend's, which offered it.
    only: Option<PublicKey>,
    is_stopped: AtomicBool,
    /// Whether the transfer under way is to end now, because the game is no longer wanted or
    /// all games wait.
    halt: watch::Sender<bool>,
}

impl Default for Jobs {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            moves: watch::Sender::new(0),
            places: Semaphore::new(AT_ONCE),
        }
    }
}

impl Jobs {
    /// A device may have become able to give a game, or no longer be.
    pub(crate) fn moved(&self) {
        self.moves
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    pub(crate) fn are_held(&self) -> bool {
        lock(&self.state).are_held
    }

    pub(crate) fn hold(&self, are_held: bool) {
        let mut state = lock(&self.state);
        state.are_held = are_held;
        for job in state.jobs.values() {
            job.halt.send_replace(are_held);
        }
    }

    /// Brings `game`, from the device `only` if there is one, unless it is already being
    /// brought.
    pub(crate) fn fetch(&self, hub: &Arc<Hub>, game: GameKey, only: Option<PublicKey>) {
        let job = {
            let mut state = lock(&self.state);
            if state.jobs.contains_key(&game) {
                return;
            }
            let job = Arc::new(Job {
                game: game.clone(),
                only,
                is_stopped: AtomicBool::new(false),
                halt: watch::Sender::new(state.are_held),
            });
            state.jobs.insert(game, job.clone());
            job
        };
        let host = hub.clone();
        hub.spawn(async move {
            let ended = run(&host, &job).await;
            host.jobs.has_ended(&job);
            if let Some(state) = ended {
                host.tell(Event::Transfer {
                    game: job.game.clone(),
                    state,
                });
            }
        });
    }

    /// Stops bringing `game`, and drops what was received of it if `forget`.
    pub(crate) fn stop(&self, hub: &Arc<Hub>, game: &GameKey, forget: bool) {
        if let Some(job) = lock(&self.state).jobs.remove(game) {
            job.is_stopped.store(true, Ordering::Relaxed);
            job.halt.send_replace(true);
        }
        if forget {
            let (host, game) = (hub.clone(), game.clone());
            hub.spawn(async move {
                let item = Item::Game(game.clone());
                // The transfer has ended once the item is free.
                let _turn = host.turn(&item).await;
                if lock(&host.jobs.state).jobs.contains_key(&game) {
                    return;
                }
                let of = item.clone();
                if let Err(error) = host.store(move |store| store.abandon(&of)).await {
                    tracing::warn!(%error, "cannot drop what was received of a game");
                }
            });
        }
    }

    fn has_ended(&self, job: &Arc<Job>) {
        let mut state = lock(&self.state);
        if state
            .jobs
            .get(&job.game)
            .is_some_and(|present| Arc::ptr_eq(present, job))
        {
            state.jobs.remove(&job.game);
        }
    }
}

impl Job {
    fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::Relaxed)
    }
}

/// What one try of every device came to.
enum Outcome {
    Ended(TransferState),
    /// Something may give it later.
    Later,
}

/// Brings the game. The last state, or `None` when it was stopped.
async fn run(hub: &Arc<Hub>, job: &Job) -> Option<TransferState> {
    let mut moves = hub.jobs.moves.subscribe();
    let mut halt = job.halt.subscribe();
    let mut damaged = BTreeSet::new();
    let mut is_waiting = false;
    let mut retry = FIRST_RETRY;
    loop {
        moves.borrow_and_update();
        let mut has_begun = false;
        if !*halt.borrow_and_update() {
            match try_every_device(hub, job, &mut halt, &mut damaged, &mut has_begun).await {
                Outcome::Ended(state) => return (!job.is_stopped()).then_some(state),
                Outcome::Later => {}
            }
        }
        if job.is_stopped() {
            return None;
        }
        if has_begun {
            retry = FIRST_RETRY;
        }
        if has_begun || !is_waiting {
            is_waiting = true;
            hub.tell(Event::Transfer {
                game: job.game.clone(),
                state: TransferState::Waiting,
            });
        }
        tokio::select! {
            () = sleep(retry) => retry = (2 * retry).min(LONGEST_RETRY),
            _ = moves.changed() => {}
            _ = halt.changed() => {}
        }
    }
}

async fn try_every_device(
    hub: &Arc<Hub>,
    job: &Job,
    halt: &mut watch::Receiver<bool>,
    damaged: &mut BTreeSet<PublicKey>,
    has_begun: &mut bool,
) -> Outcome {
    let _place = tokio::select! {
        place = hub.jobs.places.acquire() => place,
        () = raised(halt) => return Outcome::Later,
    };
    let item = Item::Game(job.game.clone());
    let sources = tokio::select! {
        sources = sources(hub, job, &item) => sources,
        () = raised(halt) => return Outcome::Later,
    };
    let is_gone = sources.is_gone;
    let mut is_cut = false;
    for session in sources.sessions {
        if damaged.contains(&session.peer.key) {
            continue;
        }
        let from = session.peer.key;
        let mut told: Option<Instant> = None;
        let mut report = |step| {
            let state = match step {
                Step::Copying { received, size } => {
                    if told.is_some_and(|told| told.elapsed() < PROGRESS_EVERY) {
                        return;
                    }
                    told = Some(Instant::now());
                    TransferState::Copying {
                        from,
                        received,
                        size,
                    }
                }
                Step::Installing => TransferState::Installing,
            };
            *has_begun = true;
            hub.tell(Event::Transfer {
                game: job.game.clone(),
                state,
            });
        };
        let failure = match transfer::bring(hub, &session, &item, halt, &mut report).await {
            Ok(is_new) => {
                if is_new {
                    // This device has one more, which the one that gave it hears too.
                    hub.took_in(Part::Games, &hub.own_transport).await;
                }
                return Outcome::Ended(TransferState::Done);
            }
            Err(failure) => failure,
        };
        tracing::debug!(%failure, "a game does not come from a device");
        match failure {
            Failure::Stopped => return Outcome::Later,
            Failure::Cut | Failure::Gone => is_cut = true,
            Failure::Damaged => {
                damaged.insert(from);
            }
            Failure::NoRoom => return failed(TransferFailure::NoRoom),
            Failure::Refused => return failed(TransferFailure::Refused),
            Failure::Store(error) => {
                tracing::warn!(%error, "cannot write a game");
                return failed(TransferFailure::Failed);
            }
        }
    }
    if is_cut {
        Outcome::Later
    } else if !damaged.is_empty() {
        failed(TransferFailure::Damaged)
    } else if is_gone {
        failed(TransferFailure::Gone)
    } else {
        Outcome::Later
    }
}

fn failed(failure: TransferFailure) -> Outcome {
    Outcome::Ended(TransferState::Failed(failure))
}

struct Sources {
    /// The devices that have the game, the one that answered first in front.
    sessions: Vec<Arc<Session>>,
    /// Whether those that had it have it no more, and no other may.
    is_gone: bool,
}

/// Asks every device that is connected whether it has the game.
async fn sources(hub: &Arc<Hub>, job: &Job, item: &Item) -> Sources {
    let mut asked = JoinSet::new();
    for session in hub.sessions() {
        let may_have_it = match job.only {
            Some(only) => session.peer.key == only && session.is_met(),
            // Its saves come first.
            None => session.peer.role.is_keeper() && session.is_settled(),
        };
        if may_have_it {
            let item = item.clone();
            asked.spawn(async move {
                let offered = transfer::offer(&session, &item).await;
                (session, offered)
            });
        }
    }
    let mut sessions = Vec::new();
    let mut without = BTreeSet::new();
    let mut end = Instant::now() + PATIENCE;
    while let Ok(Some(answer)) = timeout_at(end, asked.join_next()).await {
        match answer {
            Ok((session, Ok(Some(_)))) => {
                sessions.push(session);
                end = end.min(Instant::now() + PATIENCE_WITH_THE_OTHERS);
            }
            Ok((session, Ok(None))) => {
                without.insert(session.peer.key);
            }
            Ok((_, Err(_))) | Err(_) => {}
        }
    }
    let is_gone = match job.only {
        Some(only) => without.contains(&only),
        None => {
            let listed = listed_by(hub, &job.game).await;
            !listed.is_empty() && listed.is_subset(&without)
        }
    };
    Sources { sessions, is_gone }
}

/// The devices of the home whose list has the game.
async fn listed_by(hub: &Arc<Hub>, game: &GameKey) -> BTreeSet<PublicKey> {
    let (keepers, game) = (hub.keepers(), game.clone());
    let listed = hub.store(move |store| {
        let mut listed = BTreeSet::new();
        for device in keepers {
            let list = store.games(&device)?;
            if list.is_some_and(|list| list.games.iter().any(|listed| listed.key == game)) {
                listed.insert(device);
            }
        }
        Ok(listed)
    });
    listed.await.unwrap_or_else(|error| {
        tracing::warn!(%error, "cannot read the lists of games");
        BTreeSet::new()
    })
}
