//! The list of transfers: which one has its turn, and what the player or its
//! origin makes of it
//! ([ADR 0051](../../../../docs/adr/0051-one-place-to-add-games-and-apps.md)).

use hearth_games::GameId;
use hearth_library::{
    Carrier, GamesDriveId, Hold, Need, Place, Transfer, TransferFailure, TransferId,
    TransferProgress,
};

use crate::drives::DriveId;
use crate::installers;
use crate::recipes::Subject;

/// How long a transfer runs before the time left is told.
pub const REMAINING_AFTER_MS: u64 = 5000;

/// What becomes of a transfer that nothing holds back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    /// For its turn.
    Waiting,
    /// For its origin, which tells when it is back.
    WaitingForOrigin,
    Copying,
    /// Its installer is in front of the player, or behind home.
    Open,
    Installing,
}

impl Phase {
    pub fn has_turn(self) -> bool {
        matches!(self, Self::Copying | Self::Installing)
    }

    /// Whether something works on it now.
    pub fn runs(self) -> bool {
        self == Self::Open || self.has_turn()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Entry {
    pub transfer: Transfer,
    pub phase: Phase,
    /// The program whose files it puts in place, if it installs one, or the game that its
    /// installer goes into.
    pub program: Option<GameId>,
    /// The installer that the player answers, if it has one.
    pub installer: Option<installers::Subject>,
    /// The drive of that installer, once it has opened.
    drive: Option<DriveId>,
    /// Its origin, or a drive that it needs, was told to be back since its run started.
    origin_came: bool,
}

/// How fast a transfer goes since it started, or went on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rate {
    pub since_ms: u64,
    /// The bytes that it had then.
    pub from: u64,
}

impl Rate {
    /// The seconds left of `total` once `done`; none until the rate is steady.
    pub fn remaining_seconds(self, now_ms: u64, done: u64, total: u64) -> Option<u64> {
        let elapsed = now_ms.saturating_sub(self.since_ms);
        let moved = done.saturating_sub(self.from);
        if elapsed < REMAINING_AFTER_MS || moved == 0 {
            return None;
        }
        let left = u128::from(total.saturating_sub(done));
        let ms = left * u128::from(elapsed) / u128::from(moved);
        u64::try_from(ms / 1000).ok()
    }
}

/// One start of a transfer, which tells what comes from it from what crossed an
/// interruption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunId(u64);

/// The last run of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Run {
    pub id: RunId,
    pub rate: Rate,
}

impl RunId {
    /// The first one since the console started.
    pub const FIRST: Self = Self(0);

    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// How far an origin is with a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Progress(TransferProgress),
    /// Everything is there: the drive or the network serves no more.
    Installing,
}

/// Why an origin stopped before the transfer was done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// What is left comes through this carrier.
    Carrier(Carrier),
    /// It goes on once the origin is back ([`Transfers::origin_back`]).
    OriginGone,
    /// The player closed its installer: what held it back still does.
    Closed,
    Needs(Need),
    Failed(TransferFailure),
}

/// What a run tells of its transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Step(Step),
    Stopped(Stopped),
    /// What it brought is in the library.
    Done,
}

/// What the list asks of an origin or of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Order {
    /// Starts a transfer, or goes on with it.
    Start(TransferId),
    /// Opens its installer.
    Open(TransferId),
    /// Interrupts it; its partial files stay.
    Interrupt(TransferId),
    /// Writes down what carries it and what holds it back.
    Record(TransferId),
    /// Interrupts it, deletes its partial files and takes it off the list.
    Remove(TransferId),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Transfers {
    /// In the order they were asked.
    entries: Vec<Entry>,
    /// A program that uses the network is in front.
    network_taken: bool,
    /// An import copies.
    drive_taken: bool,
    /// The programs that are open, or that start; none until it is known which one a shell
    /// that this one replaces left.
    open: Option<Vec<GameId>>,
}

