//! The page "Add": the places games come from, and the list of the transfers
//! under way (`docs/design/content.md`, "Add").

use hearth_library::{Hold, Need, Place, Transfer, TransferId};

use super::transfers::{Entry, Event, Order, Phase, Rate, Run, RunId, Stopped, Transfers};
use super::{
    Accepts, Act, Confirm, Dialog, Direction, Effect, MenuOver, NoticeKind, Screen, Shell, Subject,
    step_in,
};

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
        let actions = entry.map_or(&[][..], TransferAction::of);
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
                None => return self.open_import(),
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
        self.set_list(Some(List {
            options: None,
            ..list
        }));
        if action == TransferAction::GoOn
            && let Some(effects) = self.choose_other_files(id)
        {
            return effects;
        }
        self.change_transfers(|transfers| match action {
            TransferAction::GoOn => transfers.resume(id),
            TransferAction::Pause => transfers.pause(id),
            TransferAction::Remove => transfers.remove(id),
        })
    }

    /// The player confirmed the removal of the focused transfer.
    pub(super) fn remove_transfer(&mut self) -> Vec<Effect> {
        match self.listed_focus() {
            Some(Listed::Transfer(id)) => self.change_transfers(|transfers| transfers.remove(id)),
            Some(Listed::Import) | None => Vec::new(),
        }
    }

    pub(super) fn keep_transfers(&mut self, kept: Vec<Transfer>) -> Vec<Effect> {
        let connected = self.drives.connected();
        let found = self.import.found_on_drives();
        self.change_transfers(|transfers| {
            transfers.keep(kept, |transfer, need| match need {
                Need::GamesDrive => {
                    matches!(transfer.place, Place::Drive(id) if connected.contains(&id))
                }
                Need::Drive => found.iter().any(|found| found.has_origin_of(transfer)),
                Need::OtherFiles => false,
            })
        })
    }

    pub(super) fn add_transfer(&mut self, transfer: Transfer) -> Vec<Effect> {
        let id = transfer.id;
        let mut effects = self.change_transfers(|transfers| transfers.add(transfer));
        effects.extend(self.program_asked(id));
        effects.extend(self.read_free_space_again());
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
                Event::Step(_) | Event::Stopped(Stopped::Carrier(_) | Stopped::OriginGone) => None,
            }
        });
        let mut effects = self.change_transfers(|transfers| transfers.event(id, event));
        let goes_on = event != Event::Done
            && (self.transfers.get(id)).is_some_and(|entry| entry.transfer.hold.is_none());
        // None for an event that came too late, nor while the list tells it.
        if let Some(notice) = notice
            && !effects.is_empty()
            && !goes_on
            && !(self.add_open() && self.transfers_open())
        {
            self.notify(notice, Subject::Transfer(id));
        }
        if event == Event::Done {
            effects.extend(self.read_free_space_again());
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
                Order::Start(id) => {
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
        let actions = self.listed_transfer(focus).map(TransferAction::of);
        let options = list
            .options
            .filter(|_| focus == list.focus)
            .and_then(|option| {
                let actions = actions?;
                let kept = actions.iter().find(|&&action| action == option);
                kept.or(actions.first()).copied()
            });
        if options.is_none() {
            self.dismiss_transfer_dialog();
        }
        self.set_list(Some(List { focus, options }));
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
    /// What can be done with a transfer, the likeliest first.
    pub fn of(entry: &Entry) -> &'static [Self] {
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
