//! The part of the view that shows the connected controllers, their page, their
//! test and the choice of the players' order (`docs/design/content.md`,
//! "Controllers" and "Controller pages").

use cxx_qt_lib::{QList, QMap, QMapPair_QString_QVariant, QString, QStringList, QVariant};
use hearth_design::bridge::ControllerButton;
use hearth_games::ButtonMarks;

use crate::bridge::controller::ffi;
use crate::controller::{ShellController, button_labels, index, map, maps, string_list};
use crate::state::{Controller, ControllerRow, Shell, TestAxis, TestButton};

/// The buttons that a test shows, with what the view calls them.
const BUTTONS: [(TestButton, ControllerButton); 14] = [
    (TestButton::South, ControllerButton::BottomButton),
    (TestButton::East, ControllerButton::RightButton),
    (TestButton::North, ControllerButton::TopButton),
    (TestButton::West, ControllerButton::LeftButton),
    (TestButton::L1, ControllerButton::L1Button),
    (TestButton::R1, ControllerButton::R1Button),
    (TestButton::L3, ControllerButton::L3Button),
    (TestButton::R3, ControllerButton::R3Button),
    (TestButton::Select, ControllerButton::SelectButton),
    (TestButton::Start, ControllerButton::StartButton),
    (TestButton::DpadUp, ControllerButton::DpadUpButton),
    (TestButton::DpadDown, ControllerButton::DpadDownButton),
    (TestButton::DpadLeft, ControllerButton::DpadLeftButton),
    (TestButton::DpadRight, ControllerButton::DpadRightButton),
];

#[derive(Clone, PartialEq)]
pub struct ControllersView {
    unpaired: Vec<ConnectedView>,
    /// The one of the focused row, or that its device is.
    focused: Option<ConnectedView>,
    page_rows: Vec<ControllerRow>,
    /// The game to close before a test, and whether it is closing.
    blocker: Option<(usize, bool)>,
    /// How many players take a number, while they do.
    order_len: usize,
    /// The names of the controllers that took theirs.
    order: Vec<String>,
}

#[derive(Clone, PartialEq)]
struct ConnectedView {
    player: u32,
    name: String,
    battery: Option<u8>,
    marks: ButtonMarks,
}

impl ControllersView {
    pub fn of(shell: &Shell) -> Self {
        let connected = |controller: &Controller| ConnectedView {
            player: controller.number,
            name: controller.name.clone(),
            battery: shell.battery_of(controller),
            marks: controller.marks,
        };
        Self {
            unpaired: shell.unpaired_controllers().map(connected).collect(),
            focused: shell.focused_controller().map(connected),
            page_rows: shell.controller_rows(),
            blocker: shell.test_blocked_by(),
            order_len: shell.order_len(),
            order: shell
                .new_order()
                .map(|controller| controller.name.clone())
                .collect(),
        }
    }
}

impl ConnectedView {
    fn entries(&self) -> [(&'static str, QVariant); 4] {
        [
            ("player", QVariant::from(&self.player)),
            ("name", QVariant::from(&QString::from(self.name.as_str()))),
            (
                "battery",
                QVariant::from(&self.battery.map_or(-1, i32::from)),
            ),
            ("labels", QVariant::from(&button_labels(self.marks).repr)),
        ]
    }
}

pub fn controller_page_row(row: ControllerRow) -> ffi::ControllerPageRow {
    match row {
        ControllerRow::Test => ffi::ControllerPageRow::TestButtonsRow,
        ControllerRow::Forget => ffi::ControllerPageRow::ForgetDeviceRow,
    }
}

impl ShellController {
    pub(crate) fn unpaired_controllers(&self) -> QList<QVariant> {
        maps(
            self.controllers_view()
                .unpaired
                .iter()
                .map(ConnectedView::entries),
        )
    }

    pub(crate) fn controller_page_rows(&self) -> QList<i32> {
        let rows = self.controllers_view().page_rows.iter();
        rows.map(|&row| controller_page_row(row).repr)
            .collect::<Vec<_>>()
            .into()
    }

    pub(crate) fn focused_controller(&self) -> QMap<QMapPair_QString_QVariant> {
        let focused = self.controllers_view().focused.as_ref();
        focused.map_or_else(QMap::default, |controller| map(controller.entries()))
    }

    pub(crate) fn test_blocker(&self) -> i32 {
        let blocker = self.controllers_view().blocker;
        blocker.map_or(-1, |(game, _)| index(game))
    }

    pub(crate) fn test_blocker_closes(&self) -> bool {
        let blocker = self.controllers_view().blocker;
        blocker.is_some_and(|(_, closes)| closes)
    }

    pub(crate) fn player_order_length(&self) -> i32 {
        index(self.controllers_view().order_len)
    }

    pub(crate) fn player_order(&self) -> QStringList {
        string_list(self.controllers_view().order.iter().map(String::as_str))
    }

    pub(crate) fn test_held(&self) -> QList<i32> {
        let held = self.tested().map(|test| {
            BUTTONS
                .iter()
                .filter(|&&(button, _)| test.holds(button))
                .map(|(_, shown)| shown.repr)
                .collect::<Vec<_>>()
        });
        held.unwrap_or_default().into()
    }

    pub(crate) fn test_axes(&self) -> QList<i32> {
        let value = |axis| self.tested().map_or(0, |test| i32::from(test.axis(axis)));
        vec![
            value(TestAxis::LeftX),
            -value(TestAxis::LeftY),
            value(TestAxis::RightX),
            -value(TestAxis::RightY),
            value(TestAxis::L2),
            value(TestAxis::R2),
        ]
        .into()
    }
}