impl Transfers {
    /// The list as the library kept it, whose transfers go on by themselves.
    pub fn keep(&mut self, kept: Vec<Transfer>) -> Vec<Order> {
        self.entries = kept.into_iter().map(waiting).collect();
        self.give_turns()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The library accepted a transfer.
    pub fn add(&mut self, transfer: Transfer) -> Vec<Order> {
        self.entries.push(waiting(transfer));
        self.give_turns()
    }

    /// The installer of a transfer needs the player: one that an import held back again keeps
    /// its place.
    pub fn hold(&mut self, transfer: Transfer) {
        match self.entry(transfer.id) {
            Some(entry) => {
                *entry = Entry {
                    phase: entry.phase,
                    drive: entry.drive,
                    origin_came: entry.origin_came,
                    ..waiting(transfer)
                }
            }
            None => self.entries.push(waiting(transfer)),
        }
    }

    /// The player opens the installer of a transfer that it holds back, on `drive`. Its game
    /// goes to `place`, whichever that was when it was imported.
    pub fn open_installer(&mut self, id: TransferId, drive: DriveId, place: Place) -> Vec<Order> {
        match self.entry(id) {
            Some(entry) if entry.installer.is_some() && entry.phase == Phase::Waiting => {
                entry.phase = Phase::Open;
                entry.drive = Some(drive);
                entry.transfer.place = place;
                vec![Order::Open(id)]
            }
            _ => Vec::new(),
        }
    }

    /// `drive` went: the transfer whose installer has ended and whose game was being kept
    /// from it, or on it, which waits again for the player.
    pub fn installer_drive_gone(&mut self, drive: InstallerDrive) -> Option<TransferId> {
        let entry = self
            .entries
            .iter_mut()
            .find(|entry| entry.phase == Phase::Installing && entry.uses(drive))?;
        entry.phase = Phase::Waiting;
        Some(entry.transfer.id)
    }

    /// Whether the player can pause it: what cannot go on from where it stopped,
    /// or comes from a drive that is to be unplugged, is only removed.
    pub fn can_pause(entry: &Entry) -> bool {
        entry.transfer.hold.is_none()
            && entry.phase == Phase::Copying
            && entry.transfer.carrier == Carrier::Network
            && entry.transfer.resumable
    }

    pub fn pause(&mut self, id: TransferId) -> Vec<Order> {
        match self.entry(id) {
            Some(entry) if Self::can_pause(entry) => {
                entry.transfer.hold = Some(Hold::Paused);
                entry.phase = Phase::Waiting;
                self.then_turns(vec![Order::Interrupt(id), Order::Record(id)])
            }
            _ => Vec::new(),
        }
    }

    /// The player resumes it, tries it again, or gave it what it needed.
    pub fn resume(&mut self, id: TransferId) -> Vec<Order> {
        let held = self.entry(id).and_then(|entry| entry.transfer.hold.take());
        if held.is_none() {
            return Vec::new();
        }
        self.then_turns(vec![Order::Record(id)])
    }

    pub fn remove(&mut self, id: TransferId) -> Vec<Order> {
        let listed = self.entries.len();
        self.entries.retain(|entry| entry.transfer.id != id);
        if self.entries.len() == listed {
            return Vec::new();
        }
        self.then_turns(vec![Order::Remove(id)])
    }

    /// Transfers over the network wait while a program that uses it is in front.
    pub fn set_network_taken(&mut self, taken: bool) -> Vec<Order> {
        self.network_taken = taken;
        let mut orders = Vec::new();
        if taken {
            for entry in &mut self.entries {
                if entry.phase == Phase::Copying && entry.transfer.carrier == Carrier::Network {
                    entry.phase = Phase::Waiting;
                    orders.push(Order::Interrupt(entry.transfer.id));
                }
            }
        }
        self.then_turns(orders)
    }

    /// Transfers from a drive wait while an import copies. One that runs goes on:
    /// the library makes the import wait for it.
    pub fn set_drive_taken(&mut self, taken: bool) -> Vec<Order> {
        self.drive_taken = taken;
        self.give_turns()
    }

    /// The transfer that replaces the files of an open program waits until it ends.
    pub fn set_open(&mut self, open: Option<Vec<GameId>>) -> Vec<Order> {
        self.open = open;
        self.give_turns()
    }

    /// The programs last told to [`Self::set_open`].
    pub fn open(&self) -> Option<&[GameId]> {
        self.open.as_deref()
    }

    /// The origin of a transfer is there again, or the drive that it needed is.
    pub fn origin_back(&mut self, id: TransferId) -> Vec<Order> {
        let orders = self
            .entry(id)
            .and_then(|entry| entry.comes_back(Need::Drive));
        self.then_turns(orders.into_iter().collect())
    }

    /// The drive for games `id` is connected: the transfers that go there can.
    pub fn drive_back(&mut self, id: GamesDriveId) -> Vec<Order> {
        let there = Place::Drive(id);
        let entries = self.entries.iter_mut();
        let orders = entries
            .filter(|entry| entry.transfer.place == there)
            .filter_map(|entry| entry.comes_back(Need::GamesDrive))
            .collect();
        self.then_turns(orders)
    }

    /// Whether a transfer writes to `place` now.
    pub fn write_to(&self, place: Place) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.phase.runs() && entry.transfer.place == place)
    }

    /// An event that crossed an interruption or a removal is dropped.
    pub fn event(&mut self, id: TransferId, event: Event) -> Vec<Order> {
        let Some(entry) = self.entry(id) else {
            return Vec::new();
        };
        // What it brought is there, whatever crossed it.
        if event != Event::Done && !entry.phase.runs() {
            return Vec::new();
        }
        if matches!(event, Event::Stopped(_)) && !entry.transfer.resumable {
            entry.transfer.progress = entry.transfer.progress.from_the_start();
        }
        let orders = match event {
            // Its run may have looked for what it needs just before it came.
            Event::Stopped(
                Stopped::OriginGone | Stopped::Needs(Need::Drive | Need::GamesDrive),
            ) if entry.origin_came => {
                entry.phase = Phase::Waiting;
                Vec::new()
            }
            Event::Step(Step::Progress(progress)) => {
                entry.transfer.progress = progress;
                return Vec::new();
            }
            Event::Step(Step::Installing) => {
                entry.phase = Phase::Installing;
                return Vec::new();
            }
            Event::Stopped(Stopped::Carrier(carrier)) => {
                // It waits for its turn on the other carrier as any other.
                entry.transfer.carrier = carrier;
                entry.phase = Phase::Waiting;
                vec![Order::Record(id)]
            }
            Event::Stopped(Stopped::OriginGone) => {
                entry.phase = Phase::WaitingForOrigin;
                Vec::new()
            }
            Event::Stopped(Stopped::Closed) => {
                entry.phase = Phase::Waiting;
                Vec::new()
            }
            Event::Stopped(Stopped::Needs(need)) => entry.hold(Hold::Needs(need)),
            Event::Stopped(Stopped::Failed(failure)) => entry.hold(Hold::Failed(failure)),
            Event::Done => {
                self.entries.retain(|entry| entry.transfer.id != id);
                vec![Order::Remove(id)]
            }
        };
        self.then_turns(orders)
    }

    /// Whether sleep and power off wait: a copy from a drive would be lost.
    pub fn blocks_power(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.phase == Phase::Copying && entry.transfer.carrier == Carrier::Drive)
    }

    /// Whether the console stays awake when nobody touches it.
    pub fn holds_sleep_timer(&self, on_battery: bool) -> bool {
        self.entries.iter().any(|entry| match entry.phase {
            Phase::Installing => true,
            Phase::Copying => entry.transfer.carrier == Carrier::Drive || !on_battery,
            Phase::Waiting | Phase::WaitingForOrigin | Phase::Open => false,
        })
    }

    pub fn get(&self, id: TransferId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.transfer.id == id)
    }

    fn entry(&mut self, id: TransferId) -> Option<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|entry| entry.transfer.id == id)
    }

    fn then_turns(&mut self, mut orders: Vec<Order>) -> Vec<Order> {
        orders.extend(self.give_turns());
        orders
    }

    /// One transfer from a drive and one over the network run side by side, each
    /// the first asked of those that can.
    fn give_turns(&mut self) -> Vec<Order> {
        let mut orders = Vec::new();
        for carrier in [Carrier::Drive, Carrier::Network] {
            let of_carrier = |entry: &Entry| entry.transfer.carrier == carrier;
            let taken = match carrier {
                Carrier::Drive => self.drive_taken,
                Carrier::Network => self.network_taken,
            } || (self.entries.iter())
                .any(|entry| of_carrier(entry) && entry.phase.has_turn());
            if taken {
                continue;
            }
            let open = self.open.as_deref();
            let may_be_open = |entry: &Entry| {
                let program = entry.program.as_ref();
                program.is_some_and(|program| open.is_none_or(|open| open.contains(program)))
            };
            let next = self.entries.iter_mut().find(|entry| {
                of_carrier(entry)
                    && entry.phase == Phase::Waiting
                    && entry.transfer.hold.is_none()
                    && !may_be_open(entry)
            });
            if let Some(entry) = next {
                entry.phase = Phase::Copying;
                entry.origin_came = false;
                orders.push(Order::Start(entry.transfer.id));
            }
        }
        orders
    }
}

