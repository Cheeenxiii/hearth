//! The part of the view that shows the console being set up: the first boot,
//! the clock, the time zones and the controllers.

use cxx_qt_lib::{QList, QString, QStringList, QVariant};

use tracing::error;

use crate::bridge::controller::ffi;
use crate::clock::{self, City, Region};
use crate::controller::{
    QVariantMap, ShellController, count, index, interface_size, language_index, list,
    optional_index,
};
use crate::language::Language;
use crate::settings::{HourCycle, UiScale};
use crate::state::{
    ClockRow, Connection, Field, FirstBoot, GamesButton, ProfileElement, Shell, Step,
};

#[derive(Clone, PartialEq)]
pub struct FirstBootView {
    pub open: bool,
    pub step: ffi::FirstBootStep,
    pub focus: i32,
    pub games: i32,
    pub help: bool,
    pub controllers: Vec<ControllerView>,
    pub time_zone: String,
    pub twelve_hour: bool,
    pub zone_regions: Vec<Region>,
    pub zone_region: i32,
    pub zone_cities: Vec<City>,
    pub zone_city: i32,
    pub zone_current_city: i32,
    pub edited_field: ffi::ClockField,
    pub edited_values: Vec<i32>,
}

#[derive(Clone, PartialEq)]
pub struct ControllerView {
    player: i32,
    name: String,
    connection: ffi::ControllerConnection,
    responds: bool,
}

impl FirstBootView {
    pub fn of(shell: &Shell) -> Self {
        let first_boot = shell.first_boot();
        let lists = shell.zone_lists();
        let editor = shell.editor();
        Self {
            open: first_boot.is_some(),
            step: first_boot.map_or(ffi::FirstBootStep::LanguageStep, |first_boot| {
                step(first_boot.step())
            }),
            focus: first_boot.map_or(-1, |first_boot| focus(shell, first_boot)),
            games: index(shell.import().new_games()),
            help: first_boot.is_some_and(FirstBoot::help),
            controllers: shell
                .controllers()
                .as_slice()
                .iter()
                .map(|controller| ControllerView {
                    player: count(controller.number),
                    name: controller.name.clone(),
                    connection: connection(controller.connection),
                    responds: first_boot
                        .is_some_and(|first_boot| first_boot.responds(controller.id)),
                })
                .collect(),
            time_zone: shell.time_zone().to_owned(),
            twelve_hour: shell.hour_cycle() == HourCycle::Twelve,
            zone_regions: lists.map_or_else(Vec::new, |lists| lists.regions().collect()),
            zone_region: lists.map_or(-1, |lists| index(lists.region())),
            zone_cities: lists.map_or_else(Vec::new, |lists| lists.cities().to_vec()),
            zone_city: optional_index(lists.and_then(|lists| lists.city())),
            zone_current_city: optional_index(lists.and_then(|lists| lists.current_city())),
            edited_field: editor.map_or(ffi::ClockField::NoField, |editor| match editor.field {
                Field::Day => ffi::ClockField::DayField,
                Field::Month => ffi::ClockField::MonthField,
                Field::Year => ffi::ClockField::YearField,
                Field::Hour => ffi::ClockField::HourField,
                Field::Minute => ffi::ClockField::MinuteField,
            }),
            edited_values: editor.map_or_else(Vec::new, |editor| {
                vec![
                    editor.date.day.into(),
                    editor.date.month.into(),
                    editor.date.year,
                    editor.time.hour.into(),
                    editor.time.minute.into(),
                ]
            }),
        }
    }

    /// As it follows `before`: what closes keeps its content while it fades
    /// out.
    pub fn after(mut self, before: &Self) -> Self {
        if !self.open {
            self.step = before.step;
            self.games = before.games;
        }
        if self.zone_region < 0 {
            self.zone_regions.clone_from(&before.zone_regions);
        }
        if self.zone_city < 0 {
            self.zone_cities.clone_from(&before.zone_cities);
            self.zone_current_city = before.zone_current_city;
        }
        self
    }
}

fn step(step: Step) -> ffi::FirstBootStep {
    match step {
        Step::Language => ffi::FirstBootStep::LanguageStep,
        Step::Controller => ffi::FirstBootStep::ControllerStep,
        Step::DateAndTime => ffi::FirstBootStep::DateAndTimeStep,
        Step::InterfaceSize => ffi::FirstBootStep::InterfaceSizeStep,
        Step::Profile => ffi::FirstBootStep::ProfileStep,
        Step::Games => ffi::FirstBootStep::GamesStep,
    }
}

fn focus(shell: &Shell, first_boot: &FirstBoot) -> i32 {
    match first_boot.step() {
        Step::Language => language_index(first_boot.language()),
        Step::Controller => {
            let controllers = shell.controllers();
            let focused = first_boot.controller(controllers);
            optional_index(controllers.ids().iter().position(|&id| Some(id) == focused))
        }
        Step::DateAndTime => optional_index(
            ClockRow::ALL
                .iter()
                .position(|&row| row == first_boot.clock_row()),
        ),
        Step::InterfaceSize => optional_index(
            UiScale::ALL
                .iter()
                .position(|&scale| scale == first_boot.ui_scale()),
        ),
        Step::Profile => optional_index(
            ProfileElement::ALL
                .iter()
                .position(|&element| element == first_boot.profile_element()),
        ),
        Step::Games => {
            let games = shell.import().new_games();
            let focused = first_boot.games_button(games);
            optional_index(
                GamesButton::shown(games)
                    .iter()
                    .position(|&button| button == focused),
            )
        }
    }
}

