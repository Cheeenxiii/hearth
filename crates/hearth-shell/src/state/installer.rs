//! The installer: the disk to install the system on, then the installation
//! (`docs/design/lifecycle.md`, "Installation").

use super::{
    Accepts, Act, Confirm, Dialog, Direction, Effect, MenuOver, NoticeKind, PowerRequest, Screen,
    Shell, Subject, step_in,
};
use crate::first_boot;
use crate::installation::{Disk, Found, Report};
use crate::language::Language;

/// The charge an installation asks for without the charger, in percent.
const MIN_CHARGE: u8 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
    Language,
    /// Which disk to erase; without one large enough, only to power off.
    Disk,
    Installing {
        percent: u8,
    },
    Done,
    Failed,
}

/// What can have the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Element {
    Language(Language),
    /// The row of a disk, by its place in the list.
    Disk(usize),
    Install,
    TryAgain,
    PowerOff,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Installer {
    step: Step,
    disks: Vec<Disk>,
    /// The disk to install on: the first until the player chooses another.
    chosen: Option<Disk>,
    focus: Option<Element>,
}

impl Installer {
    pub(super) fn new(language: Language, found: &Found) -> Self {
        let mut installer = Self {
            step: Step::Language,
            disks: Vec::new(),
            chosen: None,
            focus: Some(Element::Language(language)),
        };
        match found {
            Found::Nothing => {}
            Found::UnderWay(_) => installer.enter(Step::Installing { percent: 0 }),
            Found::Installed => installer.enter(Step::Done),
        }
        installer
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn disks(&self) -> &[Disk] {
        &self.disks
    }

    pub fn chosen(&self) -> Option<&Disk> {
        self.chosen.as_ref()
    }

    pub fn focus(&self) -> Option<Element> {
        self.focus
    }

    /// What the step holds, from top to bottom. A disk that is the only one
    /// is not a choice.
    pub fn elements(&self) -> Vec<Element> {
        match self.step {
            Step::Language => Language::all().map(Element::Language).collect(),
            Step::Disk if self.disks.is_empty() => vec![Element::PowerOff],
            Step::Disk => {
                let choices = if self.disks.len() > 1 {
                    self.disks.len()
                } else {
                    0
                };
                let rows = (0..choices).map(Element::Disk);
                rows.chain([Element::Install]).collect()
            }
            Step::Installing { .. } => Vec::new(),
            Step::Done => vec![Element::PowerOff],
            Step::Failed => vec![Element::TryAgain, Element::PowerOff],
        }
    }

    /// The disks of the console changed. The choice and the focus follow
    /// their disk; an installation under way keeps its own.
    pub(super) fn set_disks(&mut self, disks: Vec<Disk>) {
        let before = std::mem::replace(&mut self.disks, disks);
        if !matches!(self.step, Step::Language | Step::Disk) {
            return;
        }
        let place = |disk: Option<&Disk>| self.disks.iter().position(|other| Some(other) == disk);
        let focus = match self.focus {
            Some(Element::Disk(index)) => place(before.get(index)).map(Element::Disk),
            focus => focus,
        };
        if place(self.chosen.as_ref()).is_none() {
            self.chosen = self.disks.first().cloned();
        }
        let elements = self.elements();
        self.focus = focus
            .filter(|element| elements.contains(element))
            .or(elements.first().copied());
    }

    /// The disk that A on the focus is about.
    fn target(&self) -> Option<&Disk> {
        match self.focus? {
            Element::Disk(index) => self.disks.get(index),
            Element::Install | Element::TryAgain => self.chosen(),
            Element::Language(_) | Element::PowerOff => None,
        }
    }

    /// Whether the disk chosen is still there: another one can have its name.
    fn has_chosen(&self) -> bool {
        self.chosen
            .as_ref()
            .is_some_and(|chosen| self.disks.contains(chosen))
    }

    /// Up or down; false at an end.
    pub(super) fn move_focus(&mut self, direction: Direction) -> bool {
        step_in(&self.elements(), self.focus, direction)
            .inspect(|&element| self.focus = Some(element))
            .is_some()
    }

    /// Chooses the disk of the row `index`.
    pub(super) fn choose(&mut self, index: usize) {
        if let Some(disk) = self.disks.get(index) {
            self.chosen = Some(disk.clone());
        }
    }

    /// Starts the installation on the disk chosen, which it returns.
    pub(super) fn begin(&mut self) -> Option<Disk> {
        let disk = self.chosen.clone()?;
        self.enter(Step::Installing { percent: 0 });
        Some(disk)
    }

    pub(super) fn progress(&mut self, percent: u8) {
        if matches!(self.step, Step::Installing { .. }) {
            self.step = Step::Installing { percent };
        }
    }

    /// Focuses `language`, the current one, in the step that chooses it.
    pub(super) fn focus_language(&mut self, language: Language) {
        if self.step == Step::Language {
            self.focus = Some(Element::Language(language));
        }
    }

    /// Back from the choice of a disk to that of the language, on `language`,
    /// or from a failure to the choice of a disk, with Install focused while
    /// there is one; false where B does nothing.
    pub(super) fn back(&mut self, language: Language) -> bool {
        match self.step {
            Step::Disk => {
                self.step = Step::Language;
                self.focus_language(language);
                return true;
            }
            Step::Failed => {}
            Step::Language | Step::Installing { .. } | Step::Done => return false,
        }
        if !self.has_chosen() {
            self.chosen = self.disks.first().cloned();
        }
        self.step = Step::Disk;
        self.focus = self.elements().last().copied();
        true
    }

    pub(super) fn enter(&mut self, step: Step) {
        self.step = step;
        self.focus = self.elements().first().copied();
    }
}

impl Shell {
    pub(super) fn installing(&self) -> bool {
        self.installer
            .as_ref()
            .is_some_and(|installer| matches!(installer.step, Step::Installing { .. }))
    }

