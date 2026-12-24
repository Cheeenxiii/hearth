//! The page "Add": the places games come from, and the list of the transfers
//! under way (`docs/design/content.md`, "Add").

use super::{Accepts, Act, Direction, Effect, MenuOver, Screen, Shell};

/// A row of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AddRow {
    /// Opens the list, while it holds a transfer.
    Transfers,
    /// Opens Import.
    UsbDrive,
}

/// The page while it is open, under Import or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Add {
    focus: AddRow,
    /// Whether the list of the transfers shows in place of the rows.
    list: bool,
}

impl Shell {
    /// Whether the page or its list shows, under quick access or not.
    pub fn add_open(&self) -> bool {
        matches!(
            self.screen,
            Screen::Add
                | Screen::QuickAccess {
                    over: MenuOver::Add,
                    ..
                }
        )
    }

    /// Whether the list of the transfers is open on the page.
    pub fn transfers_open(&self) -> bool {
        self.add.is_some_and(|add| add.list)
    }

    pub fn add_rows(&self) -> &'static [AddRow] {
        if self.import.copying().is_some() {
            &[AddRow::Transfers, AddRow::UsbDrive]
        } else {
            &[AddRow::UsbDrive]
        }
    }

    /// The focused row; none while the page is closed or shows its list.
    pub fn add_focus(&self) -> Option<AddRow> {
        self.add.filter(|add| !add.list).map(|add| add.focus)
    }

    pub(super) fn open_add(&mut self) {
        self.add = self
            .add_rows()
            .first()
            .map(|&focus| Add { focus, list: false });
        self.screen = Screen::Add;
    }

    pub(super) fn add_accepts(&self) -> Accepts {
        self.add_focus().map_or(Accepts::Transfer, Accepts::AddRow)
    }

    pub(super) fn act_add(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        let rows = self.add_rows();
        let Some(add) = &mut self.add else {
            return Vec::new();
        };
        match action {
            Act::Back if add.list => add.list = false,
            Act::Back => self.screen = Screen::HOME,
            Act::Accept if add.list => return self.open_import(),
            Act::Accept => match add.focus {
                AddRow::Transfers => add.list = true,
                AddRow::UsbDrive => return self.open_import(),
            },
            Act::Move(direction) => {
                let next = (!add.list)
                    .then(|| super::step_in(rows, Some(add.focus), direction))
                    .flatten();
                match next {
                    Some(row) if matches!(direction, Direction::Up | Direction::Down) => {
                        add.focus = row;
                    }
                    _ => return self.boundary(Some(direction), repeat),
                }
            }
        }
        Vec::new()
    }

    /// The last transfer ended: the list closes, under Import too, and its row
    /// goes.
    pub(super) fn close_transfers(&mut self) {
        if let Some(add) = &mut self.add {
            *add = Add {
                focus: AddRow::UsbDrive,
                list: false,
            };
        }
    }
}