fn connection(connection: Connection) -> ffi::ControllerConnection {
    match connection {
        Connection::Unknown => ffi::ControllerConnection::UnknownConnection,
        Connection::BuiltIn => ffi::ControllerConnection::BuiltIn,
        Connection::Usb => ffi::ControllerConnection::Usb,
        Connection::Bluetooth => ffi::ControllerConnection::Bluetooth,
        Connection::Remote => ffi::ControllerConnection::Remote,
        Connection::Guest => ffi::ControllerConnection::Guest,
    }
}

fn region(region: Region) -> ffi::ZoneRegion {
    match region {
        Region::Africa => ffi::ZoneRegion::Africa,
        Region::America => ffi::ZoneRegion::America,
        Region::Antarctica => ffi::ZoneRegion::Antarctica,
        Region::Asia => ffi::ZoneRegion::Asia,
        Region::Atlantic => ffi::ZoneRegion::Atlantic,
        Region::Australia => ffi::ZoneRegion::Australia,
        Region::Europe => ffi::ZoneRegion::Europe,
        Region::Indian => ffi::ZoneRegion::Indian,
        Region::Pacific => ffi::ZoneRegion::Pacific,
        Region::Utc => ffi::ZoneRegion::UtcRegion,
    }
}

pub(crate) fn map<const N: usize>(entries: [(&str, QVariant); N]) -> QVariantMap {
    let mut map = QVariantMap::default();
    for (key, value) in entries {
        map.insert(QString::from(key), value);
    }
    map
}

fn city(city: &City) -> QVariantMap {
    map([
        ("name", QVariant::from(&QString::from(city.name.as_str()))),
        ("offset", QVariant::from(&city.offset_minutes)),
    ])
}

pub(crate) fn variants(maps: impl Iterator<Item = QVariantMap>) -> QList<QVariant> {
    let mut list = QList::default();
    for map in maps {
        list.append(QVariant::from(&map));
    }
    list
}

impl ShellController {
    pub(crate) fn first_boot_open(&self) -> bool {
        self.first_boot_view().open
    }

    pub(crate) fn first_boot_step(&self) -> ffi::FirstBootStep {
        self.first_boot_view().step
    }

    pub(crate) fn first_boot_focus(&self) -> i32 {
        self.first_boot_view().focus
    }

    pub(crate) fn first_boot_games(&self) -> i32 {
        self.first_boot_view().games
    }

    pub(crate) fn first_boot_help(&self) -> bool {
        self.first_boot_view().help
    }

    pub(crate) fn first_boot_steps(&self) -> i32 {
        index(Step::ALL.len())
    }

    pub(crate) fn interface_sizes(&self) -> QList<i32> {
        list(UiScale::ALL.iter().map(|&scale| interface_size(scale).repr))
    }

    pub(crate) fn languages(&self) -> QStringList {
        let mut names = QList::default();
        for language in Language::all() {
            names.append(QString::from(language.name()));
        }
        QStringList::from(&names)
    }

    pub(crate) fn controllers(&self) -> QList<QVariant> {
        variants(self.first_boot_view().controllers.iter().map(|controller| {
            map([
                ("player", QVariant::from(&controller.player)),
                (
                    "name",
                    QVariant::from(&QString::from(controller.name.as_str())),
                ),
                ("connection", QVariant::from(&controller.connection.repr)),
                ("responds", QVariant::from(&controller.responds)),
            ])
        }))
    }

    pub(crate) fn time_zone(&self) -> QString {
        QString::from(self.first_boot_view().time_zone.as_str())
    }

    pub(crate) fn twelve_hour(&self) -> bool {
        self.first_boot_view().twelve_hour
    }

    pub(crate) fn zone_regions(&self) -> QList<i32> {
        list(
            self.first_boot_view()
                .zone_regions
                .iter()
                .map(|&shown| region(shown).repr),
        )
    }

    pub(crate) fn zone_region(&self) -> i32 {
        self.first_boot_view().zone_region
    }

    pub(crate) fn zone_cities(&self) -> QList<QVariant> {
        variants(self.first_boot_view().zone_cities.iter().map(city))
    }

    pub(crate) fn zone_city(&self) -> i32 {
        self.first_boot_view().zone_city
    }

    pub(crate) fn zone_current_city(&self) -> i32 {
        self.first_boot_view().zone_current_city
    }

    pub(crate) fn city_of(&self, time_zone: &QString, day: i64) -> QVariantMap {
        let id = time_zone.to_string();
        match clock::city(self.language(), &id, day) {
            Ok(found) => city(&found),
            Err(error) => {
                error!(id, %error, "cannot name a time zone");
                QVariantMap::default()
            }
        }
    }

    pub(crate) fn edited_field(&self) -> ffi::ClockField {
        self.first_boot_view().edited_field
    }

    pub(crate) fn edited_values(&self) -> QList<i32> {
        list(self.first_boot_view().edited_values.iter().copied())
    }
}
