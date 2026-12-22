//! The installer: the disk to install the system on, then the installation
//! (`docs/design/lifecycle.md`, "Installation").

use super::{Direction, step_in};
use crate::installation::Disk;

/// A step after the language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Step {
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
    pub(super) fn new(disks: Vec<Disk>) -> Self {
        let mut installer = Self {
            step: Step::Disk,
            chosen: disks.first().cloned(),
            disks,
            focus: None,
        };
        installer.focus = installer.elements().first().copied();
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
    fn elements(&self) -> Vec<Element> {
        match self.step {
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
        if self.step != Step::Disk {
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

    pub(super) fn end(&mut self, installed: bool) {
        self.enter(if installed { Step::Done } else { Step::Failed });
    }

    /// Back from a failure to the choice, with Install focused while there is
    /// a disk; false where B does not lead to a step of these.
    pub(super) fn back(&mut self) -> bool {
        if self.step != Step::Failed {
            return false;
        }
        let present = |chosen: &Disk| self.disks.contains(chosen);
        if !self.chosen.as_ref().is_some_and(present) {
            self.chosen = self.disks.first().cloned();
        }
        self.step = Step::Disk;
        self.focus = self.elements().last().copied();
        true
    }

    fn enter(&mut self, step: Step) {
        self.step = step;
        self.focus = self.elements().first().copied();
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
        }
    }

    #[test]
    fn the_only_disk_is_chosen_without_a_row_to_focus() {
        let mut installer = Installer::new(vec![disk("nvme0n1")]);
        assert_eq!(installer.focus(), Some(Element::Install));
        assert!(!installer.move_focus(Direction::Up));
        assert_eq!(installer.begin(), Some(disk("nvme0n1")));
        installer.progress(40);
        assert_eq!(installer.step(), Step::Installing { percent: 40 });
        assert_eq!(installer.focus(), None);
        assert!(!installer.back(), "a press never stops a write");
        installer.end(true);
        assert_eq!(installer.focus(), Some(Element::PowerOff));
        assert!(!installer.back());
    }

    #[test]
    fn the_choice_and_the_focus_follow_their_disk() {
        let (a, b, c) = (disk("nvme0n1"), disk("nvme1n1"), disk("sda"));
        let mut installer = Installer::new(vec![a.clone(), c.clone()]);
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
    fn a_failure_can_be_tried_again_or_led_back_to_the_choice() {
        let (a, b) = (disk("nvme0n1"), disk("sda"));
        let mut installer = Installer::new(vec![a.clone(), b.clone()]);
        installer.choose(1);
        assert_eq!(installer.begin(), Some(b.clone()));
        installer.set_disks(vec![a.clone()]);
        installer.end(false);
        assert_eq!(installer.focus(), Some(Element::TryAgain));
        assert_eq!(installer.begin(), Some(b), "the disk may be back");
        installer.end(false);
        assert!(installer.back());
        assert_eq!(installer.chosen(), Some(&a));
        assert_eq!(installer.focus(), Some(Element::Install));
    }
}