/// A drive that an installer needs until its game is on the console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallerDrive {
    /// It has the files of the installer.
    From(DriveId),
    /// The game goes there.
    To(GamesDriveId),
}

impl Entry {
    /// Whether its installer, which was opened, needs `drive`.
    pub fn uses(&self, drive: InstallerDrive) -> bool {
        match drive {
            InstallerDrive::From(id) => self.drive == Some(id),
            InstallerDrive::To(id) => {
                self.installer.is_some() && self.transfer.place == Place::Drive(id)
            }
        }
    }

    /// What the transfer waited for is there: `need`, or its origin.
    fn comes_back(&mut self, need: Need) -> Option<Order> {
        self.origin_came = self.phase.has_turn();
        if self.transfer.hold == Some(Hold::Needs(need)) {
            self.transfer.hold = None;
            return Some(Order::Record(self.transfer.id));
        }
        if self.phase == Phase::WaitingForOrigin && need == Need::Drive {
            self.phase = Phase::Waiting;
        }
        None
    }

    fn hold(&mut self, hold: Hold) -> Vec<Order> {
        self.transfer.hold = Some(hold);
        self.phase = Phase::Waiting;
        vec![Order::Record(self.transfer.id)]
    }
}

fn waiting(transfer: Transfer) -> Entry {
    let recipe = Subject::of(&transfer).map(|subject| GameId::of_recipe(&subject.id));
    let installer = installers::Subject::of(&transfer);
    Entry {
        program: recipe.or_else(|| installer.as_ref()?.game()),
        installer,
        transfer,
        phase: Phase::Waiting,
        drive: None,
        origin_came: false,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::Path;

    use hearth_library::{DISC_READER, Library, TransferRequest};

    use super::*;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// Transfers through these carriers, as the library gives them.
    pub(crate) fn asked(carriers: &[Carrier]) -> TestResult<Vec<Transfer>> {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            &dir.path().join("library"),
            &dir.path().join("catalog"),
            Path::new(DISC_READER),
        )?;
        for &carrier in carriers {
            library.add_transfer(
                &TransferRequest {
                    title: "A game".to_owned(),
                    cover: None,
                    origin: "A catalogue".to_owned(),
                    subject: String::new(),
                    carrier,
                    resumable: true,
                    place: Place::Console,
                    size: 10,
                    room: 10,
                    hold: None,
                },
                &[],
            )?;
        }
        Ok(library.transfers()?)
    }

    fn list<const N: usize>(
        carriers: [Carrier; N],
    ) -> TestResult<(Transfers, [TransferId; N], Vec<Order>)> {
        let kept = asked(&carriers)?;
        let ids: Vec<_> = kept.iter().map(|transfer| transfer.id).collect();
        let mut transfers = Transfers::default();
        let orders = transfers.keep(kept);
        let ids = ids.try_into().map_err(|_| "a transfer was refused")?;
        Ok((transfers, ids, orders))
    }

    #[test]
    fn a_drive_and_a_network_each_have_a_turn() -> TestResult {
        use Carrier::{Drive, Network};
        let (mut transfers, [a, b, c, d], orders) = list([Network, Network, Drive, Drive])?;
        assert_eq!(orders, [Order::Start(c), Order::Start(a)]);
        assert!(transfers.blocks_power());
        assert_eq!(
            transfers.event(c, Event::Done),
            [Order::Remove(c), Order::Start(d)]
        );
        assert_eq!(
            transfers.remove(a),
            [Order::Remove(a), Order::Start(b)],
            "the next one takes the turn of one removed"
        );
        assert_eq!(transfers.remove(a), []);
        Ok(())
    }

    #[test]
    fn what_does_not_move_gives_its_turn() -> TestResult {
        let (mut transfers, [a, b], _) = list([Carrier::Network; 2])?;
        assert_eq!(
            transfers.pause(a),
            [Order::Interrupt(a), Order::Record(a), Order::Start(b)]
        );
        let late = Event::Stopped(Stopped::Failed(TransferFailure::DamagedFile));
        assert_eq!(transfers.event(a, late), [], "it was interrupted");
        assert_eq!(transfers.resume(a), [Order::Record(a)], "b has the turn");
        assert_eq!(
            transfers.event(b, Event::Stopped(Stopped::OriginGone)),
            [Order::Start(a)]
        );
        assert_eq!(transfers.origin_back(b), []);
        assert_eq!(
            transfers.event(
                a,
                Event::Stopped(Stopped::Failed(TransferFailure::DamagedFile))
            ),
            [Order::Record(a), Order::Start(b)]
        );
        assert_eq!(
            transfers.event(b, Event::Stopped(Stopped::Needs(Need::OtherFiles))),
            [Order::Record(b)]
        );
        assert_eq!(transfers.resume(a), [Order::Record(a), Order::Start(a)]);
        Ok(())
    }

    #[test]
    fn a_transfer_that_goes_on_over_the_network_waits_for_its_turn_there() -> TestResult {
        let (mut transfers, [a, b], _) = list([Carrier::Network, Carrier::Drive])?;
        assert!(!Transfers::can_pause(&transfers.entries()[1]));
        assert_eq!(transfers.pause(b), []);
        assert_eq!(
            transfers.event(b, Event::Stopped(Stopped::Carrier(Carrier::Network))),
            [Order::Record(b)]
        );
        assert!(!transfers.blocks_power());
        assert_eq!(
            transfers.event(a, Event::Done),
            [Order::Remove(a), Order::Start(b)]
        );
        Ok(())
    }

    #[test]
    fn a_transfer_goes_on_once_the_drive_it_needs_is_there() -> TestResult {
        let (mut transfers, [a], _) = list([Carrier::Drive])?;
        assert_eq!(
            transfers.event(a, Event::Stopped(Stopped::Needs(Need::Drive))),
            [Order::Record(a)]
        );
        assert_eq!(
            transfers.origin_back(a),
            [Order::Record(a), Order::Start(a)]
        );
        transfers.event(a, Event::Stopped(Stopped::Needs(Need::OtherFiles)));
        assert_eq!(transfers.origin_back(a), []);
        Ok(())
    }

    #[test]
    fn a_program_that_uses_the_network_comes_first() -> TestResult {
        let (mut transfers, [a, b], _) = list([Carrier::Network, Carrier::Drive])?;
        assert_eq!(transfers.set_network_taken(true), [Order::Interrupt(a)]);
        assert_eq!(transfers.event(b, Event::Done), [Order::Remove(b)]);
        assert_eq!(transfers.set_network_taken(false), [Order::Start(a)]);
        transfers.event(a, Event::Step(Step::Installing));
        assert_eq!(transfers.set_network_taken(true), [], "nothing is received");
        assert!(transfers.holds_sleep_timer(true));
        Ok(())
    }

    #[test]
    fn a_transfer_from_a_drive_waits_for_the_import() -> TestResult {
        let (mut transfers, [a, b], _) = list([Carrier::Drive; 2])?;
        assert_eq!(transfers.set_drive_taken(true), []);
        assert_eq!(transfers.event(a, Event::Done), [Order::Remove(a)]);
        assert_eq!(transfers.set_drive_taken(false), [Order::Start(b)]);
        Ok(())
    }

    #[test]
    fn a_transfer_that_starts_over_promises_all_its_room_again() -> TestResult {
        let mut kept = asked(&[Carrier::Drive])?;
        kept[0].resumable = false;
        let (id, whole) = (kept[0].id, kept[0].progress);
        let mut transfers = Transfers::default();
        transfers.keep(kept);
        let most = TransferProgress {
            received: 9,
            to_write: 1,
        };
        transfers.event(id, Event::Step(Step::Progress(most)));
        transfers.event(id, Event::Stopped(Stopped::OriginGone));
        assert_eq!(transfers.entries()[0].transfer.progress, whole);
        Ok(())
    }

    #[test]
    fn an_origin_that_comes_while_a_run_looks_for_it_is_not_missed() -> TestResult {
        let (mut transfers, [a], _) = list([Carrier::Drive])?;
        let gone = Event::Stopped(Stopped::OriginGone);
        assert_eq!(transfers.origin_back(a), []);
        assert_eq!(transfers.event(a, gone), [Order::Start(a)]);
        assert_eq!(transfers.event(a, gone), [], "once for each time it comes");
        assert_eq!(transfers.origin_back(a), [Order::Start(a)]);

        let needs = Event::Stopped(Stopped::Needs(Need::Drive));
        assert_eq!(transfers.origin_back(a), []);
        let begun = TransferProgress {
            received: 1,
            to_write: 9,
        };
        transfers.event(a, Event::Step(Step::Progress(begun)));
        assert_eq!(transfers.event(a, needs), [Order::Start(a)]);
        assert_eq!(transfers.event(a, needs), [Order::Record(a)]);
        Ok(())
    }

    #[test]
    fn a_transfer_that_keeps_its_carrier_goes_on() -> TestResult {
        let (mut transfers, [a], _) = list([Carrier::Network])?;
        assert_eq!(
            transfers.event(a, Event::Stopped(Stopped::Carrier(Carrier::Network))),
            [Order::Record(a), Order::Start(a)]
        );
        Ok(())
    }

    #[test]
    fn a_download_on_the_battery_lets_the_console_sleep() -> TestResult {
        let (transfers, _, _) = list([Carrier::Network])?;
        assert!(!transfers.blocks_power());
        assert!(transfers.holds_sleep_timer(false));
        assert!(!transfers.holds_sleep_timer(true));
        Ok(())
    }
}