    /// Whether the battery is too low to start an installation.
    pub fn installation_needs_charger(&self) -> bool {
        self.battery()
            .is_some_and(|battery| battery.is_short_of(MIN_CHARGE))
    }

    fn ask_for_charger_to_install(&mut self) -> Vec<Effect> {
        self.notify(NoticeKind::ConnectToInstall, Subject::Battery);
        Vec::new()
    }

    pub(super) fn installer_accepts(&self) -> Accepts {
        let focus = self.installer.as_ref().and_then(Installer::focus);
        match focus {
            Some(Element::Install | Element::TryAgain) if self.installation_needs_charger() => {
                Accepts::Nothing
            }
            Some(element) => Accepts::Installer(element),
            None => Accepts::Nothing,
        }
    }

    /// A dialog that asks to erase a disk that went closes, under quick
    /// access or not.
    pub(super) fn disks_changed(&mut self, disks: Vec<Disk>) {
        let Some(installer) = &mut self.installer else {
            return;
        };
        let (asked, target) = (installer.chosen.clone(), installer.target().cloned());
        installer.set_disks(disks);
        let retargeted = installer.target() != target.as_ref();
        if installer.chosen != asked
            && let Screen::Installer { dialog }
            | Screen::QuickAccess {
                over: MenuOver::Installer { dialog },
                ..
            } = &mut self.screen
        {
            *dialog = None;
        }
        if retargeted {
            self.swallow_accept();
        }
    }

    pub(super) fn installation_reported(&mut self, report: Report) {
        let Some(installer) = &mut self.installer else {
            return;
        };
        match report {
            Report::Progress(percent) => installer.progress(percent),
            Report::Installed => installer.enter(Step::Done),
            Report::Failed => installer.enter(Step::Failed),
        }
    }

    /// Erases the disk chosen, which the player confirmed or tries again. The
    /// battery may have run down while the dialog asked.
    pub(super) fn install(&mut self) -> Vec<Effect> {
        self.screen = Screen::INSTALLER;
        self.stop_repeat();
        if self.installation_needs_charger() {
            return self.ask_for_charger_to_install();
        }
        let disk = self.installer.as_mut().and_then(Installer::begin);
        disk.map(Effect::Install).into_iter().collect()
    }

