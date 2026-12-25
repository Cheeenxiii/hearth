//! The page "Add": the places games come from, and the list of the transfers
//! under way (`docs/design/content.md`, "Add").

use hearth_library::{Candidate, Hold, Transfer, TransferId};

use super::transfers::{
    Entry, Event, InstallerDrive, Order, Phase, Rate, Run, RunId, Step, Stopped, Transfers,
};
use super::{
    Accepts, Act, AfterStop, CLOSING_WAIT_MS, Confirm, Dialog, Direction, Effect, MenuOver,
    NoticeKind, Program, Screen, Session, Shell, Subject, step_in,
};
use crate::drives::DriveId;

/// A row of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddRow {
    /// Opens the list, while it holds a transfer.
    Transfers,
    /// Opens Import.
    UsbDrive,
}

/// An entry of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Listed {
    /// The import that copies.
    Import,
    Transfer(TransferId),
}

/// An entry of the options of a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransferAction {
    /// Resumes a transfer paused, goes on with one that needed the player, or
    /// tries again one that failed.
    GoOn,
    /// Opens the installer that needs the player, or goes back to it.
    Open,
    Pause,
    Remove,
}

/// The page while it is open, under Import or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Add {
    focus: AddRow,
    /// The list of the transfers, while it shows in place of the rows.
    list: Option<List>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct List {
    focus: Listed,
    /// The focus of the options of the focused transfer, while they are open.
    options: Option<TransferAction>,
}

impl Shell {
    /// Whether the page or its list shows, under quick access or not.
    pub fn add_open(&self) -> bool {
        matches!(
            self.screen,
            Screen::Add { .. }
                | Screen::QuickAccess {
                    over: MenuOver::Add { .. },
                    ..
                }
        )
    }

    /// Whether the list of the transfers is open on the page.
    pub fn transfers_open(&self) -> bool {
        self.add.is_some_and(|add| add.list.is_some())
    }

    pub fn transfers(&self) -> &Transfers {
        &self.transfers
    }

    /// The entries of the list, the import first.
    pub fn listed(&self) -> Vec<Listed> {
        let import = self.import.copying().map(|_| Listed::Import);
        let transfers = self.transfers.entries().iter();
        let transfers = transfers.map(|entry| Listed::Transfer(entry.transfer.id));
        import.into_iter().chain(transfers).collect()
    }

    pub fn listed_focus(&self) -> Option<Listed> {
        Some(self.add?.list?.focus)
    }

    /// The transfer whose options are open, and the focused one.
    pub fn transfer_options(&self) -> Option<(&Entry, TransferAction)> {
        let list = self.add?.list?;
        Some((self.listed_transfer(list.focus)?, list.options?))
    }

