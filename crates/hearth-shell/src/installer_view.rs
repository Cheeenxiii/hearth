//! The part of the view that shows the installer.

use cxx_qt_lib::{QList, QString, QVariant};

use crate::bridge::controller::ffi;
use crate::controller::{ShellController, bytes, optional_index};
use crate::first_boot_view::{map, variants};
use crate::installation::Disk;
use crate::state::Shell;
use crate::state::installer::{Element, Installer, Step};

#[derive(Clone, PartialEq)]
pub struct InstallerView {
    open: bool,
    step: ffi::InstallerStep,
    focus: i32,
    disks: Vec<Disk>,
    chosen: i32,
    percent: i32,
    needs_charger: bool,
}

impl InstallerView {
    pub fn of(shell: &Shell) -> Self {
        let Some(installer) = shell.installer() else {
            return Self {
                open: false,
                step: ffi::InstallerStep::InstallerLanguage,
                focus: -1,
                disks: Vec::new(),
                chosen: -1,
                percent: 0,
                needs_charger: false,
            };
        };
        let disks = installer.disks();
        let chosen = installer.chosen();
        Self {
            open: true,
            step: match installer.step() {
                Step::Language => ffi::InstallerStep::InstallerLanguage,
                Step::Disk if disks.is_empty() => ffi::InstallerStep::InstallerNoDisk,
                Step::Disk => ffi::InstallerStep::InstallerDisk,
                Step::Installing { .. } => ffi::InstallerStep::InstallerWriting,
                Step::Done => ffi::InstallerStep::InstallerDone,
                Step::Failed => ffi::InstallerStep::InstallerFailed,
            },
            focus: focus(installer),
            chosen: optional_index(disks.iter().position(|disk| Some(disk) == chosen)),
            disks: disks.to_vec(),
            percent: match installer.step() {
                Step::Installing { percent } => percent.into(),
                _ => 0,
            },
            needs_charger: shell.installation_needs_charger(),
        }
    }
}

/// The only disk is a row that never has the focus.
fn focus(installer: &Installer) -> i32 {
    optional_index(match installer.focus() {
        Some(Element::Install) => Some(installer.disks().len()),
        focus => installer
            .elements()
            .iter()
            .position(|&element| Some(element) == focus),
    })
}

impl ShellController {
    pub(crate) fn installer_open(&self) -> bool {
        self.installer_view().open
    }

    pub(crate) fn installer_step(&self) -> ffi::InstallerStep {
        self.installer_view().step
    }

    pub(crate) fn installer_focus(&self) -> i32 {
        self.installer_view().focus
    }

    pub(crate) fn installer_disks(&self) -> QList<QVariant> {
        variants(self.installer_view().disks.iter().map(|disk| {
            let model = disk.model.as_deref().unwrap_or_default();
            map([
                ("model", QVariant::from(&QString::from(model))),
                ("size", QVariant::from(&bytes(disk.size))),
            ])
        }))
    }

    pub(crate) fn installer_chosen(&self) -> i32 {
        self.installer_view().chosen
    }

    pub(crate) fn installer_percent(&self) -> i32 {
        self.installer_view().percent
    }

    pub(crate) fn installation_needs_charger(&self) -> bool {
        self.installer_view().needs_charger
    }
}