    pub(super) fn act_installer(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        if self.request_pending() && !matches!(action, Act::Move(_)) {
            return Vec::new();
        }
        let language = self.language();
        let needs_charger = self.installation_needs_charger();
        let Some(installer) = &mut self.installer else {
            return Vec::new();
        };
        match action {
            Act::Move(direction @ (Direction::Up | Direction::Down))
                if installer.move_focus(direction) =>
            {
                Vec::new()
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
            Act::Back if installer.back(language) => {
                self.stop_repeat();
                Vec::new()
            }
            Act::Back => self.boundary(None, false),
            Act::Accept => match installer.focus {
                Some(Element::Language(language)) => {
                    installer.enter(Step::Disk);
                    self.chosen_language = Some(language);
                    self.stop_repeat();
                    vec![
                        Effect::SetLanguage(language),
                        Effect::RecordFirstBoot(first_boot::Step::Language),
                    ]
                }
                Some(Element::Disk(index)) => {
                    installer.choose(index);
                    Vec::new()
                }
                Some(Element::Install | Element::TryAgain) if needs_charger => {
                    self.ask_for_charger_to_install()
                }
                Some(Element::Install) => {
                    self.screen = Screen::Installer {
                        dialog: Some(Dialog::new(Confirm::Install)),
                    };
                    Vec::new()
                }
                Some(Element::TryAgain) if installer.has_chosen() => self.install(),
                // The disk is gone: the player confirms another one.
                Some(Element::TryAgain) => {
                    installer.back(language);
                    self.stop_repeat();
                    Vec::new()
                }
                Some(Element::PowerOff) => self.request(PowerRequest::PowerOff),
                None => Vec::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str) -> Disk {
        Disk {
            name: name.into(),
            model: None,
            size: 512_000_000_000,
            drive: String::new(),
        }
    }

    /// An installer that shows the choice of a disk among `disks`.
    fn choosing(disks: &[Disk]) -> Installer {
        let mut installer = Installer::new(Language::default(), &Found::Nothing);
        installer.set_disks(disks.to_vec());
        installer.enter(Step::Disk);
        installer
    }

    #[test]
    fn the_only_disk_is_chosen_without_a_row_to_focus() {
        let mut installer = choosing(&[disk("nvme0n1")]);
        assert_eq!(installer.focus(), Some(Element::Install));
        assert!(!installer.move_focus(Direction::Up));
        assert_eq!(installer.begin(), Some(disk("nvme0n1")));
        installer.progress(40);
        assert_eq!(installer.step(), Step::Installing { percent: 40 });
        assert_eq!(installer.focus(), None);
        assert!(
            !installer.back(Language::default()),
            "a press never stops a write"
        );
        installer.enter(Step::Done);
        assert_eq!(installer.focus(), Some(Element::PowerOff));
        assert!(!installer.back(Language::default()));
    }

    #[test]
    fn the_choice_and_the_focus_follow_their_disk() {
        let (a, b, c) = (disk("nvme0n1"), disk("nvme1n1"), disk("sda"));
        let mut installer = choosing(&[a.clone(), c.clone()]);
        assert_eq!(installer.focus(), Some(Element::Disk(0)));
        assert!(installer.move_focus(Direction::Down));
        installer.choose(1);
        installer.set_disks(vec![a.clone(), b, c.clone()]);
        assert_eq!(installer.focus(), Some(Element::Disk(2)));
        assert_eq!(installer.chosen(), Some(&c));

        installer.set_disks(vec![a.clone()]);
        assert_eq!(installer.chosen(), Some(&a));
        assert_eq!(installer.focus(), Some(Element::Install));
        installer.set_disks(Vec::new());
        assert_eq!(installer.chosen(), None);
        assert_eq!(installer.focus(), Some(Element::PowerOff));
        assert_eq!(installer.begin(), None);
        installer.set_disks(vec![a]);
        assert_eq!(installer.focus(), Some(Element::Install));
    }

    #[test]
    fn a_failure_can_be_tried_again_on_the_same_disk_or_led_back_to_the_choice() {
        let (a, b) = (disk("nvme0n1"), disk("sda"));
        let mut installer = choosing(&[a.clone(), b.clone()]);
        installer.choose(1);
        assert_eq!(installer.begin(), Some(b.clone()));
        installer.enter(Step::Failed);
        assert_eq!(installer.focus(), Some(Element::TryAgain));
        assert!(installer.has_chosen());
        assert_eq!(installer.begin(), Some(b.clone()));
        installer.set_disks(vec![a.clone()]);
        installer.enter(Step::Failed);
        assert!(!installer.has_chosen());
        installer.set_disks(vec![a.clone(), Disk { size: 1, ..b }]);
        assert!(!installer.has_chosen(), "another one of its name");
        assert!(installer.back(Language::default()));
        assert_eq!(installer.chosen(), Some(&a));
        assert_eq!(installer.focus(), Some(Element::Install));
    }
}