    pub fn add_rows(&self) -> &'static [AddRow] {
        if self.import.copying().is_some() || !self.transfers.entries().is_empty() {
            &[AddRow::Transfers, AddRow::UsbDrive]
        } else {
            &[AddRow::UsbDrive]
        }
    }

    /// The focused row; none while the page is closed or shows its list.
    pub fn add_focus(&self) -> Option<AddRow> {
        self.add
            .filter(|add| add.list.is_none())
            .map(|add| add.focus)
    }

    fn listed_transfer(&self, listed: Listed) -> Option<&Entry> {
        match listed {
            Listed::Import => None,
            Listed::Transfer(id) => self.transfers.get(id),
        }
    }

    pub(super) fn open_add(&mut self) {
        let from_drive = self.import.copying().is_none() && self.import.new_games() > 0;
        let focus = match self.add_rows() {
            [first, ..] if !from_drive => *first,
            _ => AddRow::UsbDrive,
        };
        self.add = Some(Add { focus, list: None });
        self.screen = Screen::Add { dialog: None };
    }

    pub(super) fn add_accepts(&self) -> Accepts {
        match self.add {
            None => Accepts::Nothing,
            Some(Add { focus, list: None }) => Accepts::AddRow(focus),
            Some(Add {
                list: Some(list), ..
            }) => list
                .options
                .map_or(Accepts::Listed(list.focus), Accepts::TransferAction),
        }
    }

    pub(super) fn act_add(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let Some(add) = self.add else {
            return Vec::new();
        };
        match (add.list, action) {
            (Some(list), _) => self.act_list(list, action, repeat),
            (None, Act::Back) => {
                self.screen = Screen::HOME;
                Vec::new()
            }
            (None, Act::Accept) => match add.focus {
                AddRow::Transfers => {
                    let first = self.listed().first().copied();
                    self.set_list(first.map(|focus| List {
                        focus,
                        options: None,
                    }));
                    Vec::new()
                }
                AddRow::UsbDrive => self.open_import(),
            },
            (None, Act::Move(direction)) => match vertical(self.add_rows(), add.focus, direction) {
                Some(focus) => {
                    self.add = Some(Add { focus, ..add });
                    Vec::new()
                }
                None => self.boundary(Some(direction), repeat),
            },
        }
    }

    fn act_list(&mut self, list: List, action: Act, repeat: bool) -> Vec<Effect> {
        let entry = self.listed_transfer(list.focus);
        let actions = entry.map_or(&[][..], |entry| self.transfer_actions(entry));
        let next = match (list.options, action) {
            (Some(_), Act::Back) => Some(List {
                options: None,
                ..list
            }),
            (None, Act::Back) => None,
            (Some(chosen), Act::Accept) => return self.act_transfer(list, chosen),
            (None, Act::Accept) => match actions.first() {
                Some(&first) => Some(List {
                    options: Some(first),
                    ..list
                }),
                None if list.focus == Listed::Import => return self.open_import(),
                None => return self.boundary(None, repeat),
            },
            (Some(option), Act::Move(direction)) => match vertical(actions, option, direction) {
                Some(option) => Some(List {
                    options: Some(option),
                    ..list
                }),
                None => return self.boundary(Some(direction), repeat),
            },
            (None, Act::Move(direction)) => match vertical(&self.listed(), list.focus, direction) {
                Some(focus) => Some(List { focus, ..list }),
                None => return self.boundary(Some(direction), repeat),
            },
        };
        self.set_list(next);
        Vec::new()
    }

    fn act_transfer(&mut self, list: List, action: TransferAction) -> Vec<Effect> {
        let Some(entry) = self.listed_transfer(list.focus) else {
            return Vec::new();
        };
        let id = entry.transfer.id;
        let received = entry.transfer.progress.received > 0;
        if action == TransferAction::Remove && received {
            self.screen = Screen::Add {
                dialog: Some(Dialog::new(Confirm::RemoveTransfer)),
            };
            return Vec::new();
        }
        if action == TransferAction::Open && entry.phase != Phase::Open {
            self.screen = Screen::Add {
                dialog: Some(Dialog::new(Confirm::OpenInstaller)),
            };
            return Vec::new();
        }
        self.set_list(Some(List {
            options: None,
            ..list
        }));
        match action {
            TransferAction::Open => self.resume_from_home(),
            TransferAction::GoOn => match self.choose_other_files(id) {
                Some(effects) => effects,
                None => self.change_transfers(|transfers| transfers.resume(id)),
            },
            TransferAction::Pause => self.change_transfers(|transfers| transfers.pause(id)),
            TransferAction::Remove => self.change_transfers(|transfers| transfers.remove(id)),
        }
    }

    /// The player confirmed the removal of the focused transfer.
    pub(super) fn remove_transfer(&mut self) -> Vec<Effect> {
        match self.listed_focus() {
            Some(Listed::Transfer(id)) => self.change_transfers(|transfers| transfers.remove(id)),
            Some(Listed::Import) | None => Vec::new(),
        }
    }

    /// What can be done with a transfer, the likeliest first.
    pub fn transfer_actions(&self, entry: &Entry) -> &'static [TransferAction] {
        let id = entry.transfer.id;
        if entry.installer.is_none() {
            return TransferAction::of(entry);
        }
        match entry.phase {
            Phase::Open if self.installer_waits(id) => &[TransferAction::Open],
            Phase::Open | Phase::Installing => &[],
            _ if self.find_installer(id).is_some() && !self.recovering => {
                &[TransferAction::Open, TransferAction::Remove]
            }
            _ => &[TransferAction::Remove],
        }
    }

    /// The installer of a transfer, on a connected drive.
    pub fn installer_of(&self, id: TransferId) -> Option<Candidate> {
        let (_, installer) = self.find_installer(id)?;
        let mut installer = installer.clone();
        installer.send_to(self.transfers.get(id)?.program);
        Some(installer)
    }

    /// Whether the installer of a transfer has yet to show its first window.
    pub fn installer_opening(&self, id: TransferId) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|session| {
            session.program == Program::Installer(id)
                && !session.launched
                && session.stopping.is_none()
        })
    }

    /// Whether the installer of a transfer waits for the player, behind home.
    pub fn installer_waits(&self, id: TransferId) -> bool {
        self.suspended_program() == Some(Program::Installer(id))
    }

    fn find_installer(&self, id: TransferId) -> Option<(DriveId, &Candidate)> {
        let subject = self.transfers.get(id)?.installer.as_ref()?;
        self.import.find_installer(subject)
    }

    /// An import held back the installer of a game.
    pub(super) fn transfer_held(&mut self, transfer: Transfer) -> Vec<Effect> {
        let (id, title) = (transfer.id, transfer.title.clone());
        let kind = match transfer.hold {
            Some(Hold::Failed(_)) => NoticeKind::TransferFailed(title),
            _ => NoticeKind::TransferNeedsPlayer(title),
        };
        let effects = self.change_transfers(|transfers| {
            transfers.hold(transfer);
            Vec::new()
        });
        self.tell_of_transfer(id, kind);
        effects
    }

    /// Unless the list tells it.
    fn tell_of_transfer(&mut self, id: TransferId, kind: NoticeKind) {
        if !(self.add_open() && self.transfers_open()) {
            self.notify(kind, Subject::Transfer(id));
        }
    }

    pub(super) fn tell_installer_waits(&mut self, id: TransferId) {
        if let Some(entry) = self.transfers.get(id) {
            let kind = NoticeKind::TransferNeedsPlayer(entry.transfer.title.clone());
            self.tell_of_transfer(id, kind);
        }
    }

    /// The player confirmed that the installer of the focused transfer opens, once what is
    /// open has ended.
    pub(super) fn open_installer(&mut self) -> Vec<Effect> {
        self.screen = Screen::Add { dialog: None };
        self.close_transfer_options();
        let Some(Listed::Transfer(id)) = self.listed_focus() else {
            return Vec::new();
        };
        let Some(session) = &mut self.session else {
            return self.begin_installer(id);
        };
        let closing = session.stopping.replace(AfterStop::Start {
            program: Program::Installer(id),
            by: self.now_ms + CLOSING_WAIT_MS,
        });
        match closing {
            Some(_) => Vec::new(),
            None => vec![Effect::StopGame],
        }
    }

    pub(super) fn begin_installer(&mut self, id: TransferId) -> Vec<Effect> {
        let Some((drive, _)) = self.find_installer(id) else {
            self.tell_installer_waits(id);
            return Vec::new();
        };
        let place = self.new_games_place();
        let effects = self.change_transfers(|transfers| transfers.open_installer(id, drive, place));
        if !effects.is_empty() {
            self.session = Some(Session::new(Program::Installer(id), None));
        }
        effects
    }

    /// The installer has a window: it comes to the front of the list that it was opened
    /// from, or of home if its last window was there, or waits behind what the player went to
    /// meanwhile.
    pub(super) fn installer_opened(&mut self) -> Vec<Effect> {
        let on_list = self.transfers_open()
            && matches!(
                self.screen,
                Screen::Add { dialog: None }
                    | Screen::QuickAccess {
                        over: MenuOver::Add { dialog: None },
                        dialog: None,
                    }
            );
        let (Some(id), Some(instance)) = (self.session_installer(), self.shown_instance()) else {
            return Vec::new();
        };
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.stopping.is_none())
        else {
            return Vec::new();
        };
        session.launched = true;
        let comes_back = std::mem::take(&mut session.comes_back)
            && matches!(
                self.screen,
                Screen::Home { .. }
                    | Screen::QuickAccess {
                        over: MenuOver::Home { .. },
                        ..
                    }
            );
        if on_list || comes_back {
            self.bring_forward(instance)
        } else {
            self.tell_installer_waits(id);
            self.pause()
        }
    }

    /// The installer has no window left: it may go on so long before it ends, or open the
    /// next one at once. One that was paused as its window went is not left so.
    pub(super) fn installer_hidden(&mut self) {
        if self.screen.shows_the_game() {
            self.resume_due |= self
                .awaited
                .as_ref()
                .is_some_and(|awaited| awaited.effects.contains(&Effect::ResumeGame));
            if let Some(session) = &mut self.session {
                session.comes_back = true;
            }
            self.leave_game(false);
        } else {
            self.resume_due = true;
        }
    }

    /// The player does something else: the next window of an installer waits for them.
    pub(super) fn keep_installer_behind(&mut self) {
        if let Some(session) = &mut self.session {
            session.comes_back = false;
        }
    }

    /// The installer ended: the library still has to find its game and to keep it.
    pub(super) fn installer_ended(&mut self) -> Vec<Effect> {
        let Some(id) = self.session_installer() else {
            return Vec::new();
        };
        let Some(session) = self.session.take() else {
            return Vec::new();
        };
        self.leave_game(false);
        let mut effects = Vec::new();
        if session.stopping.is_none() {
            let installing = Event::Step(Step::Installing);
            effects = self.change_transfers(|transfers| transfers.event(id, installing));
        } else if let Some(failed) = session.failed {
            self.tell_of_transfer(id, failed);
        }
        effects.extend(self.follow_stop(session.stopping));
        effects
    }

    /// A drive went that an installer may need. An open one cannot go on. The library may
    /// still keep the game of one that has ended, if it was all there.
    pub(super) fn installer_drive_gone(&mut self, drive: InstallerDrive) -> Vec<Effect> {
        let notice = || match drive {
            InstallerDrive::From(_) => NoticeKind::DriveRemoved,
            InstallerDrive::To(_) => NoticeKind::DriveRemovedInGame,
        };
        if let Some(id) = self.transfers.installer_drive_gone(drive) {
            self.transfer_runs.remove(&id);
            self.tell_of_transfer(id, notice());
        }
        let is_open = self.session.as_ref().is_some_and(|session| {
            session.stopping.is_none()
                && matches!(session.program, Program::Installer(id)
                    if self.transfers.get(id).is_some_and(|entry| entry.uses(drive)))
        });
        if !is_open {
            return Vec::new();
        }
        let mut effects = self.bring_home();
        effects.extend(self.game_failed(notice()));
        effects
    }

    pub(super) fn keep_transfers(&mut self, kept: Vec<Transfer>) -> Vec<Effect> {
        self.change_transfers(|transfers| transfers.keep(kept))
    }

    pub(super) fn add_transfer(&mut self, transfer: Transfer) -> Vec<Effect> {
        let id = transfer.id;
        let mut effects = self.change_transfers(|transfers| transfers.add(transfer));
        effects.extend(self.program_asked(id));
        effects
    }

    /// Moves the focus of the list, if it is open, to a transfer.
    pub(super) fn focus_transfer(&mut self, id: TransferId) {
        if let Some(Add {
            list: Some(list), ..
        }) = &mut self.add
        {
            list.focus = Listed::Transfer(id);
        }
    }

    /// An import that copies has the turn of the transfers from a drive.
    pub(super) fn set_drive_taken(&mut self, taken: bool) -> Vec<Effect> {
        self.change_transfers(|transfers| transfers.set_drive_taken(taken))
    }

    pub(super) fn transfer_origin_back(&mut self, id: TransferId) -> Vec<Effect> {
        self.change_transfers(|transfers| transfers.origin_back(id))
    }

    /// The run of a transfer that has its turn.
    pub fn transfer_run(&self, id: TransferId) -> Option<RunId> {
        self.transfer_runs.get(&id).map(|run| run.id)
    }

    pub(super) fn transfer_reported(
        &mut self,
        id: TransferId,
        run: RunId,
        event: Event,
    ) -> Vec<Effect> {
        // Another run took the place of the one that tells it.
        if event != Event::Done && self.transfer_run(id) != Some(run) {
            return Vec::new();
        }
        let notice = self.transfers.get(id).and_then(|entry| {
            let title = entry.transfer.title.clone();
            match event {
                Event::Done => Some(NoticeKind::TransferAdded(title)),
                Event::Stopped(Stopped::Needs(_)) => Some(NoticeKind::TransferNeedsPlayer(title)),
                Event::Stopped(Stopped::Failed(_)) => Some(NoticeKind::TransferFailed(title)),
                Event::Step(_)
                | Event::Stopped(Stopped::Carrier(_) | Stopped::OriginGone | Stopped::Closed) => {
                    None
                }
            }
        });
        let effects = self.change_transfers(|transfers| transfers.event(id, event));
        // None for an event that came too late, nor while the list tells it.
        if let Some(notice) = notice
            && !effects.is_empty()
        {
            self.tell_of_transfer(id, notice);
        }
        effects
    }

    /// The seconds that a transfer still takes; none until its rate is steady.
    pub fn transfer_remaining(&self, id: TransferId) -> Option<u64> {
        let entry = self.transfers.get(id)?;
        let run = self
            .transfer_runs
            .get(&id)
            .filter(|_| entry.phase == Phase::Copying)?;
        run.rate.remaining_seconds(
            self.now_ms,
            entry.transfer.progress.received,
            entry.transfer.size,
        )
    }

    /// Changes the transfers, which the list then follows.
    pub(super) fn change_transfers(
        &mut self,
        change: impl FnOnce(&mut Transfers) -> Vec<Order>,
    ) -> Vec<Effect> {
        let before = self.listed();
        let orders = change(&mut self.transfers);
        self.follow_list(&before);
        for order in &orders {
            match *order {
                Order::Start(id) | Order::Open(id) => {
                    let resumed = self
                        .transfers
                        .get(id)
                        .filter(|entry| entry.transfer.resumable);
                    let rate = Rate {
                        since_ms: self.now_ms,
                        from: resumed.map_or(0, |entry| entry.transfer.progress.received),
                    };
                    let run = Run {
                        id: self.next_run,
                        rate,
                    };
                    self.next_run = self.next_run.next();
                    self.transfer_runs.insert(id, run);
                }
                Order::Interrupt(id) => {
                    self.transfer_runs.remove(&id);
                }
                Order::Remove(id) => {
                    self.transfer_runs.remove(&id);
                    self.refused_files.remove(&id);
                }
                Order::Record(_) => {}
            }
        }
        orders.into_iter().map(Effect::Transfer).collect()
    }

    /// What was `listed` changed: focus stays on what is still there, or goes to
    /// the next entry, or else to the previous one, and what is open over an
    /// entry that ended closes. An empty list closes, under Import too, and its
    /// row goes.
    pub(super) fn follow_list(&mut self, listed: &[Listed]) {
        let now = self.listed();
        let Some(add) = &mut self.add else {
            return;
        };
        if now.is_empty() {
            add.focus = AddRow::UsbDrive;
        }
        let Some(list) = add.list else {
            return;
        };
        let at = listed.iter().position(|&entry| entry == list.focus);
        let (before, after) = listed.split_at(at.unwrap_or(0));
        let focus = (after.iter().chain(before.iter().rev())).find(|entry| now.contains(entry));
        let Some(&focus) = focus else {
            add.list = None;
            self.dismiss_transfer_dialog();
            return;
        };
        let options = list.options.filter(|_| focus == list.focus);
        self.set_list(Some(List { focus, options }));
        self.settle_transfer_options();
    }

    /// The options of a transfer lose what can no longer be done: focus goes to the first of
    /// the others, and the dialog closes with what it is about.
    pub(super) fn settle_transfer_options(&mut self) {
        let Some(list) = self.add.and_then(|add| add.list) else {
            return;
        };
        let entry = self.listed_transfer(list.focus);
        let actions = entry.map_or(&[][..], |entry| self.transfer_actions(entry));
        let options = list.options.and_then(|option| {
            let kept = actions.iter().find(|&&action| action == option);
            kept.or(actions.first()).copied()
        });
        if options.is_none() || options != list.options {
            self.dismiss_transfer_dialog();
        }
        self.set_list(Some(List { options, ..list }));
    }

    /// Closes the dialog of the page, under quick access or not.
    fn dismiss_transfer_dialog(&mut self) {
        if let Screen::Add { dialog }
        | Screen::QuickAccess {
            over: MenuOver::Add { dialog },
            ..
        } = &mut self.screen
        {
            *dialog = None;
        }
    }

    pub(super) fn close_transfer_options(&mut self) {
        if let Some(Add {
            list: Some(list), ..
        }) = &mut self.add
        {
            list.options = None;
        }
    }

    fn set_list(&mut self, list: Option<List>) {
        if let Some(add) = &mut self.add {
            add.list = list;
        }
    }
}

impl TransferAction {
    fn of(entry: &Entry) -> &'static [Self] {
        match entry.transfer.hold {
            Some(Hold::Paused | Hold::Needs(_) | Hold::Failed(_)) => &[Self::GoOn, Self::Remove],
            None if Transfers::can_pause(entry) => &[Self::Pause, Self::Remove],
            None => &[Self::Remove],
        }
    }
}

/// The next one down or up a list.
pub(super) fn vertical<T: Copy + PartialEq>(
    list: &[T],
    focused: T,
    direction: Direction,
) -> Option<T> {
    matches!(direction, Direction::Up | Direction::Down)
        .then(|| step_in(list, Some(focused), direction))
        .flatten()
}
