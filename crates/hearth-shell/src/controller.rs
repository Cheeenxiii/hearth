//! The QObject between the state machine and Qt.
//!
//! [`ShellController`] owns the [`Shell`] on the GUI thread. Every input,
//! from the compositor, the keyboard, the clock, the view's layout or the
//! game supervisor, goes through [`ShellController::handle`], which runs
//! the returned effects in order: game and power effects go to the
//! supervisor, display effects are signals that the C++ host
//! (`cpp/shell_host.h`) turns into protocol requests and window changes
//! once `handle` has returned.
//! The view reads read-only properties and the title list model, and holds
//! no state of its own.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_channel::Sender;
use cxx::UniquePtr;
use cxx_qt::CxxQtType;
use cxx_qt_lib::{
    ItemDataRole, QByteArray, QHash, QHashPair_i32_QByteArray, QList, QMap,
    QMapPair_QString_QVariant, QString, QStringList, QUrl, QVariant,
};
use hearth_design::avatars::{self, COLLECTIONS};
use hearth_design::bridge::ControllerButton;
use hearth_design::text_entry::{self, HardwareKey, TextEntryView, Typed};
use hearth_games::{
    ButtonLayout, ButtonMarks, ButtonPlaces, GameButton as ConsoleButton, GameId, Picture,
    Position, SaveError, SeenButtons, Surround, SystemId,
};
use hearth_library::{
    Addition, Candidate, Carrier, FoundRecipe, Game, Hold, Need, NotImported, Play, Profile,
    ProfileName, Reason, TransferFailure,
};
use hearth_recipe::{Build, Kind, Recipe};
use hearth_wireless::{bluetooth, network};
use tracing::{debug, error, info};

use crate::about::About;
use crate::audio::VolumeSender;
use crate::backlight::BrightnessCommand;
use crate::clock::{self, time_zones};
use crate::controllers_view::{ControllersView, controller_page_row};
use crate::covers;
use crate::devices_view::DevicesView;
use crate::drawing::{Drawing, Tone};
use crate::drives::DriveId;
use crate::drives_view::DrivesView;
use crate::first_boot_view::FirstBootView;
use crate::hid::Link;
use crate::importer::{self, Found};
use crate::input::{self, DisplayInfo, GameButton, RawAxis, RawButton, ShellAction, SystemKey};
use crate::installer_view::InstallerView;
use crate::keymap;
use crate::language::Language;
use crate::logind::PowerCommand;
use crate::network_view::NetworkView;
use crate::recipes;
use crate::settings::{ConfirmButton, LayoutChoice, UiScale};
use crate::sounds::SoundSender;
use crate::state::{
    self, AddRow, Battery, ButtonsFocus, ButtonsPage, Charge, Configuration, Confirm, Connection,
    ControllerEvent, ControllerTest, Copying, DestinationPage, DetailsRow, Dialog, Display,
    DisplayEvent, DisplayName, Edited, Effect, Element, Entry, GameButtons, GameOption, GamePage,
    HomeView, Identity, ImportStep, Input, KeyboardEvent, Level, LibraryTab, Light, LightChange,
    List, Listed, MenuEntry, MenuOver, Milestone, Mode, NetworkRow, Notice, NoticeKind, NoticeTone,
    OnlineSearch, Origin, Outcome, Phase, Place, PowerRequest, ProfileRow, ProfilesPlace, Progress,
    Prompt, RecipeRefusal, RecipeRow, ResetButton, Screen, Section, SettingsRow, Shell, Side,
    SoundOutput, Step, Stop, Subject, Supply, SupplyFrom, SystemButton, TestEvent, TextSubject,
    Touch, TransferAction, TransferOrder, UpdateStep, Warning,
};
use crate::storage;
use crate::storage_view::StorageView;
use crate::supervisor::Command;
use crate::transfers;
use crate::updates::{self, Failure};
use hearth_system::service;

pub use crate::bridge::controller::ShellController;
use crate::bridge::controller::ffi;

/// Roles of the title list model, from `Qt::UserRole`.
const ROLES: [&str; 6] = ["game", "name", "app", "cover", "playSeconds", "lastPlayed"];

/// What runs the effects outside the interface.
pub struct Services {
    /// Games, the inhibitor and the settings.
    pub supervisor: Sender<Command>,
    pub power: Sender<PowerCommand>,
    pub volume: VolumeSender,
    pub sounds: SoundSender,
    pub brightness: Sender<BrightnessCommand>,
    pub language: Sender<Language>,
    pub clock: Sender<clock::Request>,
    pub importer: Sender<importer::Command>,
    pub storage: Sender<storage::Command>,
    pub transfers: Sender<transfers::Command>,
    pub recipes: Sender<recipes::Command>,
    pub updates: Sender<updates::Command>,
    /// The name of the disk to install the system on.
    pub installer: Sender<String>,
    pub bluetooth: Sender<bluetooth::Command>,
    pub network: Sender<network::Command>,
}

pub struct ShellControllerRust {
    shell: Shell,
    /// What the properties show, as last published.
    view: View,
    /// The game at each row of the title list, as Qt's views know it.
    rows: Vec<usize>,
    services: Services,
    /// The open games that the library was last told of.
    open_games: Option<Vec<GameId>>,
    /// Read once: none of it changes while the shell runs.
    about: About,
    /// Where the files of the pictures of profiles are.
    avatars: PathBuf,
    text_entry: UniquePtr<TextEntryView>,
    program_keyboard: UniquePtr<TextEntryView>,
}

impl ShellControllerRust {
    /// Tells the library which games are open: it changes nothing of them.
    fn tell_open_games(&mut self) {
        let open = self.shell.transfers().open();
        if open != self.open_games.as_deref() {
            self.open_games = open.map(<[_]>::to_vec);
            let command = importer::Command::GamesOpen(self.open_games.clone());
            if self.services.importer.try_send(command).is_err() {
                error!("nothing changes the games any more");
            }
        }
    }

    fn publish_text_entry(&mut self) {
        if let Some(view) = self.text_entry.as_mut() {
            view.publish(self.shell.text_entry().map(|(_, entry)| entry));
        }
        if let Some(view) = self.program_keyboard.as_mut() {
            view.publish(self.shell.program_keyboard());
        }
    }
}

impl cxx_qt::Constructor<(ffi::ShellSetup,)> for ShellController {
    type NewArguments = (ffi::ShellSetup,);
    type BaseArguments = ();
    type InitializeArguments = ();

    fn route_arguments(
        arguments: (ffi::ShellSetup,),
    ) -> (
        Self::NewArguments,
        Self::BaseArguments,
        Self::InitializeArguments,
    ) {
        (arguments, (), ())
    }

    fn new((setup,): (ffi::ShellSetup,)) -> ShellControllerRust {
        *setup.state
    }
}

impl ShellController {
    /// `avatars` is the directory of the pictures of profiles.
    pub fn create(shell: Shell, services: Services, avatars: PathBuf) -> UniquePtr<Self> {
        ffi::new_shell_controller(ffi::ShellSetup {
            state: Box::new(ShellControllerRust {
                view: View::of(&shell),
                rows: shell.titles(),
                shell,
                services,
                open_games: Some(Vec::new()),
                about: About::read(),
                text_entry: TextEntryView::create(),
                program_keyboard: TextEntryView::create(),
                avatars,
            }),
        })
    }

    /// Feeds one input, at `now_ms`, to the state machine, publishes what
    /// changed and runs the effects in order.
    pub fn handle(mut self: Pin<&mut Self>, now_ms: u64, input: Input) {
        let effects = self.as_mut().rust_mut().shell.handle(now_ms, input);
        self.as_mut().update_rows();
        if self.shell.element_pressed() {
            self.as_mut().element_pressed();
        }
        let view = View::of(&self.shell).after(&self.view);
        let before = std::mem::replace(&mut self.as_mut().rust_mut().view, view);
        self.as_mut().publish(&before);
        self.as_mut().rust_mut().publish_text_entry();
        self.as_mut().request_game_buttons(&before);
        if let Some(sound) = self.shell.sound()
            && self.services.sounds.send(sound).is_err()
        {
            error!("nothing plays the interface sounds any more");
        }
        self.as_mut().rust_mut().tell_open_games();
        for effect in effects {
            self.as_mut().run(effect);
        }
        self.schedule_tick();
    }

    /// Brings the title list to the order of the library's tabs: Qt's views must
    /// know of a row before and after it comes or goes.
    fn update_rows(mut self: Pin<&mut Self>) {
        let rows = self.shell.titles();
        if rows == self.rows {
            return;
        }
        for row in (0..self.rows.len()).rev() {
            if !rows.contains(&self.rows[row]) {
                self.as_mut().take_row(row);
            }
        }
        for (row, game) in rows.into_iter().enumerate() {
            if self.rows.get(row) == Some(&game) {
                continue;
            }
            if let Some(moved) = self.rows.iter().position(|&listed| listed == game) {
                self.as_mut().take_row(moved);
            }
            let list = ffi::QModelIndex::default();
            self.as_mut()
                .begin_insert_rows(&list, index(row), index(row));
            self.as_mut().rust_mut().rows.insert(row, game);
            self.as_mut().end_insert_rows();
        }
    }

    fn take_row(mut self: Pin<&mut Self>, row: usize) {
        let list = ffi::QModelIndex::default();
        self.as_mut()
            .begin_remove_rows(&list, index(row), index(row));
        self.as_mut().rust_mut().rows.remove(row);
        self.as_mut().end_remove_rows();
    }

    /// The first screen shows its first frame: the shell has started.
    pub(crate) fn started(&self) {
        service::notify_ready();
        self.ask_updates(updates::Command::Started);
    }

    /// Feeds an input that happens now.
    pub fn handle_now(self: Pin<&mut Self>, input: Input) {
        self.handle(input::now_ms(), input);
    }

    /// Asks for the buttons the open game is to see, where they differ from
    /// `before`.
    fn request_game_buttons(mut self: Pin<&mut Self>, before: &View) {
        for (marks, seen) in changed_buttons(before.game_buttons, self.view.game_buttons) {
            self.as_mut()
                .game_buttons_requested(button_labels(marks), &seen_values(seen));
        }
    }

    /// Notifies the properties that differ from `before`.
    fn publish(mut self: Pin<&mut Self>, before: &View) {
        let after = &self.view;
        type Notify = fn(Pin<&mut ShellController>);
        let changes: &[(bool, Notify)] = &[
            // First, which stops a scroll before the row follows its focus.
            (
                before.touch_acts != after.touch_acts,
                Self::touch_acts_changed,
            ),
            (
                before.text_subject != after.text_subject,
                Self::text_subject_changed,
            ),
            (
                before.confirms_right != after.confirms_right,
                Self::confirms_right_changed,
            ),
            (
                before.confirm_choice != after.confirm_choice,
                Self::confirm_choice_changed,
            ),
            (before.screen != after.screen, Self::screen_changed),
            (before.language != after.language, Self::language_changed),
            (
                before.library_open != after.library_open,
                Self::library_open_changed,
            ),
            (
                before.recent_games != after.recent_games,
                Self::recent_games_changed,
            ),
            (
                before.recent_focus != after.recent_focus,
                Self::recent_focus_changed,
            ),
            (
                before.recent_slots != after.recent_slots,
                Self::recent_slots_changed,
            ),
            (
                before.library_tile != after.library_tile,
                Self::library_tile_changed,
            ),
            (
                before.library_games != after.library_games,
                Self::library_games_changed,
            ),
            (
                before.library_apps != after.library_apps,
                Self::library_apps_changed,
            ),
            (
                before.library_tabs != after.library_tabs,
                Self::library_tabs_changed,
            ),
            (
                before.library_tab != after.library_tab,
                Self::library_tab_changed,
            ),
            (
                before.library_focus != after.library_focus,
                Self::library_focus_changed,
            ),
            (
                before.library_game != after.library_game,
                Self::library_game_changed,
            ),
            (
                before.suspended_game != after.suspended_game,
                Self::suspended_game_changed,
            ),
            (
                before.session_game != after.session_game,
                Self::session_game_changed,
            ),
            (
                before.session_installer != after.session_installer,
                Self::session_installer_changed,
            ),
            (
                before.save_error != after.save_error,
                Self::save_error_changed,
            ),
            (
                before.launched_game != after.launched_game,
                Self::launched_game_changed,
            ),
            (
                before.spinner_game != after.spinner_game,
                Self::spinner_game_changed,
            ),
            (
                before.launch_cancellable != after.launch_cancellable,
                Self::launch_cancellable_changed,
            ),
            (
                before.home_dialog != after.home_dialog,
                Self::home_dialog_changed,
            ),
            (
                before.home_dialog_focus != after.home_dialog_focus,
                Self::home_dialog_focus_changed,
            ),
            (
                before.menu_dialog != after.menu_dialog,
                Self::menu_dialog_changed,
            ),
            (
                before.menu_dialog_focus != after.menu_dialog_focus,
                Self::menu_dialog_focus_changed,
            ),
            (
                before.dialog_target != after.dialog_target,
                Self::dialog_target_changed,
            ),
            (before.profiles != after.profiles, Self::profiles_changed),
            (
                before.options_open != after.options_open,
                Self::options_open_changed,
            ),
            (
                before.details_open != after.details_open,
                Self::details_open_changed,
            ),
            (
                before.options_game != after.options_game,
                Self::options_game_changed,
            ),
            (
                before.option_entries != after.option_entries,
                Self::option_entries_changed,
            ),
            (
                before.option_focus != after.option_focus,
                Self::option_focus_changed,
            ),
            (
                before.option_title != after.option_title,
                Self::option_title_changed,
            ),
            (before.additions != after.additions, Self::additions_changed),
            (
                before.buttons_page != after.buttons_page,
                Self::buttons_page_changed,
            ),
            (
                before.button_labels != after.button_labels,
                Self::button_labels_changed,
            ),
            (
                before.menu_over_game != after.menu_over_game,
                Self::menu_over_game_changed,
            ),
            (
                before.menu_entries != after.menu_entries,
                Self::menu_entries_changed,
            ),
            (
                before.menu_focus != after.menu_focus,
                Self::menu_focus_changed,
            ),
            (before.discs != after.discs, Self::discs_changed),
            (
                before.request_pending != after.request_pending,
                Self::request_pending_changed,
            ),
            (before.writing != after.writing, Self::writing_changed),
            (
                before.power_rows != after.power_rows,
                Self::power_rows_changed,
            ),
            (
                before.power_focus != after.power_focus,
                Self::power_focus_changed,
            ),
            (
                before.critical_focus != after.critical_focus,
                Self::critical_focus_changed,
            ),
            (
                before.system_layer_open != after.system_layer_open,
                Self::system_layer_open_changed,
            ),
            (
                before.critical_in_front != after.critical_in_front,
                Self::critical_in_front_changed,
            ),
            (
                before.critical_seconds != after.critical_seconds,
                Self::critical_seconds_changed,
            ),
            (
                before.critical_request != after.critical_request,
                Self::critical_request_changed,
            ),
            (
                before.critical_over_game != after.critical_over_game,
                Self::critical_over_game_changed,
            ),
            (
                before.lost_dialog_open != after.lost_dialog_open,
                Self::lost_dialog_open_changed,
            ),
            (
                before.lost_dialog_over_power_menu != after.lost_dialog_over_power_menu,
                Self::lost_dialog_over_power_menu_changed,
            ),
            (
                before.lost_players != after.lost_players,
                Self::lost_players_changed,
            ),
            (
                before.layers_over_game != after.layers_over_game,
                Self::layers_over_game_changed,
            ),
            (
                before.no_controller_open != after.no_controller_open,
                Self::no_controller_open_changed,
            ),
            (
                before.touch_dismisses != after.touch_dismisses,
                Self::touch_dismisses_changed,
            ),
            (
                before.focus_hidden != after.focus_hidden,
                Self::focus_hidden_changed,
            ),
            (before.volume != after.volume, Self::volume_changed),
            (before.muted != after.muted, Self::muted_changed),
            (before.battery != after.battery, Self::battery_changed),
            (
                before.brightness != after.brightness,
                Self::brightness_changed,
            ),
            (
                before.session_seconds != after.session_seconds,
                Self::session_seconds_changed,
            ),
            (
                before.played_seconds != after.played_seconds,
                Self::played_seconds_changed,
            ),
            (
                before.screen_choice != after.screen_choice,
                Self::screen_choice_changed,
            ),
            (
                before.display_mode != after.display_mode,
                Self::display_mode_changed,
            ),
            (before.notices != after.notices, Self::notices_changed),
            (
                before.indicator_level != after.indicator_level,
                Self::indicator_level_changed,
            ),
            (
                before.indicator_percent != after.indicator_percent,
                Self::indicator_percent_changed,
            ),
            (
                before.indicator_muted != after.indicator_muted,
                Self::indicator_muted_changed,
            ),
            (
                before.indicator_shown != after.indicator_shown,
                Self::indicator_shown_changed,
            ),
            (before.players != after.players, Self::players_changed),
            (
                before.controller_prompt != after.controller_prompt,
                Self::controller_prompt_changed,
            ),
            (
                before.prompted_controller != after.prompted_controller,
                Self::prompted_controller_changed,
            ),
            (
                before.system_focus != after.system_focus,
                Self::system_focus_changed,
            ),
            (before.installer != after.installer, Self::installer_changed),
            (
                before.first_boot.open != after.first_boot.open,
                Self::first_boot_open_changed,
            ),
            (
                before.first_boot.step != after.first_boot.step,
                Self::first_boot_step_changed,
            ),
            (
                before.first_boot.focus != after.first_boot.focus,
                Self::first_boot_focus_changed,
            ),
            (
                before.first_boot.games != after.first_boot.games,
                Self::first_boot_games_changed,
            ),
            (
                before.first_boot.help != after.first_boot.help,
                Self::first_boot_help_changed,
            ),
            (
                before.first_boot.controllers != after.first_boot.controllers,
                Self::controllers_changed,
            ),
            (
                before.first_boot.time_zone != after.first_boot.time_zone,
                Self::time_zone_changed,
            ),
            (
                before.network_sets_clock != after.network_sets_clock,
                Self::network_sets_clock_changed,
            ),
            (
                before.first_boot.twelve_hour != after.first_boot.twelve_hour,
                Self::twelve_hour_changed,
            ),
            (
                before.first_boot.zone_regions != after.first_boot.zone_regions,
                Self::zone_regions_changed,
            ),
            (
                before.first_boot.zone_region != after.first_boot.zone_region,
                Self::zone_region_changed,
            ),
            (
                before.first_boot.zone_cities != after.first_boot.zone_cities,
                Self::zone_cities_changed,
            ),
            (
                before.first_boot.zone_city != after.first_boot.zone_city,
                Self::zone_city_changed,
            ),
            (
                before.first_boot.zone_current_city != after.first_boot.zone_current_city,
                Self::zone_current_city_changed,
            ),
            (
                before.first_boot.edited_field != after.first_boot.edited_field,
                Self::edited_field_changed,
            ),
            (
                before.first_boot.edited_values != after.first_boot.edited_values,
                Self::edited_values_changed,
            ),
            (
                before.settings_open != after.settings_open,
                Self::settings_open_changed,
            ),
            (before.add != after.add, Self::add_changed),
            (before.import != after.import, Self::import_changed),
            (
                before.settings_place != after.settings_place,
                Self::settings_place_changed,
            ),
            (before.update != after.update, Self::update_changed),
            (
                before.settings_section != after.settings_section,
                Self::settings_section_changed,
            ),
            (
                before.settings_sections != after.settings_sections,
                Self::settings_sections_changed,
            ),
            (before.network != after.network, Self::network_changed),
            (before.devices != after.devices, Self::devices_changed),
            (before.storage != after.storage, Self::storage_changed),
            (before.drives != after.drives, Self::drives_changed),
            (before.connected != after.connected, Self::connected_changed),
            (before.test != after.test, Self::test_changed),
            (
                before.settings_rows != after.settings_rows,
                Self::settings_rows_changed,
            ),
            (
                before.settings_focus != after.settings_focus,
                Self::settings_focus_changed,
            ),
            (
                before.settings_page_focus != after.settings_page_focus,
                Self::settings_page_focus_changed,
            ),
            (
                before.interface_size != after.interface_size,
                Self::interface_size_changed,
            ),
            (before.ui_scale != after.ui_scale, Self::ui_scale_changed),
            (
                before.screen_off_minutes != after.screen_off_minutes,
                Self::screen_off_minutes_changed,
            ),
            (
                before.sleep_minutes != after.sleep_minutes,
                Self::sleep_minutes_changed,
            ),
            (
                before.sleep_on_tv_minutes != after.sleep_on_tv_minutes,
                Self::sleep_on_tv_minutes_changed,
            ),
            (before.picture != after.picture, Self::picture_changed),
            (before.surround != after.surround, Self::surround_changed),
            (
                before.fill_screen != after.fill_screen,
                Self::fill_screen_changed,
            ),
            (
                before.buttons_in_games != after.buttons_in_games,
                Self::buttons_in_games_changed,
            ),
            (
                before.interface_sounds != after.interface_sounds,
                Self::interface_sounds_changed,
            ),
            (
                before.keyboard_layout != after.keyboard_layout,
                Self::keyboard_layout_changed,
            ),
            (
                before.program_keyboard_at_top != after.program_keyboard_at_top,
                Self::program_keyboard_at_top_changed,
            ),
            (before.vibration != after.vibration, Self::vibration_changed),
            (
                before.reduced_motion != after.reduced_motion,
                Self::reduced_motion_changed,
            ),
            (
                before.look_for_updates != after.look_for_updates,
                Self::look_for_updates_changed,
            ),
        ];
        for &(changed, notify) in changes {
            if changed {
                notify(self.as_mut());
            }
        }
    }

    fn run(self: Pin<&mut Self>, effect: Effect) {
        let command = match effect {
            Effect::StartGame { game } => {
                let profile = self.shell.profiles().current();
                let title = self.shell.library().get(game);
                let (Some(profile), Some(title)) = (profile, title) else {
                    error!(game, "no such title to start");
                    return;
                };
                Command::Start {
                    profile,
                    game: title.clone(),
                    program: self.shell.program_settings(),
                }
            }
            Effect::PauseGame => Command::Pause,
            Effect::StopVibration => return self.vibration_stop_requested(),
            Effect::StartTest(controller) => return self.test_requested(controller),
            Effect::StopTest => return self.test_over(),
            Effect::SetPlayerOrder(controllers) => {
                return self.player_order_requested(&controllers.into());
            }
            Effect::ResumeGame => Command::Resume,
            Effect::StopGame => Command::Stop,
            Effect::KillGame => Command::Kill,
            Effect::GameShown => Command::Shown,
            Effect::Request(request) => return self.ask_logind(PowerCommand::Request(request)),
            Effect::RequestReset => return self.ask_logind(PowerCommand::RequestReset),
            Effect::ReadConsole => {
                self.ask_logind(PowerCommand::ReadSleepAvailable);
                return self.ask_backlight(BrightnessCommand::Read);
            }
            Effect::ChangeDisc(place) => Command::ChangeDisc(place),
            Effect::ReadSession => Command::ReadSession,
            Effect::ConsoleBusy(busy) => Command::ConsoleBusy(busy),
            Effect::ReleaseInhibitor => Command::ReleaseInhibitor,
            Effect::TakeInhibitor => Command::TakeInhibitor,
            Effect::SetVolume(volume) => {
                if self.services.volume.send(volume).is_err() {
                    error!("nothing changes the volume any more");
                }
                return;
            }
            Effect::SetBrightness(percent) => {
                return self.ask_backlight(BrightnessCommand::Set(percent));
            }
            Effect::SetLanguage(language) => {
                if self.services.language.try_send(language).is_err() {
                    error!("nothing sets the language any more");
                }
                return;
            }
            Effect::SetClock(command) => {
                return self.ask_clock(clock::Request::Change(command));
            }
            Effect::FollowNetworkTime(follow) => {
                return self.ask_clock(clock::Request::FollowNetwork(follow));
            }
            Effect::ReadTimeZones => match time_zones(self.shell.language()) {
                Ok(zones) => return self.handle_now(Input::TimeZones(zones)),
                Err(error) => {
                    error!(%error, "cannot list the time zones");
                    return;
                }
            },
            Effect::ReadClock => {
                let (date, time) = clock::now(self.shell.time_zone());
                return self.handle_now(Input::Clock { date, time });
            }
            Effect::RecordFirstBoot(step) => Command::RecordFirstBoot(step),
            Effect::TellController => Command::TellController(self.shell.controller_hints()),
            Effect::StoreSettings => Command::StoreSettings(self.shell.settings()),
            Effect::ConfigureDisplays {
                serial,
                enabled,
                primary,
            } => return self.displays_requested(serial, &enabled.into(), primary),
            Effect::LoadScreens => return self.library_opened(),
            Effect::LightDisplay(LightChange {
                display,
                light,
                undimmed,
            }) => return self.light_requested(display, ffi_light(light), undimmed),
            Effect::ShowHome => return self.home_requested(),
            Effect::ShowGame { instance } => {
                return self.game_requested(&QString::from(instance.as_str()));
            }
            Effect::ScanDrive {
                drive,
                scan,
                mounts,
            } => {
                return self.ask_importer(importer::Command::Scan {
                    drive,
                    scan,
                    mounts,
                });
            }
            Effect::ForgetDrive(drive) => {
                return self.ask_importer(importer::Command::Forget(drive));
            }
            Effect::StartImport => {
                if let Some(copying) = self.shell.import().copying() {
                    self.ask_importer(importer::Command::Import {
                        drive: copying.drive(),
                        games: Arc::clone(copying.candidates()),
                        place: copying.place(),
                        label: copying.label().unwrap_or_default().to_owned(),
                    });
                }
                return;
            }
            Effect::StopImport => return self.ask_importer(importer::Command::Stop),
            Effect::ImportPlaceGone => {
                return self.ask_importer(importer::Command::PlaceGone);
            }
            Effect::Transfer(order) => return self.carry(order),
            Effect::Recipe(command) => {
                if self.services.recipes.try_send(command).is_err() {
                    error!("nothing reads the recipes any more");
                }
                return;
            }
            Effect::RemoveGame(game) => {
                return self.ask_importer(importer::Command::Remove(game));
            }
            Effect::Version(command) => {
                return self.ask_importer(importer::Command::Version(command));
            }
            Effect::ReadFreeSpace => {
                return self.ask_importer(importer::Command::ReadFreeSpace);
            }
            Effect::Storage(command) => {
                if self.services.storage.try_send(command).is_err() {
                    error!("nothing looks after the storage any more");
                }
                return;
            }
            Effect::Profile(request) => Command::Profile(request),
            Effect::HistoryChanged => return self.history_changed(),
            Effect::LookForUpdate { drive, mounts } => {
                return self.ask_updates(updates::Command::Look { drive, mounts });
            }
            Effect::LookForUpdateOnline => {
                return self.ask_updates(updates::Command::LookOnline);
            }
            Effect::ApplyUpdate(update) => {
                return self.ask_updates(updates::Command::Apply(update));
            }
            Effect::Install(disk) => {
                if self.services.installer.try_send(disk.name).is_err() {
                    error!("nothing installs the system any more");
                }
                return;
            }
            Effect::Bluetooth(command) => {
                if self.services.bluetooth.try_send(command).is_err() {
                    error!("nothing follows Bluetooth any more");
                }
                return;
            }
            Effect::Network(command) => {
                if self.services.network.try_send(command).is_err() {
                    error!("nothing follows the network any more");
                }
                return;
            }
            Effect::MapNoController => {
                info!("no controller");
                return self.no_controller_requested(true);
            }
            Effect::UnmapNoController => return self.no_controller_requested(false),
            Effect::MapMenu => return self.menu_requested(true),
            Effect::UnmapMenu => return self.menu_requested(false),
            Effect::MapKeyboard => return self.keyboard_requested(true),
            Effect::UnmapKeyboard => return self.keyboard_requested(false),
            Effect::Type(typed) => return self.send_typed(&typed),
            Effect::MapNotices => return self.notices_requested(true),
            Effect::UnmapNotices => return self.notices_requested(false),
            Effect::TitleChanged { game } => return self.title_changed(game),
            Effect::Boundary(direction) => return self.boundary_reached(ffi_direction(direction)),
            Effect::LevelBoundary(direction) => {
                return self.level_boundary_reached(ffi_direction(Some(direction)));
            }
            Effect::Milestone(milestone) => return self.log_milestone(milestone),
        };
        self.ask_supervisor(command);
    }

    fn ask_supervisor(&self, command: Command) {
        if let Err(error) = self.services.supervisor.try_send(command) {
            error!(command = ?error.into_inner(), "the game supervisor is gone");
        }
    }

    fn ask_logind(&self, command: PowerCommand) {
        if self.services.power.try_send(command).is_err() {
            error!(?command, "nothing asks logind any more");
        }
    }

    fn carry(&self, order: TransferOrder) {
        let command = match order {
            TransferOrder::Start(id) => match self.shell.transfer_run(id) {
                Some(run) => transfers::Command::Start(id, run),
                None => return,
            },
            TransferOrder::Open(id) => {
                let installer = self.shell.installer_of(id).zip(self.shell.transfer_run(id));
                let entry = self.shell.transfers().get(id);
                if let Some(((candidate, run), entry)) = installer.zip(entry) {
                    self.ask_supervisor(Command::OpenInstaller {
                        id,
                        run,
                        candidate,
                        place: entry.transfer.place,
                    });
                }
                return;
            }
            TransferOrder::Interrupt(id) => transfers::Command::Interrupt(id),
            TransferOrder::Remove(id) => transfers::Command::Remove(id),
            TransferOrder::Record(id) => match self.shell.transfers().get(id) {
                Some(entry) => transfers::Command::Record {
                    id,
                    carrier: entry.transfer.carrier,
                    hold: entry.transfer.hold,
                },
                // It was removed since.
                None => return,
            },
        };
        if self.services.transfers.try_send(command).is_err() {
            error!(?order, "nothing carries the transfers any more");
        }
    }

    fn ask_importer(&self, command: importer::Command) {
        if self.services.importer.try_send(command).is_err() {
            error!("nothing reads the USB drives any more");
        }
    }

    fn ask_updates(&self, command: updates::Command) {
        if let Err(error) = self.services.updates.try_send(command) {
            error!(command = ?error.into_inner(), "nothing updates the system any more");
        }
    }

    fn ask_clock(&self, request: clock::Request) {
        if self.services.clock.try_send(request).is_err() {
            error!("nothing sets the clock any more");
        }
    }

    fn ask_backlight(&self, command: BrightnessCommand) {
        if self.services.brightness.try_send(command).is_err() {
            error!(?command, "nothing follows the brightness any more");
        }
    }

    /// Every role of the title of `game` may have changed.
    fn title_changed(self: Pin<&mut Self>, game: usize) {
        let Some(row) = self.rows.iter().position(|&listed| listed == game) else {
            return;
        };
        let title = self.index(index(row), 0, &ffi::QModelIndex::default());
        self.data_changed(&title, &title, &QList::default());
    }

    /// The play times and dates of every title may have changed.
    fn history_changed(self: Pin<&mut Self>) {
        let list = ffi::QModelIndex::default();
        if let Some(last) = self.rows.len().checked_sub(1) {
            let (first, last) = (self.index(0, 0, &list), self.index(index(last), 0, &list));
            self.data_changed(&first, &last, &QList::default());
        }
    }

    /// Logs the milestone's journal line, with the id of the game it names.
    fn log_milestone(&self, milestone: Milestone) {
        let (message, game) = match milestone {
            Milestone::HomeShown => {
                info!("home shown");
                return;
            }
            Milestone::InstallerShown => {
                info!("installer shown");
                return;
            }
            Milestone::GameLaunched { game } => ("game launched", game),
            Milestone::GameResumed { game } => ("game resumed", game),
        };
        match self.shell.library().get(game) {
            Some(title) => info!(game = %title.id, "{message}"),
            None => error!(game, "no such title to log"),
        }
    }

    fn schedule_tick(self: Pin<&mut Self>) {
        match self.shell.next_deadline_ms() {
            Some(deadline) => {
                let delay = deadline.saturating_sub(input::now_ms());
                self.tick_scheduled(i32::try_from(delay).unwrap_or(i32::MAX));
            }
            None => self.tick_cancelled(),
        }
    }

    pub(crate) fn title_name(&self, game: i32) -> QString {
        self.title(game)
            .map(|title| QString::from(title.title.as_str()))
            .unwrap_or_default()
    }

    pub(crate) fn title_is_app(&self, game: i32) -> bool {
        self.title(game).is_some_and(|title| title.is_app())
    }

    pub(crate) fn title_size(&self, game: i32) -> f64 {
        self.title(game).map_or(0.0, |title| bytes(title.size))
    }

    pub(crate) fn title_cover(&self, game: i32) -> QUrl {
        self.title(game).map(cover_url).unwrap_or_default()
    }

    pub(crate) fn avatar_tabs(&self) -> QStringList {
        string_list(COLLECTIONS.iter().map(|collection| collection.name))
    }

    pub(crate) fn avatars_of(&self, tab: i32) -> QStringList {
        let collection = usize::try_from(tab)
            .ok()
            .and_then(|tab| COLLECTIONS.get(tab));
        string_list(collection.into_iter().flat_map(|tab| tab.pictures).copied())
    }

    pub(crate) fn avatar_source(&self, name: &QString) -> QUrl {
        avatars::file(&name.to_string())
            .map(|file| self.avatars.join(file))
            .and_then(|path| Some(QUrl::from_local_file(&QString::from(path.to_str()?))))
            .unwrap_or_default()
    }

    fn title(&self, game: i32) -> Option<&Game> {
        usize::try_from(game)
            .ok()
            .and_then(|game| self.shell.library().get(game))
    }

    fn play(&self, game: i32) -> Play {
        usize::try_from(game)
            .map(|game| self.shell.library().play(game))
            .unwrap_or_default()
    }

    fn game_at_row(&self, row: i32) -> i32 {
        optional_index(
            usize::try_from(row)
                .ok()
                .and_then(|row| self.rows.get(row).copied()),
        )
    }

    pub(crate) fn set_library_columns(self: Pin<&mut Self>, columns: i32) {
        let columns = usize::try_from(columns).unwrap_or_default();
        self.handle_now(Input::LibraryColumns(columns));
    }

    pub(crate) fn set_avatar_columns(self: Pin<&mut Self>, columns: i32) {
        let columns = usize::try_from(columns).unwrap_or_default();
        self.handle_now(Input::AvatarColumns(columns));
    }

    pub(crate) fn set_default_name(self: Pin<&mut Self>, wording: &QString) {
        self.handle_now(Input::DefaultName(wording.to_string()));
    }

    pub(crate) fn screen_ready(self: Pin<&mut Self>) {
        self.handle_now(Input::ScreenReady);
    }

    pub(crate) fn scene_shown(self: Pin<&mut Self>) {
        info!("boot scene shown");
        self.handle_now(Input::SceneShown);
    }

    pub(crate) fn controller_action(
        self: Pin<&mut Self>,
        id: u32,
        action: ShellAction,
        pressed: bool,
        time: u32,
    ) {
        // A press before this one may still be to release.
        if pressed && self.shell.ignores_controller(id) {
            return;
        }
        let Some(action) = input::from_action(action) else {
            return;
        };
        if pressed {
            let input = Input::PressedOn {
                controller: id,
                action,
            };
            self.handle(input::event_time(time, input::now_ms()), input);
        } else {
            self.press(action, false, time);
        }
    }

    pub(crate) fn action(self: Pin<&mut Self>, action: ShellAction, pressed: bool, time: u32) {
        if let Some(action) = input::from_action(action) {
            self.press(action, pressed, time);
        }
    }

    pub(crate) fn key(
        mut self: Pin<&mut Self>,
        key: HardwareKey,
        text: &QString,
        pressed: bool,
        time: u32,
    ) {
        if self.shell.awaits_controller() {
            return;
        }
        if self.shell.is_typing() {
            let now_ms = input::event_time(time, input::now_ms());
            for typed in text_entry::Input::of_key(key, &text.to_string(), pressed) {
                self.as_mut().handle(now_ms, Input::Typing(typed));
            }
        } else if let Some(action) = input::from_key(key) {
            self.press(action, pressed, time);
        }
    }

    pub(crate) fn touch_keyboard(
        self: Pin<&mut Self>,
        finger: i32,
        phase: ffi::TouchPhase,
        x: f64,
        y: f64,
    ) {
        self.handle_now(Input::Typing(text_entry::Input::Touch {
            finger,
            phase: phase.into(),
            x,
            y,
        }));
    }

    pub(crate) fn place_text_caret(self: Pin<&mut Self>, position: i32) {
        let Some((_, entry)) = self.shell.text_entry() else {
            return;
        };
        let index = text_entry::char_index(&entry.text(), position);
        self.handle_now(Input::Typing(text_entry::Input::PlaceCaret(index)));
    }

    pub(crate) fn cancel_text(self: Pin<&mut Self>) {
        self.handle_now(Input::Typing(text_entry::Input::Cancel));
    }

    pub(crate) fn touch_landed(self: Pin<&mut Self>, finger: i32) {
        self.handle_now(Input::Touch(Touch::Landed { finger }));
    }

    pub(crate) fn touch_moved(self: Pin<&mut Self>, finger: i32) {
        self.handle_now(Input::Touch(Touch::Moved { finger }));
    }

    pub(crate) fn touch_tapped(
        self: Pin<&mut Self>,
        finger: i32,
        list: ffi::TouchedList,
        index: i32,
    ) {
        if let (Some(list), Ok(index)) = (touched_list(list), usize::try_from(index)) {
            let element = Element { list, index };
            self.handle_now(Input::Touch(Touch::Tapped { finger, element }));
        }
    }

    pub(crate) fn touch_back(self: Pin<&mut Self>, finger: i32) {
        self.handle_now(Input::Touch(Touch::Back { finger }));
    }

    pub(crate) fn touch_dismissed(self: Pin<&mut Self>, finger: i32) {
        self.handle_now(Input::Touch(Touch::Dismissed { finger }));
    }

    pub(crate) fn touch_scrolled(self: Pin<&mut Self>, list: ffi::TouchedList, shows_focus: bool) {
        if let Some(list) = touched_list(list) {
            self.handle_now(Input::Touch(Touch::Scrolled { list, shows_focus }));
        }
    }

    fn press(self: Pin<&mut Self>, action: state::Action, pressed: bool, time: u32) {
        let input = if pressed {
            Input::Pressed(action)
        } else {
            Input::Released(action)
        };
        self.handle(input::event_time(time, input::now_ms()), input);
    }

    pub(crate) fn system_key(self: Pin<&mut Self>, key: SystemKey, pressed: bool, time: u32) {
        match input::from_system_key(key, pressed) {
            Some(input) => self.handle(input::event_time(time, input::now_ms()), input),
            None => debug!(key = key.repr, pressed, "system key not handled"),
        }
    }

    pub(crate) fn foreground(self: Pin<&mut Self>, instance: &QString) {
        let instance = (!instance.is_empty()).then(|| instance.to_string());
        self.handle_now(Input::Foreground(instance));
    }

    pub(crate) fn set_button_labels(self: Pin<&mut Self>, labels: ffi::ButtonLabels) {
        self.handle_now(Input::Marks(button_marks(labels)));
    }

    pub(crate) fn input_idle(self: Pin<&mut Self>, idle: bool) {
        self.handle_now(Input::InputIdle(idle));
    }

    pub(crate) fn program_field(self: Pin<&mut Self>, enabled: bool) {
        self.handle_now(Input::ProgramField(enabled));
    }

    pub(crate) fn keymap(&self) -> QString {
        QString::from(keymap::keymap().as_str())
    }

    /// The characters and the keys that the player typed over a program.
    fn send_typed(mut self: Pin<&mut Self>, typed: &[Typed]) {
        for &typed in typed {
            let Some(key) = keymap::key_of(typed) else {
                error!("the keymap lacks a character of the keyboard");
                continue;
            };
            let character = match typed {
                Typed::Char(c) => QString::from(c.to_string().as_str()),
                Typed::Edit(_) | Typed::Enter => QString::default(),
            };
            self.as_mut().typed(&character, key.code, key.shift);
        }
    }

    pub(crate) fn app_plays(self: Pin<&mut Self>, plays: bool) {
        self.handle_now(Input::AppPlays(plays));
    }

    pub(crate) fn set_confirms_right(self: Pin<&mut Self>, right: bool) {
        self.handle_now(Input::ConfirmsRight(right));
    }

    pub(crate) fn game_mapped(self: Pin<&mut Self>, instance: &QString) {
        self.handle_now(Input::GameMapped(instance.to_string()));
    }

    pub(crate) fn game_gone(self: Pin<&mut Self>, instance: &QString) {
        self.handle_now(Input::GameGone(instance.to_string()));
    }

    pub(crate) fn controller_connected(self: Pin<&mut Self>, id: u32) {
        self.handle_now(Input::Controller(ControllerEvent::Connected { id }));
    }

    pub(crate) fn controller_player(self: Pin<&mut Self>, id: u32, number: u32) {
        self.handle_now(Input::Controller(ControllerEvent::Player { id, number }));
    }

    pub(crate) fn controller_named(self: Pin<&mut Self>, id: u32, name: &QString) {
        let name = name.to_string();
        self.handle_now(Input::Controller(ControllerEvent::Named { id, name }));
    }

    pub(crate) fn controller_connection(
        self: Pin<&mut Self>,
        id: u32,
        connection: ffi::ControllerConnection,
    ) {
        let connection = match connection {
            ffi::ControllerConnection::BuiltIn => Connection::BuiltIn,
            ffi::ControllerConnection::Usb => Connection::Usb,
            ffi::ControllerConnection::Bluetooth => Connection::Bluetooth,
            // A later protocol version may know more.
            _ => Connection::Unknown,
        };
        self.handle_now(Input::Controller(ControllerEvent::Connection {
            id,
            connection,
        }));
    }

    pub(crate) fn controller_device(mut self: Pin<&mut Self>, id: u32, syspath: &QString) {
        let syspath = PathBuf::from(syspath.to_string());
        let link = Link::of(&syspath);
        self.as_mut()
            .handle_now(Input::Controller(ControllerEvent::Device { id, syspath }));
        if let Link::Bluetooth {
            address: Some(address),
        } = link
        {
            self.handle_now(Input::Controller(ControllerEvent::Address { id, address }));
        }
    }

    pub(crate) fn controller_labels(self: Pin<&mut Self>, id: u32, labels: ffi::ButtonLabels) {
        let marks = button_marks(labels);
        self.handle_now(Input::Controller(ControllerEvent::Marks { id, marks }));
    }

    pub(crate) fn test_confirms_right(self: Pin<&mut Self>, right: bool) {
        self.handle_now(Input::Test(TestEvent::ConfirmsRight(right)));
    }

    pub(crate) fn test_button(self: Pin<&mut Self>, button: RawButton, pressed: bool) {
        if let Some(event) = input::from_raw_button(button, pressed) {
            self.handle_now(Input::Test(event));
        }
    }

    pub(crate) fn test_axis(self: Pin<&mut Self>, axis: RawAxis, value: f64) {
        if let Some(event) = input::from_raw_axis(axis, value) {
            self.handle_now(Input::Test(event));
        }
    }

    pub(crate) fn test_ended(self: Pin<&mut Self>) {
        self.handle_now(Input::Test(TestEvent::Ended));
    }

    pub(crate) fn controller_active(self: Pin<&mut Self>, id: u32) {
        self.handle_now(Input::Controller(ControllerEvent::Active { id }));
    }

    pub(crate) fn controller_removed(self: Pin<&mut Self>, id: u32) {
        self.handle_now(Input::Controller(ControllerEvent::Removed { id }));
    }

    pub(crate) fn controllers_interrupted(self: Pin<&mut Self>) {
        self.handle_now(Input::ControllersInterrupted);
    }

    pub(crate) fn controllers_done(self: Pin<&mut Self>) {
        self.handle_now(Input::Controller(ControllerEvent::Done));
    }

    pub(crate) fn keyboard_connected(self: Pin<&mut Self>, id: u32, syspath: &QString) {
        let (connection, address) = match Link::of(Path::new(&syspath.to_string())) {
            Link::Bluetooth { address } => (Connection::Bluetooth, address),
            Link::Other => (Connection::Unknown, None),
        };
        self.handle_now(Input::Keyboard(KeyboardEvent::Connected {
            id,
            connection,
            address,
        }));
    }

    pub(crate) fn keyboard_removed(self: Pin<&mut Self>, id: u32) {
        self.handle_now(Input::Keyboard(KeyboardEvent::Removed { id }));
    }

    pub(crate) fn primary_touch(self: Pin<&mut Self>, present: bool) {
        self.handle_now(Input::TouchScreen(present));
    }

    pub(crate) fn display_connected(self: Pin<&mut Self>, display: &DisplayInfo) {
        self.handle_now(Input::Display(DisplayEvent::Connected(Display {
            id: display.id,
            connector: display.connector.to_string(),
            built_in: display.built_in,
            identity: display.identified.then(|| Identity {
                make: display.make.to_string(),
                model: display.model.to_string(),
                serial: display.serial.to_string(),
            }),
        })));
    }

    pub(crate) fn display_removed(self: Pin<&mut Self>, id: u32) {
        self.handle_now(Input::Display(DisplayEvent::Removed(id)));
    }

    pub(crate) fn displays_configured(
        self: Pin<&mut Self>,
        serial: u32,
        enabled: &QList<u32>,
        primary: u32,
    ) {
        self.handle_now(Input::Display(DisplayEvent::Configured {
            serial,
            configuration: Configuration {
                enabled: enabled.iter().copied().collect(),
                primary: (primary != 0).then_some(primary),
            },
        }));
    }

    pub(crate) fn tick(self: Pin<&mut Self>) {
        self.handle_now(Input::Tick);
    }

    pub(crate) fn no_controller_open(&self) -> bool {
        self.view.no_controller_open
    }

    pub(crate) fn touch_dismisses(&self) -> bool {
        self.view.touch_dismisses
    }

    pub(crate) fn touch_acts(&self) -> bool {
        self.view.touch_acts
    }

    pub(crate) fn focus_hidden(&self) -> bool {
        self.view.focus_hidden
    }

    pub(crate) fn controller_prompt(&self) -> ffi::ControllerPrompt {
        self.view.controller_prompt
    }

    pub(crate) fn prompted_controller(&self) -> QString {
        QString::from(self.view.prompted_controller.as_str())
    }

    pub(crate) fn screen(&self) -> ffi::Screen {
        self.view.screen
    }

    pub(crate) fn language_index(&self) -> i32 {
        language_index(self.view.language)
    }

    pub(crate) fn language(&self) -> Language {
        self.view.language
    }

    pub(crate) fn installer_view(&self) -> &InstallerView {
        &self.view.installer
    }

    pub(crate) fn first_boot_view(&self) -> &FirstBootView {
        &self.view.first_boot
    }

    pub(crate) fn locale(&self) -> QString {
        QString::from(self.view.language.locale())
    }

    pub(crate) fn translation(&self) -> &[u8] {
        self.view.language.translation()
    }

    pub(crate) fn library_open(&self) -> bool {
        self.view.library_open
    }

    pub(crate) fn recent_games(&self) -> QList<i32> {
        list(self.view.recent_games.iter().copied())
    }

    pub(crate) fn recent_focus(&self) -> i32 {
        self.view.recent_focus
    }

    pub(crate) fn recent_slots(&self) -> i32 {
        self.view.recent_slots
    }

    pub(crate) fn library_tile(&self) -> bool {
        self.view.library_tile
    }

    pub(crate) fn library_games(&self) -> i32 {
        self.view.library_games
    }

    pub(crate) fn library_apps(&self) -> i32 {
        self.view.library_apps
    }

    pub(crate) fn library_tabs(&self) -> QList<i32> {
        list(self.view.library_tabs.iter().map(|tab| tab.repr))
    }

    pub(crate) fn library_tab(&self) -> ffi::LibraryTab {
        self.view.library_tab
    }

    pub(crate) fn library_focus(&self) -> i32 {
        self.view.library_focus
    }

    pub(crate) fn library_game(&self) -> i32 {
        self.view.library_game
    }

    pub(crate) fn suspended_game(&self) -> i32 {
        self.view.suspended_game
    }

    pub(crate) fn session_game(&self) -> i32 {
        self.view.session_game
    }

    pub(crate) fn session_installer(&self) -> QMap<QMapPair_QString_QVariant> {
        self.view
            .session_installer
            .as_ref()
            .map_or_else(QMap::default, TransferView::to_qt)
    }

    pub(crate) fn save_error(&self) -> ffi::SaveError {
        self.view.save_error
    }

    pub(crate) fn launched_game(&self) -> i32 {
        self.view.launched_game
    }

    pub(crate) fn spinner_game(&self) -> i32 {
        self.view.spinner_game
    }

    pub(crate) fn launch_cancellable(&self) -> bool {
        self.view.launch_cancellable
    }

    pub(crate) fn home_dialog(&self) -> ffi::Dialog {
        self.view.home_dialog
    }

    pub(crate) fn home_dialog_focus(&self) -> i32 {
        self.view.home_dialog_focus
    }

    pub(crate) fn menu_dialog(&self) -> ffi::Dialog {
        self.view.menu_dialog
    }

    pub(crate) fn menu_dialog_focus(&self) -> i32 {
        self.view.menu_dialog_focus
    }

    pub(crate) fn dialog_target(&self) -> i32 {
        self.view.dialog_target
    }

    pub(crate) fn options_open(&self) -> bool {
        self.view.options_open
    }

    pub(crate) fn details_open(&self) -> bool {
        self.view.details_open
    }

    pub(crate) fn options_game(&self) -> i32 {
        self.view.options_game
    }

    pub(crate) fn option_entries(&self) -> QList<i32> {
        let mut entries = QList::default();
        for &entry in &self.view.option_entries {
            entries.append(entry.repr);
        }
        entries
    }

    pub(crate) fn option_focus(&self) -> i32 {
        self.view.option_focus
    }

    pub(crate) fn option_title(&self) -> QMap<QMapPair_QString_QVariant> {
        let mut title = QMap::default();
        if let Some(shown) = &self.view.option_title {
            title.insert(QString::from("system"), QVariant::from(&shown.system.repr));
            title.insert(QString::from("size"), QVariant::from(&shown.size));
            title.insert(QString::from("added"), QVariant::from(&shown.added));
            title.insert(
                QString::from("playSeconds"),
                QVariant::from(&shown.play_seconds),
            );
            if let Some(played) = &shown.last_played {
                title.insert(QString::from("lastPlayed"), QVariant::from(played));
            }
            title.insert(QString::from("runs"), QVariant::from(&shown.runs));
            title.insert(QString::from("slow"), QVariant::from(&shown.slow));
        }
        title
    }

    pub(crate) fn details_rows(&self) -> QList<i32> {
        let rows = self.view.additions.rows.iter();
        rows.map(|row| row.repr).collect()
    }

    pub(crate) fn details_focus(&self) -> i32 {
        self.view.additions.details_focus
    }

    pub(crate) fn additions_open(&self) -> bool {
        self.view.additions.open
    }

    pub(crate) fn game_version(&self) -> QString {
        QString::from(self.view.additions.version.as_str())
    }

    pub(crate) fn additions(&self) -> QList<QVariant> {
        maps(self.view.additions.added.iter().map(|addition| {
            [
                (
                    "name",
                    QVariant::from(&QString::from(addition.name.as_str())),
                ),
                (
                    "version",
                    QVariant::from(&QString::from(
                        addition.version.as_deref().unwrap_or_default(),
                    )),
                ),
                ("added", QVariant::from(&unix_ms(addition.added))),
            ]
        }))
    }

    pub(crate) fn additions_first_line(&self) -> i32 {
        self.view.additions.first_line
    }

    pub(crate) fn has_previous(&self) -> bool {
        self.view.additions.has_previous
    }

    pub(crate) fn previous_version(&self) -> QString {
        QString::from(self.view.additions.previous_version.as_str())
    }

    pub(crate) fn previous_bytes(&self) -> f64 {
        self.view.additions.previous_bytes
    }

    pub(crate) fn previous_focus(&self) -> i32 {
        self.view.additions.previous_focus
    }

    pub(crate) fn set_addition_lines(self: Pin<&mut Self>, lines: i32) {
        let lines = usize::try_from(lines).unwrap_or_default();
        self.handle_now(Input::AdditionLines(lines));
    }

    pub(crate) fn buttons_open(&self) -> bool {
        self.view.buttons_page.open
    }

    pub(crate) fn game_layout(&self) -> ffi::GameLayout {
        self.view.buttons_page.layout
    }

    pub(crate) fn controller_drawing(&self) -> QMap<QMapPair_QString_QVariant> {
        let drawing = Drawing::of(button_marks(self.view.button_labels));
        let ((left, top), (right, bottom)) = drawing.bounds;
        let (face, face_radius) = drawing.face;
        let shapes = maps(drawing.shapes().into_iter().map(|shape| {
            let button = shape.button.map_or(-1, |it| controller_button(it).repr);
            [
                ("button", QVariant::from(&button)),
                ("path", QVariant::from(&QString::from(&shape.path))),
                ("fill", QVariant::from(&drawing_tone(shape.fill).repr)),
                ("stroke", QVariant::from(&drawing_tone(shape.stroke).repr)),
            ]
        }));
        let lines = maps(drawing.anchors.iter().map(|&(button, (x, y))| {
            [
                ("button", QVariant::from(&controller_button(button).repr)),
                ("x", QVariant::from(&x)),
                ("y", QVariant::from(&y)),
            ]
        }));
        let number = |number: i32| QVariant::from(&number);
        map([
            ("left", number(left)),
            ("top", number(top)),
            ("width", number(right - left)),
            ("height", number(bottom - top)),
            ("shapes", QVariant::from(&shapes)),
            ("lines", QVariant::from(&lines)),
            ("leftTurn", number(drawing.turns.0)),
            ("rightTurn", number(drawing.turns.1)),
            ("directionsX", number(drawing.directions.0)),
            ("directionsY", number(drawing.directions.1)),
            ("faceX", number(face.0)),
            ("faceY", number(face.1)),
            ("faceRadius", number(face_radius)),
            ("faceLineX", number(drawing.face_anchor.0)),
            ("faceLineY", number(drawing.face_anchor.1)),
        ])
    }

    /// The buttons of the controller, each `{ place, mark, left }`.
    pub(crate) fn controller_buttons(&self) -> QList<QVariant> {
        let buttons = self.view.buttons_page.buttons.iter().map(|button| {
            let mark = button.mark.map_or(-1, |mark| mark.repr);
            [
                ("place", QVariant::from(&button.place.repr)),
                ("mark", QVariant::from(&mark)),
                ("left", QVariant::from(&button.left)),
            ]
        });
        maps(buttons)
    }

    pub(crate) fn buttons_focus(&self) -> i32 {
        self.view.buttons_page.focus
    }

    pub(crate) fn choosing_button(&self) -> bool {
        self.view.buttons_page.choice_focus >= 0
    }

    /// The buttons of the game's console, each `{ mark, place }`.
    pub(crate) fn game_button_choices(&self) -> QList<QVariant> {
        let choices = self.view.buttons_page.choices.iter();
        maps(choices.map(|(mark, place)| {
            [
                ("mark", QVariant::from(&mark.repr)),
                ("place", QVariant::from(&place.repr)),
            ]
        }))
    }

    pub(crate) fn button_choice_focus(&self) -> i32 {
        self.view.buttons_page.choice_focus
    }

    pub(crate) fn menu_over_game(&self) -> bool {
        self.view.menu_over_game
    }

    pub(crate) fn menu_entries(&self) -> QList<i32> {
        list(self.view.menu_entries.iter().map(|entry| entry.repr))
    }

    pub(crate) fn menu_focus(&self) -> i32 {
        self.view.menu_focus
    }

    pub(crate) fn disc_numbers(&self) -> QList<i32> {
        list(self.view.discs.numbers.iter().copied())
    }

    pub(crate) fn current_disc(&self) -> i32 {
        self.view.discs.current
    }

    pub(crate) fn disc_focus(&self) -> i32 {
        self.view.discs.focus
    }

    pub(crate) fn request_pending(&self) -> bool {
        self.view.request_pending
    }

    pub(crate) fn writing(&self) -> bool {
        self.view.writing
    }

    pub(crate) fn power_rows(&self) -> QList<i32> {
        list(self.view.power_rows.iter().map(|row| row.repr))
    }

    pub(crate) fn power_focus(&self) -> i32 {
        self.view.power_focus
    }

    pub(crate) fn critical_focus(&self) -> i32 {
        self.view.critical_focus
    }

    pub(crate) fn system_layer_open(&self) -> bool {
        self.view.system_layer_open
    }

    pub(crate) fn critical_in_front(&self) -> bool {
        self.view.critical_in_front
    }

    pub(crate) fn critical_seconds(&self) -> i32 {
        self.view.critical_seconds
    }

    pub(crate) fn critical_request(&self) -> i32 {
        self.view.critical_request
    }

    pub(crate) fn critical_over_game(&self) -> bool {
        self.view.critical_over_game
    }

    pub(crate) fn lost_dialog_open(&self) -> bool {
        self.view.lost_dialog_open
    }

    pub(crate) fn lost_dialog_over_power_menu(&self) -> bool {
        self.view.lost_dialog_over_power_menu
    }

    pub(crate) fn lost_players(&self) -> QList<i32> {
        list(
            self.view
                .lost_players
                .iter()
                .map(|&player| player.cast_signed()),
        )
    }

    pub(crate) fn layers_over_game(&self) -> bool {
        self.view.layers_over_game
    }

    pub(crate) fn volume(&self) -> i32 {
        self.view.volume
    }

    pub(crate) fn muted(&self) -> bool {
        self.view.muted
    }

    pub(crate) fn battery_percent(&self) -> i32 {
        self.view
            .battery
            .map_or(-1, |battery| i32::from(battery.percent))
    }

    pub(crate) fn battery_charging(&self) -> bool {
        self.view
            .battery
            .is_some_and(|battery| battery.charge == Charge::Charging)
    }

    pub(crate) fn battery_tone(&self) -> ffi::Tone {
        match self.view.battery {
            Some(Battery {
                charge: Charge::Discharging,
                warning,
                ..
            }) => match warning {
                Warning::None => ffi::Tone::InfoTone,
                Warning::Low => ffi::Tone::WarningTone,
                Warning::Critical => ffi::Tone::DangerTone,
            },
            _ => ffi::Tone::InfoTone,
        }
    }

    pub(crate) fn brightness(&self) -> i32 {
        self.view.brightness
    }

    pub(crate) fn session_seconds(&self) -> i32 {
        self.view.session_seconds
    }

    pub(crate) fn played_seconds(&self) -> i32 {
        self.view.played_seconds
    }

    pub(crate) fn screen_choice(&self) -> ffi::DisplayMode {
        self.view.screen_choice
    }

    pub(crate) fn display_mode(&self) -> ffi::DisplayMode {
        self.view.display_mode
    }

    pub(crate) fn notices(&self) -> QList<QVariant> {
        let mut notices = QList::default();
        for shown in &self.view.notices {
            let mut notice = QMap::<QMapPair_QString_QVariant>::default();
            notice.insert(QString::from("kind"), QVariant::from(&shown.kind.repr));
            notice.insert(QString::from("tone"), QVariant::from(&shown.tone.repr));
            notice.insert(QString::from("subject"), QVariant::from(&shown.subject));
            notice.insert(
                QString::from("name"),
                QVariant::from(&QString::from(shown.name.as_str())),
            );
            notice.insert(QString::from("app"), QVariant::from(&shown.app));
            notice.insert(QString::from("count"), QVariant::from(&shown.count));
            notice.insert(QString::from("others"), QVariant::from(&shown.others));
            notices.append(QVariant::from(&notice));
        }
        notices
    }

    pub(crate) fn indicator_level(&self) -> ffi::Level {
        self.view.indicator_level
    }

    pub(crate) fn indicator_percent(&self) -> i32 {
        self.view.indicator_percent
    }

    pub(crate) fn indicator_muted(&self) -> bool {
        self.view.indicator_muted
    }

    pub(crate) fn indicator_shown(&self) -> bool {
        self.view.indicator_shown
    }

    pub(crate) fn players(&self) -> QList<i32> {
        list(self.view.players.iter().copied())
    }

    pub(crate) fn button_labels(&self) -> ffi::ButtonLabels {
        self.view.button_labels
    }

    pub(crate) fn confirms_right(&self) -> bool {
        self.view.confirms_right
    }

    pub(crate) fn system_focus(&self) -> ffi::SystemButton {
        self.view.system_focus
    }

    pub(crate) fn network_sets_clock(&self) -> bool {
        self.view.network_sets_clock
    }

    pub(crate) fn settings_open(&self) -> bool {
        self.view.settings_open
    }

    pub(crate) fn profiles(&self) -> QList<QVariant> {
        let mut profiles = QList::default();
        for profile in &self.view.profiles.listed {
            profiles.append(QVariant::from(&profile.to_map()));
        }
        profiles
    }

    pub(crate) fn current_profile(&self) -> i32 {
        self.view.profiles.current
    }

    pub(crate) fn profiles_open(&self) -> bool {
        self.view.profiles.open
    }

    pub(crate) fn profiles_place(&self) -> ffi::ProfilesPlace {
        self.view.profiles.place
    }

    pub(crate) fn profile_focus(&self) -> i32 {
        self.view.profiles.focus
    }

    pub(crate) fn profile_spinner(&self) -> i32 {
        self.view.profiles.spinner
    }

    pub(crate) fn add_profile_tile(&self) -> bool {
        self.view.profiles.add_tile
    }

    pub(crate) fn chosen_profile(&self) -> QMap<QMapPair_QString_QVariant> {
        self.view.profiles.chosen.to_map()
    }

    pub(crate) fn profile_rows(&self) -> QList<i32> {
        let mut rows = QList::default();
        for &row in &self.view.profiles.rows {
            rows.append(row.repr);
        }
        rows
    }

    pub(crate) fn profile_row_focus(&self) -> i32 {
        self.view.profiles.row_focus
    }

    pub(crate) fn avatar_tab(&self) -> i32 {
        self.view.profiles.avatar_tab
    }

    pub(crate) fn avatar_focus(&self) -> i32 {
        self.view.profiles.avatar_focus
    }

    pub(crate) fn avatar_marked(&self) -> QString {
        QString::from(self.view.profiles.avatar_marked.as_str())
    }

    pub(crate) fn who_plays_focus(&self) -> i32 {
        self.view.profiles.who_plays_focus
    }

    pub(crate) fn who_plays_marked(&self) -> i32 {
        self.view.profiles.who_plays_marked
    }

    pub(crate) fn add_open(&self) -> bool {
        self.view.add.open
    }

    pub(crate) fn transfers_open(&self) -> bool {
        self.view.add.list
    }

    pub(crate) fn add_rows(&self) -> QList<i32> {
        self.view.add.rows.iter().map(|row| row.repr).collect()
    }

    pub(crate) fn add_focus(&self) -> i32 {
        self.view.add.focus
    }

    pub(crate) fn add_new_games(&self) -> i32 {
        self.view.add.new_games
    }

    pub(crate) fn add_programs(&self) -> i32 {
        self.view.add.programs
    }

    pub(crate) fn transfers(&self) -> QList<QVariant> {
        let transfers = self.view.add.transfers.iter();
        let transfers = transfers.map(TransferView::to_qt);
        transfers
            .map(|transfer| QVariant::from(&transfer))
            .collect()
    }

    pub(crate) fn transfer_focus(&self) -> i32 {
        self.view.add.transfer_focus
    }

    pub(crate) fn transfer_options_open(&self) -> bool {
        self.view.add.options.is_open
    }

    pub(crate) fn option_transfer(&self) -> QMap<QMapPair_QString_QVariant> {
        let transfer = self.view.add.options.transfer.as_ref();
        transfer.map(TransferView::to_qt).unwrap_or_default()
    }

    pub(crate) fn transfer_options(&self) -> QList<i32> {
        let entries = self.view.add.options.entries.iter();
        entries.map(|entry| entry.repr).collect()
    }

    pub(crate) fn transfer_option_focus(&self) -> i32 {
        self.view.add.options.focus
    }

    pub(crate) fn import_open(&self) -> bool {
        self.view.import.open
    }

    pub(crate) fn import_step(&self) -> ffi::ImportStep {
        self.view.import.step
    }

    pub(crate) fn import_drive(&self) -> QString {
        QString::from(self.view.import.drive.as_str())
    }

    pub(crate) fn import_checked(&self) -> i32 {
        self.view.import.checked
    }

    pub(crate) fn import_included(&self) -> QList<bool> {
        self.view.import.included.iter().copied().collect()
    }

    pub(crate) fn import_focus(&self) -> i32 {
        self.view.import.focus
    }

    pub(crate) fn import_selected(&self) -> i32 {
        self.view.import.selected
    }

    pub(crate) fn import_selected_bytes(&self) -> f64 {
        self.view.import.selected_bytes
    }

    pub(crate) fn import_needed_bytes(&self) -> f64 {
        self.view.import.needed_bytes
    }

    pub(crate) fn import_free_bytes(&self) -> f64 {
        self.view.import.free_bytes
    }

    pub(crate) fn import_fits(&self) -> bool {
        self.view.import.fits
    }

    pub(crate) fn import_games(&self) -> i32 {
        self.view.import.games
    }

    /// The game being copied, among those found; negative when none is.
    pub(crate) fn import_copying(&self) -> i32 {
        self.view.import.copying
    }

    pub(crate) fn import_index(&self) -> i32 {
        self.view.import.index
    }

    pub(crate) fn import_copied_bytes(&self) -> f64 {
        self.view.import.copied_bytes
    }

    pub(crate) fn import_total_bytes(&self) -> f64 {
        self.view.import.total_bytes
    }

    pub(crate) fn import_remaining_seconds(&self) -> i32 {
        self.view.import.remaining_seconds
    }

    pub(crate) fn imports_to_drive(&self) -> bool {
        self.view.import.to_drive
    }

    pub(crate) fn import_lost_drive(&self) -> bool {
        self.view.import.lost_drive
    }

    pub(crate) fn import_imported(&self) -> i32 {
        self.view.import.imported
    }

    pub(crate) fn import_updated(&self) -> i32 {
        self.view.import.updated
    }

    pub(crate) fn import_already(&self) -> i32 {
        self.view.import.already
    }

    pub(crate) fn import_held(&self) -> i32 {
        self.view.import.held
    }

    pub(crate) fn import_failures(&self) -> i32 {
        index(self.view.import.failures.len())
    }

    pub(crate) fn import_first_line(&self) -> i32 {
        self.view.import.first_line
    }

    pub(crate) fn import_drives(&self) -> QList<QVariant> {
        let mut drives = QList::default();
        for (label, bytes) in &self.view.import.drives {
            let mut drive = QMap::<QMapPair_QString_QVariant>::default();
            drive.insert(
                QString::from("label"),
                QVariant::from(&QString::from(label.as_str())),
            );
            drive.insert(QString::from("bytes"), QVariant::from(bytes));
            drives.append(QVariant::from(&drive));
        }
        drives
    }

    /// Tells the scan shown from every other.
    pub(crate) fn import_scan(&self) -> i32 {
        let found = self.view.import.found.as_ref();
        found
            .and_then(|found| i32::try_from(found.scan.0).ok())
            .unwrap_or_default()
    }

    /// How many games the scan found.
    pub(crate) fn import_found(&self) -> i32 {
        index(self.found_games().len())
    }

    /// How many of them are not on the console.
    pub(crate) fn import_new(&self) -> i32 {
        let new = self
            .found_games()
            .iter()
            .filter(|game| !game.already_on_console());
        index(new.count())
    }

    fn found_games(&self) -> &[Candidate] {
        let found = self.view.import.found.as_ref();
        found.map_or(&[], |found| &found.contents.games)
    }

    fn found_game(&self, found: i32) -> Option<&Candidate> {
        self.found_games().get(usize::try_from(found).ok()?)
    }

    pub(crate) fn found_title(&self, found: i32) -> QString {
        self.found_game(found)
            .map(|game| QString::from(game.title()))
            .unwrap_or_default()
    }

    pub(crate) fn found_bytes(&self, found: i32) -> f64 {
        self.found_game(found)
            .map_or(0.0, |game| bytes(game.size()))
    }

    pub(crate) fn found_on_console(&self, found: i32) -> bool {
        self.found_game(found)
            .is_some_and(Candidate::already_on_console)
    }

    pub(crate) fn found_runs(&self, found: i32) -> bool {
        self.found_game(found)
            .is_none_or(|game| !self.view.import.beyond.contains(&game.system()))
    }

    pub(crate) fn import_goes_into(&self) -> QList<i32> {
        self.view.import.goes_into.iter().copied().collect()
    }

    pub(crate) fn found_may_go_into_a_game(&self) -> bool {
        self.view.import.offers_destinations
    }

    pub(crate) fn destination_find(&self) -> i32 {
        self.view.import.destination_find
    }

    pub(crate) fn destinations(&self) -> QList<i32> {
        self.view.import.destinations.iter().copied().collect()
    }

    pub(crate) fn destination_focus(&self) -> i32 {
        self.view.import.destination_focus
    }

    pub(crate) fn found_cover(&self, found: i32) -> QString {
        let scan = self.view.import.found.as_ref().map(|found| found.scan);
        self.found_game(found)
            .filter(|game| game.has_cover())
            .and(usize::try_from(found).ok().zip(scan))
            .map(|(position, scan)| QString::from(covers::of_find(scan, position).as_str()))
            .unwrap_or_default()
    }

    fn found_program(&self, found: i32) -> Option<(usize, &FoundRecipe)> {
        let position = usize::try_from(found).ok()?;
        let recipes = &self.view.import.found.as_ref()?.contents.recipes;
        Some((position, recipes.get(position)?))
    }

    pub(crate) fn import_programs(&self) -> QList<i32> {
        let programs = self.view.import.programs.iter();
        programs.map(|standing| standing.repr).collect()
    }

    pub(crate) fn program_title(&self, found: i32) -> QString {
        let language = self.view.import.language.code();
        self.found_program(found)
            .map(|(_, found)| QString::from(found.recipe.title.in_language(language)))
            .unwrap_or_default()
    }

    pub(crate) fn program_bytes(&self, found: i32) -> f64 {
        self.found_program(found).map_or(0.0, |(_, found)| {
            let downloads = found.recipe.downloads.iter();
            bytes(downloads.map(|download| download.size).sum())
        })
    }

    pub(crate) fn program_cover(&self, found: i32) -> QString {
        let scan = self.view.import.found.as_ref().map(|found| found.scan);
        scan.zip(self.found_program(found))
            .filter(|(_, (_, found))| found.recipe.cover.is_some())
            .map(|(scan, (position, _))| QString::from(covers::of_recipe(scan, position).as_str()))
            .unwrap_or_default()
    }

    pub(crate) fn recipe(&self) -> QMap<QMapPair_QString_QVariant> {
        let recipe = self.view.import.recipe.as_ref();
        recipe.map(RecipeView::to_qt).unwrap_or_default()
    }

    pub(crate) fn recipe_files(&self) -> QList<QVariant> {
        let files = self.view.import.recipe.iter();
        files
            .flat_map(|recipe| &recipe.files)
            .map(|file| QVariant::from(&file.to_qt()))
            .collect()
    }

    pub(crate) fn recipe_supplies(&self) -> QList<QVariant> {
        let supplies = self.view.import.recipe.iter();
        supplies
            .flat_map(|recipe| &recipe.supplies)
            .map(|supply| QVariant::from(&supply.to_qt()))
            .collect()
    }

    pub(crate) fn recipe_focus(&self) -> i32 {
        self.view
            .import
            .recipe
            .as_ref()
            .map_or(0, |recipe| recipe.focus)
    }

    fn failure(&self, failure: i32) -> Option<&NotImported> {
        let failures = &self.view.import.failures;
        failures.get(usize::try_from(failure).ok()?)
    }

    pub(crate) fn failure_name(&self, failure: i32) -> QString {
        self.failure(failure)
            .map(|failure| QString::from(failure.file.file.as_str()))
            .unwrap_or_default()
    }

    pub(crate) fn failure_entry(&self, failure: i32) -> QString {
        self.failure(failure)
            .and_then(|failure| failure.file.entry.as_deref())
            .map(QString::from)
            .unwrap_or_default()
    }

    pub(crate) fn failure_reason(&self, failure: i32) -> ffi::ImportFailure {
        self.failure(failure)
            .map_or(ffi::ImportFailure::NotRecognised, |failure| {
                import_failure(failure.reason)
            })
    }

    pub(crate) fn failure_game(&self, failure: i32) -> QString {
        self.failure(failure)
            .and_then(|failure| failure.game.as_deref())
            .map(QString::from)
            .unwrap_or_default()
    }

    pub(crate) fn set_import_lines(self: Pin<&mut Self>, lines: i32) {
        let lines = usize::try_from(lines).unwrap_or_default();
        self.handle_now(Input::ImportLines(lines));
    }

    /// The extensions of the game files the console imports, as the player
    /// reads them.
    pub(crate) fn game_extensions(&self) -> QString {
        let extensions: Vec<_> = hearth_library::extensions(self.shell.library().systems())
            .into_iter()
            .map(|extension| format!(".{extension}"))
            .collect();
        QString::from(extensions.join(", ").as_str())
    }

    pub(crate) fn settings_place(&self) -> ffi::SettingsPlace {
        self.view.settings_place
    }

    pub(crate) fn update_step(&self) -> ffi::UpdateStep {
        self.view.update.step
    }

    pub(crate) fn update_version(&self) -> QString {
        QString::from(self.view.update.version.as_str())
    }

    pub(crate) fn update_percent(&self) -> i32 {
        self.view.update.percent
    }

    pub(crate) fn update_needs_charger(&self) -> bool {
        self.view.update.needs_charger
    }

    pub(crate) fn update_damaged(&self) -> bool {
        self.view.update.damaged
    }

    pub(crate) fn update_online(&self) -> bool {
        self.view.update.online
    }

    pub(crate) fn update_search(&self) -> ffi::UpdateSearch {
        self.view.update.search
    }

    pub(crate) fn update_end(&self) -> ffi::UpdateEnd {
        self.view.update.end
    }

    pub(crate) fn settings_section(&self) -> ffi::SettingsSection {
        self.view.settings_section
    }

    pub(crate) fn settings_rows(&self) -> QList<i32> {
        list(self.view.settings_rows.iter().map(|row| row.repr))
    }

    pub(crate) fn settings_focus(&self) -> i32 {
        self.view.settings_focus
    }

    pub(crate) fn settings_page_focus(&self) -> i32 {
        self.view.settings_page_focus
    }

    pub(crate) fn interface_size(&self) -> ffi::InterfaceSize {
        self.view.interface_size
    }

    pub(crate) fn ui_scale(&self) -> f64 {
        self.view.ui_scale
    }

    pub(crate) fn screen_off_minutes(&self) -> i32 {
        self.view.screen_off_minutes
    }

    pub(crate) fn sleep_minutes(&self) -> i32 {
        self.view.sleep_minutes
    }

    pub(crate) fn sleep_on_tv_minutes(&self) -> i32 {
        self.view.sleep_on_tv_minutes
    }

    pub(crate) fn picture(&self) -> ffi::Picture {
        self.view.picture
    }

    pub(crate) fn surround(&self) -> ffi::Surround {
        self.view.surround
    }

    pub(crate) fn fill_screen(&self) -> bool {
        self.view.fill_screen
    }

    pub(crate) fn text_subject(&self) -> ffi::TextSubject {
        self.view.text_subject.unwrap_or(ffi::TextSubject::NameText)
    }

    pub(crate) fn confirm_choice(&self) -> ffi::ConfirmChoice {
        self.view.confirm_choice
    }

    pub(crate) fn buttons_in_games(&self) -> ffi::ButtonLayout {
        self.view.buttons_in_games
    }

    pub(crate) fn interface_sounds(&self) -> bool {
        self.view.interface_sounds
    }

    pub(crate) fn keyboard_layout(&self) -> QString {
        self.view.keyboard_layout.into()
    }

    pub(crate) fn vibration(&self) -> bool {
        self.view.vibration
    }

    pub(crate) fn reduced_motion(&self) -> bool {
        self.view.reduced_motion
    }

    pub(crate) fn look_for_updates(&self) -> bool {
        self.view.look_for_updates
    }

    pub(crate) fn settings_sections(&self) -> QList<i32> {
        list(
            self.view
                .settings_sections
                .iter()
                .map(|section| section.repr),
        )
    }

    pub(crate) fn controllers_view(&self) -> &ControllersView {
        &self.view.connected
    }

    pub(crate) fn tested(&self) -> Option<&ControllerTest> {
        self.view.test.as_ref()
    }

    pub(crate) fn devices_view(&self) -> &DevicesView {
        &self.view.devices
    }

    pub(crate) fn drives_view(&self) -> &DrivesView {
        &self.view.drives
    }

    pub(crate) fn storage_view(&self) -> &StorageView {
        &self.view.storage
    }

    pub(crate) fn network_view(&self) -> &NetworkView {
        &self.view.network
    }

    pub(crate) fn console_version(&self) -> QString {
        QString::from(self.about.version.as_deref().unwrap_or_default())
    }

    pub(crate) fn processor(&self) -> QString {
        QString::from(self.about.processor.as_deref().unwrap_or_default())
    }

    pub(crate) fn memory_gb(&self) -> i32 {
        self.about
            .memory_gb
            .and_then(|memory| i32::try_from(memory).ok())
            .unwrap_or_default()
    }

    pub(crate) fn program_keyboard(&self) -> *mut TextEntryView {
        self.program_keyboard.as_mut_ptr()
    }

    pub(crate) fn program_keyboard_at_top(&self) -> bool {
        self.view.program_keyboard_at_top
    }

    pub(crate) fn text_entry(&self) -> *mut TextEntryView {
        self.text_entry.as_mut_ptr()
    }

    pub(crate) fn row_count(&self, _parent: &ffi::QModelIndex) -> i32 {
        index(self.rows.len())
    }

    pub(crate) fn data(&self, model_index: &ffi::QModelIndex, role: i32) -> QVariant {
        let game = self.game_at_row(model_index.row());
        let Some(title) = self.title(game) else {
            return QVariant::default();
        };
        match role - ItemDataRole::UserRole.repr {
            0 => QVariant::from(&game),
            1 => QVariant::from(&QString::from(title.title.as_str())),
            2 => QVariant::from(&title.is_app()),
            3 => QVariant::from(&cover_url(title)),
            4 => QVariant::from(&self.play(game).play_time.as_secs()),
            5 => self
                .play(game)
                .last_played
                .map(|played| QVariant::from(&unix_ms(played)))
                .unwrap_or_default(),
            _ => QVariant::default(),
        }
    }

    pub(crate) fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut names = QHash::default();
        for (role, name) in (ItemDataRole::UserRole.repr..).zip(ROLES) {
            names.insert(role, QByteArray::from(name));
        }
        names
    }
}

/// What the properties show, derived from the state after each input.
#[derive(Clone, PartialEq)]
struct View {
    screen: ffi::Screen,
    language: Language,
    library_open: bool,
    recent_games: Vec<i32>,
    recent_focus: i32,
    recent_slots: i32,
    library_tile: bool,
    library_games: i32,
    library_apps: i32,
    library_tabs: Vec<ffi::LibraryTab>,
    library_tab: ffi::LibraryTab,
    library_focus: i32,
    library_game: i32,
    suspended_game: i32,
    session_game: i32,
    session_installer: Option<TransferView>,
    save_error: ffi::SaveError,
    launched_game: i32,
    spinner_game: i32,
    launch_cancellable: bool,
    home_dialog: ffi::Dialog,
    home_dialog_focus: i32,
    menu_dialog: ffi::Dialog,
    menu_dialog_focus: i32,
    dialog_target: i32,
    options_open: bool,
    details_open: bool,
    options_game: i32,
    option_entries: Vec<ffi::GameOption>,
    option_focus: i32,
    option_title: Option<TitleView>,
    additions: AdditionsView,
    buttons_page: ButtonsPageView,
    button_labels: ffi::ButtonLabels,
    confirms_right: bool,
    menu_over_game: bool,
    menu_entries: Vec<ffi::MenuEntry>,
    menu_focus: i32,
    discs: DiscsView,
    request_pending: bool,
    writing: bool,
    power_rows: Vec<ffi::PowerRow>,
    power_focus: i32,
    critical_focus: i32,
    system_layer_open: bool,
    critical_in_front: bool,
    critical_seconds: i32,
    critical_request: i32,
    critical_over_game: bool,
    lost_dialog_open: bool,
    lost_dialog_over_power_menu: bool,
    lost_players: Vec<u32>,
    layers_over_game: bool,
    volume: i32,
    muted: bool,
    battery: Option<Battery>,
    brightness: i32,
    session_seconds: i32,
    played_seconds: i32,
    screen_choice: ffi::DisplayMode,
    display_mode: ffi::DisplayMode,
    notices: Vec<NoticeView>,
    indicator_level: ffi::Level,
    indicator_percent: i32,
    indicator_muted: bool,
    indicator_shown: bool,
    players: Vec<i32>,
    no_controller_open: bool,
    touch_dismisses: bool,
    touch_acts: bool,
    focus_hidden: bool,
    controller_prompt: ffi::ControllerPrompt,
    /// The name of the controller it is about, if one.
    prompted_controller: String,
    system_focus: ffi::SystemButton,
    first_boot: FirstBootView,
    installer: InstallerView,
    settings_open: bool,
    network_sets_clock: bool,
    add: AddView,
    import: ImportView,
    profiles: ProfilesView,
    update: UpdateView,
    settings_place: ffi::SettingsPlace,
    settings_section: ffi::SettingsSection,
    settings_sections: Vec<ffi::SettingsSection>,
    network: NetworkView,
    storage: StorageView,
    drives: DrivesView,
    devices: DevicesView,
    connected: ControllersView,
    /// None while no controller is tested.
    test: Option<ControllerTest>,
    settings_rows: Vec<ffi::SettingsRow>,
    settings_focus: i32,
    settings_page_focus: i32,
    interface_size: ffi::InterfaceSize,
    ui_scale: f64,
    screen_off_minutes: i32,
    sleep_minutes: i32,
    sleep_on_tv_minutes: i32,
    picture: ffi::Picture,
    surround: ffi::Surround,
    fill_screen: bool,
    confirm_choice: ffi::ConfirmChoice,
    /// What text entry asks for; none while it is closed.
    text_subject: Option<ffi::TextSubject>,
    buttons_in_games: ffi::ButtonLayout,
    interface_sounds: bool,
    keyboard_layout: &'static str,
    program_keyboard_at_top: bool,
    vibration: bool,
    reduced_motion: bool,
    look_for_updates: bool,
    /// What the open game, or the last one, sees for each button; none before
    /// the first.
    game_buttons: Option<GameButtons>,
}

/// The list of the discs of the game in front.
#[derive(Clone, PartialEq)]
struct DiscsView {
    numbers: Vec<i32>,
    /// The disc in the drive.
    current: i32,
    /// The focused disc; -1 while the list is closed.
    focus: i32,
}

impl DiscsView {
    fn of(shell: &Shell) -> Self {
        let discs = shell.discs();
        let numbers = discs.map_or(&[][..], |discs| &discs.numbers);
        Self {
            numbers: numbers
                .iter()
                .map(|&number| i32::try_from(number).unwrap_or(i32::MAX))
                .collect(),
            current: optional_index(discs.map(|discs| discs.current)),
            focus: optional_index(shell.disc_menu()),
        }
    }
}

/// The page of the buttons of a game.
#[derive(Clone, PartialEq)]
struct ButtonsPageView {
    open: bool,
    layout: ffi::GameLayout,
    /// The buttons of the controller.
    buttons: Vec<ControllerButtonView>,
    /// The focused button; -1 for the layout.
    focus: i32,
    /// The buttons of the game's console, each with its place.
    choices: Vec<(ffi::GameButtonMark, ControllerButton)>,
    /// The focused choice; -1 while the list is closed.
    choice_focus: i32,
}

/// A button of the controller, beside its drawing.
#[derive(Clone, PartialEq)]
struct ControllerButtonView {
    place: ControllerButton,
    /// What it does in the game, if anything.
    mark: Option<ffi::GameButtonMark>,
    left: bool,
}

impl ButtonsPageView {
    fn of(shell: &Shell) -> Self {
        let options = shell.options();
        let page = options.and_then(|options| options.buttons_page());
        let places = shell.placed_buttons();
        let focused = page.and_then(|page| {
            ButtonsPage::positions()
                .position(|(position, _)| page.focus == ButtonsFocus::Button(position))
        });
        let buttons = ButtonsPage::positions().map(|(position, side)| ControllerButtonView {
            place: controller_button(position),
            mark: places
                .as_ref()
                .and_then(|places| places.at(position))
                .map(game_button_mark),
            left: side == Side::Left,
        });
        let choices: Vec<_> = places.iter().flat_map(ButtonPlaces::iter).collect();
        let chosen = shell.button_choice().and_then(|choice| {
            choices
                .iter()
                .position(|&(button, _)| button == choice.focus)
        });
        Self {
            open: page.is_some(),
            layout: options.map_or(ffi::GameLayout::ConsoleLayout, |options| {
                game_layout(shell.layout_choice(options.game))
            }),
            buttons: buttons.collect(),
            focus: optional_index(focused),
            choice_focus: optional_index(chosen),
            choices: choices
                .into_iter()
                .map(|(button, place)| (game_button_mark(button), controller_button(place)))
                .collect(),
        }
    }
}

/// The page "Add" and its list of transfers.
#[derive(Clone, PartialEq)]
struct AddView {
    open: bool,
    /// Whether the list shows in place of the rows.
    list: bool,
    rows: Vec<ffi::AddRow>,
    /// A position among the rows; -1 while the list shows.
    focus: i32,
    /// -1 while it is not known.
    new_games: i32,
    programs: i32,
    transfers: Vec<TransferView>,
    /// A position among them; -1 while the list is closed.
    transfer_focus: i32,
    options: TransferOptionsView,
}

impl AddView {
    fn of(shell: &Shell) -> Self {
        let rows = shell.add_rows();
        let focus = shell.add_focus();
        let listed = shell.listed();
        Self {
            open: shell.add_open(),
            list: shell.transfers_open(),
            rows: rows.iter().copied().map(add_row).collect(),
            focus: optional_index(rows.iter().position(|&row| Some(row) == focus)),
            new_games: optional_index(shell.import().counted_new_games()),
            programs: index(shell.programs_on_drives()),
            transfers: listed
                .iter()
                .filter_map(|&listed| TransferView::of(shell, listed))
                .collect(),
            transfer_focus: optional_index(
                listed
                    .iter()
                    .position(|&listed| Some(listed) == shell.listed_focus()),
            ),
            options: TransferOptionsView::of(shell),
        }
    }

    fn after(self, before: &Self) -> Self {
        if !self.open {
            return Self {
                open: false,
                options: TransferOptionsView {
                    is_open: false,
                    ..before.options.clone()
                },
                ..before.clone()
            };
        }
        Self {
            options: self.options.after(&before.options),
            ..self
        }
    }
}

/// The options of a transfer, which stay as they were while they close.
#[derive(Clone, Default, PartialEq)]
struct TransferOptionsView {
    is_open: bool,
    transfer: Option<TransferView>,
    entries: Vec<ffi::TransferOption>,
    focus: i32,
}

impl TransferOptionsView {
    fn of(shell: &Shell) -> Self {
        let Some((entry, focus)) = shell.transfer_options() else {
            return Self::default();
        };
        let entries = shell.transfer_actions(entry);
        Self {
            is_open: true,
            transfer: TransferView::of(shell, Listed::Transfer(entry.transfer.id)),
            entries: entries
                .iter()
                .map(|&action| transfer_option(action, entry))
                .collect(),
            focus: optional_index(entries.iter().position(|&action| action == focus)),
        }
    }

    fn after(self, before: &Self) -> Self {
        if self.is_open {
            self
        } else {
            Self {
                is_open: false,
                ..before.clone()
            }
        }
    }
}

/// An entry of the list of transfers.
#[derive(Clone, PartialEq)]
struct TransferView {
    /// The title of the only game; empty for several.
    title: String,
    games: i32,
    /// Its address; empty without one.
    cover: String,
    /// Empty for a drive.
    origin: String,
    /// The label of the drive.
    drive: String,
    from_drive: bool,
    state: ffi::TransferState,
    copied_bytes: f64,
    total_bytes: f64,
    remaining_seconds: i32,
}

impl TransferView {
    fn of(shell: &Shell, listed: Listed) -> Option<Self> {
        match listed {
            Listed::Import => Self::of_import(shell),
            Listed::Transfer(id) => {
                let entry = shell.transfers().get(id)?;
                Some(Self::of_entry(shell, entry))
            }
        }
    }

    fn of_entry(shell: &Shell, entry: &Entry) -> Self {
        let transfer = &entry.transfer;
        let from_drive = transfer.carrier == Carrier::Drive;
        let (origin, drive) = if from_drive {
            (String::new(), transfer.origin.clone())
        } else {
            (transfer.origin.clone(), String::new())
        };
        Self {
            title: transfer.title.clone(),
            games: 1,
            cover: if transfer.has_cover {
                covers::of_transfer(transfer.id)
            } else {
                String::new()
            },
            origin,
            drive,
            from_drive,
            state: transfer_state(shell, entry),
            copied_bytes: bytes(transfer.progress.received),
            total_bytes: bytes(transfer.size),
            remaining_seconds: optional_seconds(shell.transfer_remaining(transfer.id)),
        }
    }

    fn of_import(shell: &Shell) -> Option<Self> {
        let copying = shell.import().copying()?;
        let found = copying.found();
        let game = |game: usize| found.contents.games.get(game);
        let (copied, total) = copying.progress();
        Some(Self {
            title: match copying.games() {
                &[only] => game(only).map_or_else(String::new, |game| game.title().into()),
                _ => String::new(),
            },
            games: index(copying.games().len()),
            cover: copying
                .game()
                .filter(|&at| game(at).is_some_and(Candidate::has_cover))
                .map(|at| covers::of_find(found.scan, at))
                .unwrap_or_default(),
            origin: String::new(),
            drive: copying.label().unwrap_or_default().into(),
            from_drive: true,
            state: ffi::TransferState::TransferCopying,
            copied_bytes: bytes(copied),
            total_bytes: bytes(total),
            remaining_seconds: import_remaining(shell),
        })
    }

    fn to_qt(&self) -> QMap<QMapPair_QString_QVariant> {
        let text = |text: &str| QVariant::from(&QString::from(text));
        let mut transfer = QMap::<QMapPair_QString_QVariant>::default();
        for (name, value) in [
            ("title", text(&self.title)),
            ("games", QVariant::from(&self.games)),
            ("cover", text(&self.cover)),
            ("origin", text(&self.origin)),
            ("drive", text(&self.drive)),
            ("fromDrive", QVariant::from(&self.from_drive)),
            ("state", QVariant::from(&self.state.repr)),
            ("copied", QVariant::from(&self.copied_bytes)),
            ("total", QVariant::from(&self.total_bytes)),
            ("remaining", QVariant::from(&self.remaining_seconds)),
        ] {
            transfer.insert(QString::from(name), value);
        }
        transfer
    }
}

/// -1 until the rate is steady.
fn import_remaining(shell: &Shell) -> i32 {
    optional_seconds(shell.import_remaining())
}

/// -1 for none.
fn optional_seconds(seconds: Option<u64>) -> i32 {
    seconds.map_or(-1, |seconds| i32::try_from(seconds).unwrap_or(i32::MAX))
}

fn transfer_state(shell: &Shell, entry: &Entry) -> ffi::TransferState {
    let id = entry.transfer.id;
    match (entry.transfer.hold, entry.phase) {
        (_, Phase::Open) if shell.installer_opening(id) => ffi::TransferState::TransferOpening,
        (_, Phase::Open) if shell.installer_waits(id) => ffi::TransferState::TransferOpen,
        (_, Phase::Open | Phase::Installing) => ffi::TransferState::TransferInstalling,
        _ if entry.installer.is_some() && shell.installer_of(id).is_none() => {
            ffi::TransferState::TransferNeedsDrive
        }
        (Some(Hold::Needs(Need::Answer)), _) => ffi::TransferState::TransferNeedsAnswer,
        (Some(Hold::Paused), _) => ffi::TransferState::TransferPaused,
        (Some(Hold::Needs(Need::OtherFiles)), _) => ffi::TransferState::TransferNeedsFiles,
        (Some(Hold::Needs(Need::Drive)), _) => ffi::TransferState::TransferNeedsDrive,
        (Some(Hold::Needs(Need::GamesDrive)), _) => ffi::TransferState::TransferNeedsGamesDrive,
        (Some(Hold::Failed(failure)), _) => match failure {
            TransferFailure::DamagedFile => ffi::TransferState::TransferDamaged,
            TransferFailure::NotEnoughSpace => ffi::TransferState::TransferTooLarge,
            TransferFailure::NeedsNewerHearth => ffi::TransferState::TransferTooRecent,
            TransferFailure::UnreadableDrive => ffi::TransferState::TransferDriveUnreadable,
            TransferFailure::CannotPrepare => ffi::TransferState::TransferNotPrepared,
            TransferFailure::NotInstalled => ffi::TransferState::TransferNotInstalled,
        },
        (None, Phase::Waiting) => ffi::TransferState::TransferWaiting,
        (None, Phase::WaitingForOrigin) if entry.transfer.carrier == Carrier::Drive => {
            ffi::TransferState::TransferNeedsDrive
        }
        (None, Phase::WaitingForOrigin) => ffi::TransferState::TransferWaitingForNetwork,
        (None, Phase::Copying) => ffi::TransferState::TransferCopying,
    }
}

fn transfer_option(action: TransferAction, entry: &Entry) -> ffi::TransferOption {
    match (action, entry.transfer.hold) {
        (TransferAction::Pause, _) => ffi::TransferOption::PauseTransfer,
        (TransferAction::Remove, _) => ffi::TransferOption::RemoveTransfer,
        (TransferAction::GoOn, Some(Hold::Failed(_))) => ffi::TransferOption::RetryTransfer,
        (TransferAction::GoOn, Some(Hold::Needs(_))) => ffi::TransferOption::ContinueTransfer,
        (TransferAction::Open, _) if entry.phase == Phase::Open => {
            ffi::TransferOption::ResumeTransfer
        }
        (TransferAction::Open, Some(Hold::Needs(_))) => ffi::TransferOption::AnswerTransfer,
        (TransferAction::Open, _) => ffi::TransferOption::OpenTransfer,
        (TransferAction::GoOn, _) => ffi::TransferOption::ResumeTransfer,
    }
}

/// The Import screen.
#[derive(Clone, PartialEq)]
struct ImportView {
    open: bool,
    step: ffi::ImportStep,
    /// The label and the bytes of each drive.
    drives: Vec<(String, f64)>,
    /// The label of the drive read.
    drive: String,
    checked: i32,
    found: Option<Arc<Found>>,
    /// The systems whose games the console cannot run.
    beyond: Vec<SystemId>,
    /// Whether each game found is chosen.
    included: Vec<bool>,
    /// The game of the library that each one goes into; -1 for a new game.
    goes_into: Vec<i32>,
    /// Whether the player may say which game the focused one is for.
    offers_destinations: bool,
    /// The game found whose list of destinations is open, or was last; -1 before the first.
    destination_find: i32,
    /// The games of the library that it lists; -1 for a new game.
    destinations: Vec<i32>,
    destination_focus: i32,
    /// The focused drive or game found, or recipe after the games; -1 for the
    /// button.
    focus: i32,
    selected: i32,
    selected_bytes: f64,
    /// What those take at the place that `free_bytes` is about.
    needed_bytes: f64,
    /// What games may still take where they go; negative while unknown.
    free_bytes: f64,
    fits: bool,
    /// The games of the import that copies or ended.
    games: i32,
    /// The game being copied, a position among those found; -1 for none.
    copying: i32,
    /// Its position among the games of the import.
    index: i32,
    copied_bytes: f64,
    total_bytes: f64,
    /// -1 until the rate is steady.
    remaining_seconds: i32,
    imported: i32,
    /// The games of the console that changed, when nothing else was imported.
    updated: i32,
    already: i32,
    held: i32,
    failures: Arc<[NotImported]>,
    first_line: i32,
    /// Whether the games go to a drive.
    to_drive: bool,
    /// Whether that drive was removed.
    lost_drive: bool,
    /// What the console has of the program of each recipe found.
    programs: Vec<ffi::ProgramStanding>,
    /// That of the titles of those programs.
    language: Language,
    /// The page of the recipe that is open, or was last.
    recipe: Option<RecipeView>,
}

impl ImportView {
    fn of(shell: &Shell) -> Self {
        let import = shell.import();
        let copying = import.copying();
        let outcome = import.outcome();
        let found = import.found().or(copying.map(Copying::found)).cloned();
        let games = found.as_ref().map_or(0, |found| found.contents.games.len());
        let programs = found.as_ref().map_or_else(Vec::new, |found| {
            let recipes = found.contents.recipes.iter();
            recipes
                .map(|found| program_standing(shell, &found.recipe))
                .collect()
        });
        let place = |game: Option<GameId>| {
            optional_index(game.and_then(|game| shell.library().position(&game)))
        };
        let mut goes_into: Vec<_> = (0..games)
            .map(|game| place(import.goes_into(game)))
            .collect();
        if let Some(copying) = copying {
            for (&game, candidate) in copying.games().iter().zip(copying.candidates().iter()) {
                if let Some(into) = goes_into.get_mut(game) {
                    *into = place(candidate.goes_into().copied());
                }
            }
        }
        let destination = import.destination();
        let (selected, selected_bytes) = import.selection();
        let (needed, free) = shell.selection_room();
        let (copied, total) = copying.map_or((0, 0), Copying::progress);
        Self {
            open: shell.import_open(),
            step: import_step(import.step().unwrap_or(ImportStep::NoDrive)),
            drives: import
                .drives()
                .map(|drive| (drive.label.clone().unwrap_or_default(), bytes(drive.size)))
                .collect(),
            drive: import
                .drive()
                .and_then(|drive| drive.label.clone())
                .unwrap_or_default(),
            checked: i32::try_from(import.files_checked()).unwrap_or(i32::MAX),
            beyond: shell.library().beyond().to_vec(),
            included: (0..games).map(|game| import.is_included(game)).collect(),
            goes_into,
            offers_destinations: shell.offers_destinations(),
            destination_find: optional_index(destination.map(DestinationPage::find)),
            destinations: destination.map_or_else(Vec::new, |page| {
                page.games().iter().map(|&game| place(game)).collect()
            }),
            destination_focus: optional_index(destination.map(DestinationPage::focus)),
            found,
            focus: optional_index(
                import
                    .focused_drive()
                    .or(import.focused_game())
                    .or(import.focused_recipe().map(|recipe| games + recipe)),
            ),
            selected: index(selected),
            selected_bytes: bytes(selected_bytes),
            needed_bytes: bytes(needed),
            free_bytes: free.map_or(-1.0, bytes),
            fits: shell.selection_fits(),
            games: index(
                copying
                    .map(|copying| copying.games().len())
                    .or(outcome.map(Outcome::games))
                    .unwrap_or_default(),
            ),
            copying: optional_index(copying.and_then(Copying::game)),
            index: index(copying.map_or(0, Copying::index)),
            copied_bytes: bytes(copied),
            total_bytes: bytes(total),
            remaining_seconds: import_remaining(shell),
            imported: index(outcome.map_or(0, Outcome::imported)),
            updated: index(outcome.map_or(0, Outcome::updated)),
            already: index(outcome.map_or(0, Outcome::already_on_console)),
            held: index(outcome.map_or(0, Outcome::held)),
            failures: outcome.map_or_else(
                || Arc::from([]),
                |outcome| Arc::clone(outcome.not_imported()),
            ),
            first_line: index(outcome.map_or(0, Outcome::first_line)),
            to_drive: shell.imports_to_drive(),
            lost_drive: outcome.is_some_and(Outcome::lost_its_place),
            programs,
            language: shell.language(),
            recipe: RecipeView::of(shell),
        }
    }

    /// What a page of a recipe, or a list of games, that closes shows stands, for its dialog that
    /// fades out.
    fn after(self, before: &Self) -> Self {
        if !self.open {
            return Self {
                open: false,
                ..before.clone()
            };
        }
        let mut view = Self {
            recipe: self.recipe.or_else(|| before.recipe.clone()),
            ..self
        };
        if view.destination_find < 0 {
            view.destination_find = before.destination_find;
            view.destinations.clone_from(&before.destinations);
            view.destination_focus = before.destination_focus;
        }
        view
    }
}

/// The page of a recipe.
#[derive(Clone, PartialEq)]
struct RecipeView {
    title: String,
    app: bool,
    version: String,
    /// Empty for several.
    licence: String,
    build: ffi::ProgramBuild,
    builder: String,
    /// Who publishes its other parts.
    publishers: String,
    network: bool,
    drives: bool,
    player_name: bool,
    bytes: f64,
    installed: bool,
    updates: bool,
    older: bool,
    refusal: Option<RecipeRefusal>,
    said: String,
    files: Vec<PlayerFileView>,
    /// The label of the file whose list is open.
    choosing: String,
    supplies: Vec<SupplyView>,
    focus: i32,
}

#[derive(Clone, PartialEq)]
struct PlayerFileView {
    label: String,
    /// Of what is chosen; empty until something is.
    name: String,
    from: ffi::SupplyFrom,
    optional: bool,
    offered: bool,
}

#[derive(Clone, PartialEq)]
struct SupplyView {
    name: String,
    from: ffi::SupplyFrom,
    checked: bool,
}

impl RecipeView {
    fn of(shell: &Shell) -> Option<Self> {
        let page = shell.import().recipe()?;
        let recipe = &page.found()?.recipe;
        let language = shell.language().code();
        let (build, builder) = match &recipe.build {
            Build::Official => (ffi::ProgramBuild::OfficialBuild, ""),
            Build::Rebuilt { builder } => (ffi::ProgramBuild::RebuiltBuild, builder.as_str()),
            Build::Modified { builder } => (ffi::ProgramBuild::ModifiedBuild, builder.as_str()),
        };
        let publishers = recipe.downloads.iter();
        let publishers: BTreeSet<_> = publishers
            .filter_map(|download| Some(download.publisher.as_ref()?.name.as_str()))
            .collect();
        let licence = &recipe.licence;
        let files = recipe.files.iter().enumerate();
        let choosing = page.choosing();
        Some(Self {
            title: recipe.title.in_language(language).to_owned(),
            app: recipe.kind == Kind::App,
            version: recipe.version.clone(),
            licence: if licence.is_several() {
                String::new()
            } else {
                licence.as_str().to_owned()
            },
            build,
            builder: builder.to_owned(),
            publishers: publishers.into_iter().collect::<Vec<_>>().join(", "),
            network: recipe.network,
            drives: recipe.drives,
            player_name: recipe.receives_player_name(),
            bytes: bytes(page.sizes().copied),
            installed: page.replaces_installed(),
            updates: page.is_update(),
            older: page.is_older(),
            refusal: shell.recipe_refusal(),
            said: shell.recipe_said().unwrap_or_default().to_owned(),
            files: files
                .map(|(position, file)| {
                    let supply = page.supplied(position);
                    PlayerFileView {
                        label: file.label.in_language(language).to_owned(),
                        from: supply_from(supply.as_ref()),
                        name: supply.map(|supply| supply.name).unwrap_or_default(),
                        optional: file.optional,
                        offered: !page.supplies(position).is_empty(),
                    }
                })
                .collect(),
            choosing: choosing
                .and_then(|(file, _)| recipe.files.get(file))
                .map(|file| file.label.in_language(language).to_owned())
                .unwrap_or_default(),
            supplies: choosing.map_or_else(Vec::new, |(file, _)| {
                let chosen = page.chosen(file);
                let supplies = page.supplies(file).into_iter().enumerate();
                supplies
                    .map(|(index, supply)| SupplyView::of(supply, chosen == Some(index)))
                    .collect()
            }),
            focus: match (choosing, page.focus()) {
                (Some((_, focus)), _) => index(focus),
                (None, Some(RecipeRow::File(file))) => index(file + 1),
                (None, Some(RecipeRow::Install) | None) => 0,
            },
        })
    }

    fn to_qt(&self) -> QMap<QMapPair_QString_QVariant> {
        let text = |text: &str| QVariant::from(&QString::from(text));
        let refusal = self.refusal.as_ref();
        map([
            ("title", text(&self.title)),
            ("app", QVariant::from(&self.app)),
            ("version", text(&self.version)),
            ("licence", text(&self.licence)),
            ("build", QVariant::from(&self.build.repr)),
            ("builder", text(&self.builder)),
            ("publishers", text(&self.publishers)),
            ("network", QVariant::from(&self.network)),
            ("drives", QVariant::from(&self.drives)),
            ("playerName", QVariant::from(&self.player_name)),
            ("bytes", QVariant::from(&self.bytes)),
            ("installed", QVariant::from(&self.installed)),
            ("updates", QVariant::from(&self.updates)),
            ("older", QVariant::from(&self.older)),
            (
                "refusal",
                QVariant::from(&refusal.map_or(-1, |refusal| recipe_refusal(refusal).repr)),
            ),
            ("refusalName", text(refusal.map_or("", refused_name))),
            ("said", text(&self.said)),
            ("choosing", text(&self.choosing)),
        ])
    }
}

impl PlayerFileView {
    fn to_qt(&self) -> QMap<QMapPair_QString_QVariant> {
        map([
            ("label", QVariant::from(&QString::from(self.label.as_str()))),
            ("name", QVariant::from(&QString::from(self.name.as_str()))),
            ("from", QVariant::from(&self.from.repr)),
            ("optional", QVariant::from(&self.optional)),
            ("offered", QVariant::from(&self.offered)),
        ])
    }
}

impl SupplyView {
    fn of(supply: Option<Supply>, checked: bool) -> Self {
        Self {
            from: supply_from(supply.as_ref()),
            name: supply.map(|supply| supply.name).unwrap_or_default(),
            checked,
        }
    }

    fn to_qt(&self) -> QMap<QMapPair_QString_QVariant> {
        map([
            ("name", QVariant::from(&QString::from(self.name.as_str()))),
            ("from", QVariant::from(&self.from.repr)),
            ("checked", QVariant::from(&self.checked)),
        ])
    }
}

/// The profiles, the Profiles screen and "Who's playing?".
#[derive(Clone, PartialEq)]
struct ProfilesView {
    listed: Vec<ProfileView>,
    current: i32,
    open: bool,
    place: ffi::ProfilesPlace,
    focus: i32,
    spinner: i32,
    add_tile: bool,
    /// The profile that a page, a step of the first boot or a dialog is about.
    chosen: ProfileView,
    /// Whether one is, now.
    about_chosen: bool,
    rows: Vec<ffi::ProfileRow>,
    row_focus: i32,
    avatar_tab: i32,
    avatar_focus: i32,
    /// The picture with the mark; empty for none.
    avatar_marked: String,
    who_plays_focus: i32,
    who_plays_marked: i32,
}

#[derive(Clone, Default, PartialEq)]
pub struct ProfileView {
    /// The number of a default name; 0 for a name the player chose.
    number: i32,
    /// The name the player chose; empty for a default name.
    name: String,
    avatar: String,
}

impl ProfileView {
    pub fn of(profile: &Profile) -> Self {
        let (number, name) = match &profile.name {
            ProfileName::Default(number) => (i32::try_from(*number).unwrap_or(i32::MAX), ""),
            ProfileName::Chosen(name) => (0, name.as_str()),
        };
        Self {
            number,
            name: name.to_owned(),
            avatar: profile.avatar.clone(),
        }
    }

    pub fn to_map(&self) -> QVariantMap {
        let mut map = QMap::default();
        map.insert(QString::from("number"), QVariant::from(&self.number));
        for (key, value) in [("name", &self.name), ("avatar", &self.avatar)] {
            map.insert(
                QString::from(key),
                QVariant::from(&QString::from(value.as_str())),
            );
        }
        map
    }
}

impl ProfilesView {
    fn of(shell: &Shell, dialog: Option<Dialog>) -> Self {
        let profiles = shell.profiles();
        let rows = shell.profile_rows();
        let first_boot = shell.first_boot();
        let asked = matches!(
            dialog.map(|dialog| dialog.confirm),
            Some(Confirm::SwitchProfile { .. } | Confirm::RemoveProfile)
        );
        Self {
            listed: profiles.listed().map(ProfileView::of).collect(),
            current: index(profiles.current_index()),
            open: shell.profiles_open(),
            place: match profiles.place() {
                ProfilesPlace::Profiles => ffi::ProfilesPlace::AtProfiles,
                ProfilesPlace::Page => ffi::ProfilesPlace::AtProfilePage,
                ProfilesPlace::Picture => ffi::ProfilesPlace::AtProfilePicture,
                ProfilesPlace::New => ffi::ProfilesPlace::AtNewProfile,
            },
            focus: index(profiles.focus()),
            spinner: optional_index(profiles.spinner()),
            add_tile: profiles.add_tile(),
            chosen: profiles.focused().map(ProfileView::of).unwrap_or_default(),
            about_chosen: asked
                || first_boot.is_some_and(|first_boot| first_boot.step() == Step::Profile)
                || matches!(
                    profiles.place(),
                    ProfilesPlace::Page | ProfilesPlace::Picture
                ),
            row_focus: optional_index(rows.iter().position(|&row| row == shell.profile_row())),
            rows: rows
                .into_iter()
                .map(|row| match row {
                    ProfileRow::Name => ffi::ProfileRow::ProfileNameRow,
                    ProfileRow::Picture => ffi::ProfileRow::ProfilePictureRow,
                    ProfileRow::Remove => ffi::ProfileRow::RemoveProfileRow,
                })
                .collect(),
            avatar_tab: index(profiles.collection()),
            avatar_focus: index(profiles.picture()),
            avatar_marked: match profiles.place() {
                ProfilesPlace::Picture => profiles
                    .focused()
                    .map(|profile| profile.avatar.clone())
                    .unwrap_or_default(),
                _ => profiles.adding().unwrap_or_default().to_owned(),
            },
            who_plays_focus: optional_index(shell.who_plays().map(|(_, profile)| profile)),
            who_plays_marked: index(profiles.next_index()),
        }
    }

    /// What a page or a dialog that closes shows stands while it fades out,
    /// and so does what the screen does.
    fn after(mut self, before: &Self) -> Self {
        if !self.about_chosen {
            self.chosen.clone_from(&before.chosen);
            self.rows.clone_from(&before.rows);
            self.row_focus = before.row_focus;
        }
        if !matches!(
            self.place,
            ffi::ProfilesPlace::AtProfilePicture | ffi::ProfilesPlace::AtNewProfile
        ) {
            self.avatar_marked.clone_from(&before.avatar_marked);
        }
        if !self.open {
            self.spinner = before.spinner;
        }
        if self.who_plays_focus < 0 {
            self.who_plays_marked = before.who_plays_marked;
        }
        self
    }
}

/// What the options panel and the details page tell of a game.
#[derive(Clone, PartialEq)]
struct TitleView {
    /// The console runs it.
    runs: bool,
    system: ffi::System,
    size: u64,
    added: i64,
    play_seconds: u64,
    last_played: Option<i64>,
    /// The console did not keep up with it the last times it was played.
    slow: bool,
}

impl TitleView {
    fn of(game: &Game, play: Play, runs: bool) -> Self {
        Self {
            runs,
            system: system(game.system),
            size: game.size,
            added: unix_ms(game.added),
            play_seconds: play.play_time.as_secs(),
            last_played: play.last_played.map(unix_ms),
            slow: game.slow,
        }
    }
}

/// The version of the game of the options panel, and what was added to it.
#[derive(Clone, PartialEq)]
struct AdditionsView {
    /// The page of what was added is open.
    open: bool,
    /// The rows of the details that open something.
    rows: Vec<ffi::DetailsRow>,
    /// The place of the focused one; -1 without any.
    details_focus: i32,
    /// Empty when it is not known.
    version: String,
    added: Vec<Addition>,
    first_line: i32,
    /// The rows of the previous version show.
    has_previous: bool,
    previous_version: String,
    previous_bytes: f64,
    /// 0 to go back to it and 1 to delete it; -1 without these rows.
    previous_focus: i32,
}

impl AdditionsView {
    fn of(shell: &Shell) -> Self {
        let options = shell.options();
        let game = options.map(|options| options.game);
        let additions = game.and_then(|game| shell.additions(game));
        let rows = game.map_or_else(Vec::new, |game| shell.details_rows(game));
        let moved = match options.and_then(|options| options.page) {
            Some(GamePage::Details(focus)) => focus,
            _ => None,
        };
        let focus = game.and_then(|game| shell.details_focus(game, moved));
        let page = match options.and_then(|options| options.page) {
            Some(GamePage::Additions(page)) => Some(page),
            _ => None,
        };
        let previous_rows = game.map_or(&[][..], |game| shell.previous_rows(game));
        let previous = additions.and_then(|additions| additions.previous.as_ref());
        Self {
            open: page.is_some(),
            details_focus: optional_index(
                focus.and_then(|focus| rows.iter().position(|&row| row == focus)),
            ),
            rows: rows
                .into_iter()
                .map(|row| match row {
                    DetailsRow::Additions => ffi::DetailsRow::AdditionsRow,
                    DetailsRow::Remove => ffi::DetailsRow::RemoveRow,
                })
                .collect(),
            version: additions
                .and_then(|additions| additions.version.clone())
                .unwrap_or_default(),
            added: additions.map_or_else(Vec::new, |additions| additions.added.clone()),
            first_line: index(page.map_or(0, |page| page.first_line)),
            has_previous: !previous_rows.is_empty(),
            previous_version: previous
                .and_then(|previous| previous.version.clone())
                .unwrap_or_default(),
            previous_bytes: previous.map_or(0.0, |previous| bytes(previous.size)),
            previous_focus: optional_index(
                page.and_then(|page| previous_rows.iter().position(|&row| row == page.focus)),
            ),
        }
    }
}

/// The update of the system.
#[derive(Clone, PartialEq)]
struct UpdateView {
    step: ffi::UpdateStep,
    version: String,
    /// -1 unless it is being applied.
    percent: i32,
    end: ffi::UpdateEnd,
    needs_charger: bool,
    damaged: bool,
    online: bool,
    search: ffi::UpdateSearch,
}

impl UpdateView {
    fn of(shell: &Shell) -> Self {
        let update = shell.system_update();
        Self {
            step: match shell.settings_screen().place() {
                Place::UpdateStage { step, .. } => update_step(step),
                _ => ffi::UpdateStep::NoUpdateStep,
            },
            version: shell.update_version().unwrap_or_default().to_owned(),
            percent: match update.progress() {
                Progress::Applying { percent, .. } => i32::from(*percent),
                _ => -1,
            },
            end: match update.progress() {
                Progress::None | Progress::Applying { .. } => ffi::UpdateEnd::NoEnd,
                Progress::Ready { .. } => ffi::UpdateEnd::ReadyToRestart,
                Progress::Stopped { stop, .. } => match stop {
                    Stop::DriveRemoved => ffi::UpdateEnd::UpdateDriveRemoved,
                    Stop::NotDownloaded => ffi::UpdateEnd::UpdateNotDownloaded,
                    Stop::Failed(Failure::Damaged) => ffi::UpdateEnd::UpdateFilesDamaged,
                    Stop::Failed(Failure::NotWritten) => ffi::UpdateEnd::UpdateNotWritten,
                },
            },
            needs_charger: shell.update_needs_charger(),
            damaged: update.damaged(),
            online: shell.update_origin() == Some(Origin::Online),
            search: match shell.online_search() {
                None => ffi::UpdateSearch::NoUpdateSearch,
                Some(OnlineSearch::Searching) => ffi::UpdateSearch::SearchingUpdate,
                Some(OnlineSearch::UpToDate) => ffi::UpdateSearch::NoNewerUpdate,
                Some(OnlineSearch::Unanswered) => ffi::UpdateSearch::UpdateSearchFailed,
            },
        }
    }
}

fn library_tab(tab: LibraryTab) -> ffi::LibraryTab {
    match tab {
        LibraryTab::Games => ffi::LibraryTab::GamesTab,
        LibraryTab::Apps => ffi::LibraryTab::AppsTab,
    }
}

fn update_step(step: UpdateStep) -> ffi::UpdateStep {
    match step {
        UpdateStep::Waiting => ffi::UpdateStep::UpdateStageWaiting,
        UpdateStep::Found(_) => ffi::UpdateStep::UpdateStageFound,
        UpdateStep::Applying => ffi::UpdateStep::UpdateStageApplying,
        UpdateStep::Ready => ffi::UpdateStep::UpdateStageReady,
        UpdateStep::Stopped => ffi::UpdateStep::UpdateStageStopped,
    }
}

/// A notice as the view shows it; `subject` identifies it.
#[derive(Clone, PartialEq)]
struct NoticeView {
    kind: ffi::NoticeKind,
    tone: ffi::Tone,
    subject: i32,
    name: String,
    /// Whether it is about an app.
    app: bool,
    /// The games the notice counts, or the number of a player, and the games
    /// it sets against them.
    count: i32,
    others: i32,
}

impl NoticeView {
    fn of(notice: &Notice, shell: &Shell) -> Self {
        let library = shell.library();
        let name = match (&notice.kind, notice.subject) {
            (
                NoticeKind::NowShowing(DisplayName::Display(name))
                | NoticeKind::SoundOn(SoundOutput::Display(Some(name)) | SoundOutput::Device(name)),
                _,
            ) => name.clone(),
            (
                NoticeKind::BatteryLow(percent)
                | NoticeKind::BatteryAlmostEmpty(percent)
                | NoticeKind::Charging(percent),
                _,
            ) => percent.to_string(),
            (
                NoticeKind::UpdateFound(version)
                | NoticeKind::UpdateOnline(version)
                | NoticeKind::Updated(version)
                | NoticeKind::RolledBack(version),
                _,
            ) => version.clone(),
            (NoticeKind::ConnectDrive(drive), _) => drive.clone(),
            (
                NoticeKind::TransferAdded(title)
                | NoticeKind::TransferNeedsPlayer(title)
                | NoticeKind::TransferFailed(title),
                _,
            ) => title.clone(),
            (NoticeKind::ProgramFound(title), _) => title.clone(),
            (NoticeKind::CannotInstall(refusal), _) => refused_name(refusal).to_owned(),
            (_, Subject::Game(game)) => library
                .get(game)
                .map(|game| game.title.clone())
                .unwrap_or_default(),
            (_, Subject::Transfer(id)) => shell
                .transfers()
                .get(id)
                .map(|entry| entry.transfer.title.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let app = match notice.subject {
            Subject::Game(game) => library.get(game).is_some_and(Game::is_app),
            _ => false,
        };
        let (count, others) = match notice.kind {
            NoticeKind::GamesToImport(games) | NoticeKind::ProgramsToInstall(games) => (games, 0),
            NoticeKind::RemovedDuringImport { imported, games } => (imported, games),
            NoticeKind::ImportFinished {
                imported,
                not_imported,
            } => (imported, not_imported),
            NoticeKind::GamesUpdated {
                updated,
                not_imported,
            } => (updated, not_imported),
            _ => (0, 0),
        };
        Self {
            kind: notice_kind(&notice.kind),
            tone: tone(notice.kind.tone()),
            subject: match notice.subject {
                Subject::Game(game) => index(game),
                Subject::Console => -1,
                Subject::Displays => -2,
                Subject::Import => -3,
                Subject::Update => -4,
                Subject::Battery => -5,
                Subject::Installation => -6,
                Subject::Profiles => -7,
                Subject::UpdateOnline => -8,
                Subject::Sound => -9,
                Subject::GamesDrives => -10,
                Subject::Drive(DriveId(drive)) => numbered_subject(drive, -11),
                Subject::UpdateOn(DriveId(drive)) => numbered_subject(drive, -12),
                Subject::Transfer(id) => numbered_subject(id.number(), -13),
                // From the other end of the range than the drives and the transfers.
                Subject::Controller(number) => i32::MIN.saturating_add_unsigned(number),
            },
            name,
            app,
            count: match notice.subject {
                Subject::Controller(number) => self::count(number),
                _ => index(count),
            },
            others: index(others),
        }
    }
}

impl View {
    fn of(shell: &Shell) -> Self {
        let screen = *shell.screen();
        let prompt = shell.no_controller();
        let (home_dialog, menu_dialog) = match screen {
            Screen::Home { dialog, .. }
            | Screen::Settings { dialog }
            | Screen::Installer { dialog }
            | Screen::Add { dialog }
            | Screen::Import { dialog }
            | Screen::Profiles { dialog } => (dialog, None),
            Screen::QuickAccess {
                over:
                    MenuOver::Home { dialog: under, .. }
                    | MenuOver::Settings { dialog: under }
                    | MenuOver::Installer { dialog: under }
                    | MenuOver::Add { dialog: under }
                    | MenuOver::Import { dialog: under }
                    | MenuOver::Profiles { dialog: under },
                dialog,
            } => (under, dialog),
            Screen::QuickAccess {
                over: MenuOver::Game | MenuOver::FirstBoot | MenuOver::Launching(_),
                dialog,
            } => (None, dialog),
            Screen::Starting
            | Screen::FirstBoot
            | Screen::Launching(_)
            | Screen::Playing
            | Screen::ShuttingDown => (None, None),
        };
        let home = shell.home();
        let recent = shell.recent();
        let apps = shell.library().apps_by_opening().len();
        let options = shell.options();
        let option_entries = shell.option_entries();
        let menu_entries = shell.menu_entries();
        let power_rows = shell.power_rows();
        let critical = shell.critical_dialog();
        let volume = shell.volume();
        let settings = shell.settings_screen();
        let settings_rows = shell.settings_rows();
        let preferences = shell.preferences();
        let percent = volume.map_or(-1, |volume| i32::from(volume.percent));
        let muted = volume.is_some_and(|volume| volume.muted);
        let brightness = shell.brightness().map_or(-1, i32::from);
        let (indicator_level, indicator_percent, indicator_muted) = match shell.level_indicator() {
            None | Some(Level::Volume) => (ffi::Level::VolumeLevel, percent, muted),
            Some(Level::Brightness) => (ffi::Level::BrightnessLevel, brightness, false),
        };
        Self {
            screen: match screen {
                Screen::Starting => ffi::Screen::Starting,
                Screen::Home { .. } => ffi::Screen::Home,
                Screen::Settings { .. } => ffi::Screen::SettingsScreen,
                Screen::FirstBoot => ffi::Screen::FirstBoot,
                Screen::Installer { .. } => ffi::Screen::InstallerScreen,
                Screen::Add { .. } => ffi::Screen::AddScreen,
                Screen::Import { .. } => ffi::Screen::ImportScreen,
                Screen::Profiles { .. } => ffi::Screen::ProfilesScreen,
                Screen::Launching(_) => ffi::Screen::Launching,
                Screen::Playing => ffi::Screen::Playing,
                Screen::QuickAccess { .. } => ffi::Screen::QuickAccess,
                Screen::ShuttingDown => ffi::Screen::ShuttingDown,
            },
            language: shell.language(),
            library_open: home.view == HomeView::Library,
            menu_over_game: matches!(
                screen,
                Screen::QuickAccess {
                    over: MenuOver::Game,
                    ..
                }
            ),
            recent_games: recent.games().iter().copied().map(index).collect(),
            recent_focus: index(home.recent_focus),
            recent_slots: index(recent.elements()),
            library_tile: recent.library_tile(),
            library_games: index(shell.library().len() - apps),
            library_apps: index(apps),
            library_tabs: shell.library_tabs().into_iter().map(library_tab).collect(),
            library_tab: library_tab(home.library_tab),
            library_focus: index(home.library_focus),
            library_game: optional_index(shell.in_tab().get(home.library_focus).copied()),
            suspended_game: optional_index(shell.suspended_game()),
            session_game: optional_index(shell.session_game()),
            session_installer: shell
                .session_installer()
                .and_then(|id| TransferView::of(shell, Listed::Transfer(id))),
            save_error: save_error(shell.save_error()),
            launched_game: optional_index(shell.launched_game()),
            spinner_game: optional_index(shell.spinner_game()),
            launch_cancellable: shell.launch_cancellable(),
            home_dialog: dialog_kind(home_dialog),
            home_dialog_focus: dialog_focus(home_dialog),
            menu_dialog: dialog_kind(menu_dialog),
            menu_dialog_focus: dialog_focus(menu_dialog),
            dialog_target: match home_dialog.map(|dialog| dialog.confirm) {
                Some(
                    Confirm::Switch { to: game }
                    | Confirm::RemoveGame { game }
                    | Confirm::GoBack { game }
                    | Confirm::DeletePrevious { game },
                ) => index(game),
                _ => optional_index(shell.who_plays().map(|(game, _)| game)),
            },
            options_open: options.is_some(),
            details_open: options
                .is_some_and(|options| matches!(options.page, Some(GamePage::Details(_)))),
            options_game: optional_index(options.map(|options| options.game)),
            option_focus: optional_index(options.and_then(|options| {
                option_entries
                    .iter()
                    .position(|&entry| entry == options.focus)
            })),
            option_entries: option_entries.into_iter().map(game_option).collect(),
            option_title: options.map(|options| options.game).and_then(|game| {
                let library = shell.library();
                Some(TitleView::of(
                    library.get(game)?,
                    library.play(game),
                    shell.runs(game),
                ))
            }),
            additions: AdditionsView::of(shell),
            buttons_page: ButtonsPageView::of(shell),
            button_labels: button_labels(shell.marks()),
            confirms_right: shell.confirms_right(),
            menu_focus: optional_index(
                shell
                    .menu_entry()
                    .and_then(|focused| menu_entries.iter().position(|&entry| entry == focused)),
            ),
            menu_entries: menu_entries.into_iter().map(menu_entry).collect(),
            discs: DiscsView::of(shell),
            request_pending: shell.request_pending(),
            writing: shell.writing(),
            power_focus: optional_index(
                shell
                    .power_menu()
                    .and_then(|focused| power_rows.iter().position(|&row| row == focused)),
            ),
            power_rows: power_rows.into_iter().map(power_row).collect(),
            critical_focus: critical
                .and_then(|dialog| dialog.buttons().position(|button| button == dialog.focus))
                .map_or(-1, |place| i32::try_from(place).unwrap_or(i32::MAX)),
            system_layer_open: shell.system_layer_open(),
            critical_in_front: shell.critical_dialog_in_front(),
            critical_request: critical
                .and_then(|dialog| dialog.request)
                .map_or(-1, |request| power_row(request).repr),
            critical_seconds: shell
                .critical_seconds()
                .map_or(0, |seconds| i32::try_from(seconds).unwrap_or(i32::MAX)),
            critical_over_game: shell.game_held(),
            lost_dialog_open: shell.lost_players().next().is_some(),
            lost_dialog_over_power_menu: shell.lost_dialog_over_power_menu(),
            lost_players: shell.lost_players().collect(),
            layers_over_game: shell.layers_over_game(),
            volume: percent,
            muted,
            battery: shell.battery(),
            brightness,
            session_seconds: seconds(shell.session_length()),
            played_seconds: seconds(shell.play_time()),
            screen_choice: display_mode(shell.screen_choice()),
            display_mode: display_mode(shell.display_mode()),
            notices: shell
                .notices()
                .iter()
                .map(|notice| NoticeView::of(notice, shell))
                .collect(),
            no_controller_open: prompt.is_some(),
            touch_dismisses: shell.touch_dismisses(),
            touch_acts: shell.touch_acts(),
            focus_hidden: shell.focus_hidden(),
            controller_prompt: match prompt {
                Some(Prompt::Searching) => ffi::ControllerPrompt::SearchingController,
                Some(Prompt::Connecting(_)) => ffi::ControllerPrompt::ConnectingController,
                Some(Prompt::Press(_)) => ffi::ControllerPrompt::PressController,
                Some(Prompt::Failed(_)) => ffi::ControllerPrompt::ControllerFailed,
                Some(Prompt::Cable) | None => ffi::ControllerPrompt::CableController,
            },
            prompted_controller: match prompt {
                Some(
                    Prompt::Connecting(name) | Prompt::Press(Some(name)) | Prompt::Failed(name),
                ) => name,
                Some(Prompt::Cable | Prompt::Searching | Prompt::Press(None)) | None => {
                    String::new()
                }
            },
            indicator_level,
            indicator_percent,
            indicator_muted,
            indicator_shown: shell.level_indicator().is_some(),
            players: shell
                .controllers()
                .players()
                .into_iter()
                .map(count)
                .collect(),
            system_focus: system_button(home.system_focus),
            first_boot: FirstBootView::of(shell),
            installer: InstallerView::of(shell),
            settings_open: shell.settings_open(),
            network_sets_clock: shell.network_sets_clock(),
            add: AddView::of(shell),
            import: ImportView::of(shell),
            profiles: ProfilesView::of(shell, home_dialog),
            update: UpdateView::of(shell),
            settings_place: settings_place(settings.place()),
            settings_section: settings_section(settings.section()),
            settings_focus: optional_index(
                shell
                    .settings_row()
                    .and_then(|focused| settings_rows.iter().position(|&row| row == focused)),
            ),
            settings_page_focus: settings_page_focus(shell),
            interface_size: interface_size(preferences.ui_scale),
            ui_scale: preferences.ui_scale.factor(),
            screen_off_minutes: minutes(preferences.screen_off.minutes()),
            sleep_minutes: minutes(preferences.sleep_after.minutes()),
            sleep_on_tv_minutes: minutes(preferences.sleep_after_on_tv.minutes()),
            picture: picture(preferences.picture.picture),
            surround: surround(preferences.picture.surround),
            fill_screen: preferences.picture.fill_screen,
            confirm_choice: confirm_choice(preferences.confirm_button),
            text_subject: shell.text_entry().map(|(subject, _)| text_subject(subject)),
            buttons_in_games: button_layout(preferences.buttons_in_games),
            interface_sounds: preferences.interface_sounds,
            keyboard_layout: shell.arrangement().name(),
            program_keyboard_at_top: shell.program_keyboard_at_top(),
            vibration: preferences.vibration,
            reduced_motion: preferences.reduced_motion,
            look_for_updates: preferences.look_for_updates,
            settings_sections: shell
                .settings_sections()
                .into_iter()
                .map(settings_section)
                .collect(),
            network: NetworkView::of(shell),
            storage: StorageView::of(shell),
            drives: DrivesView::of(shell),
            devices: DevicesView::of(shell),
            connected: ControllersView::of(shell),
            test: shell.controller_test().cloned(),
            settings_rows: settings_rows.into_iter().map(settings_row).collect(),
            game_buttons: shell.game_buttons(),
        }
    }

    /// This view as it follows `before`: what a menu, an options panel, a
    /// dialog, a profile's page, the page "Add", the Import screen, the critical
    /// battery dialog, the no-controller layer or the level indicator shows
    /// stands from its end until the next one, since it is still fading out; and
    /// so does what text entry asks for.
    fn after(mut self, before: &Self) -> Self {
        if self.dialog_target < 0 {
            self.dialog_target = before.dialog_target;
        }
        self.text_subject = self.text_subject.or(before.text_subject);
        self.profiles = self.profiles.after(&before.profiles);
        if self.screen != ffi::Screen::QuickAccess {
            self.menu_entries.clone_from(&before.menu_entries);
            self.menu_focus = before.menu_focus;
        }
        if self.discs.focus < 0 {
            self.discs = DiscsView {
                focus: -1,
                ..before.discs.clone()
            };
        }
        if !self.no_controller_open {
            self.controller_prompt = before.controller_prompt;
            self.prompted_controller
                .clone_from(&before.prompted_controller);
        }
        self.first_boot = self.first_boot.after(&before.first_boot);
        self.network = self.network.after(&before.network);
        self.add = self.add.after(&before.add);
        self.import = self.import.after(&before.import);
        self.storage = self.storage.after(&before.storage);
        self.drives = self.drives.after(&before.drives);
        if !self.buttons_page.open {
            self.buttons_page = ButtonsPageView {
                open: false,
                choice_focus: -1,
                ..before.buttons_page.clone()
            };
        }
        if !self.options_open {
            self.options_game = before.options_game;
            self.option_entries.clone_from(&before.option_entries);
            self.option_focus = before.option_focus;
            self.option_title.clone_from(&before.option_title);
            self.additions.clone_from(&before.additions);
            self.additions.open = false;
        }
        if !self.additions.has_previous {
            self.additions
                .previous_version
                .clone_from(&before.additions.previous_version);
            self.additions.previous_bytes = before.additions.previous_bytes;
        }
        if !self.indicator_shown {
            self.indicator_level = before.indicator_level;
            self.indicator_percent = before.indicator_percent;
            self.indicator_muted = before.indicator_muted;
        }
        self.game_buttons = self.game_buttons.or(before.game_buttons);
        if self.critical_focus < 0 {
            self.critical_seconds = before.critical_seconds;
            self.critical_request = before.critical_request;
            self.critical_over_game = before.critical_over_game;
        }
        if !self.lost_dialog_open {
            self.lost_players.clone_from(&before.lost_players);
        }
        self
    }
}

pub type QVariantMap = QMap<QMapPair_QString_QVariant>;

/// A list of maps for QML, from the entries of each.
pub fn maps<const LENGTH: usize>(
    items: impl Iterator<Item = [(&'static str, QVariant); LENGTH]>,
) -> QList<QVariant> {
    let mut maps = QList::default();
    for entries in items {
        maps.append(QVariant::from(&map(entries)));
    }
    maps
}

pub fn map<const LENGTH: usize>(
    entries: [(&'static str, QVariant); LENGTH],
) -> QMap<QMapPair_QString_QVariant> {
    let mut map = QMap::default();
    for (key, value) in entries {
        map.insert(QString::from(key), value);
    }
    map
}

/// The buttons of `after` that differ from those of `before`.
fn changed_buttons(
    before: Option<GameButtons>,
    after: Option<GameButtons>,
) -> impl Iterator<Item = (ButtonMarks, SeenButtons)> {
    let before: Vec<_> = before.into_iter().flatten().collect();
    after
        .into_iter()
        .flatten()
        .filter(move |buttons| !before.contains(buttons))
}

pub fn string_list<'a>(strings: impl Iterator<Item = &'a str>) -> QStringList {
    let mut list = QStringList::default();
    for string in strings {
        list.append(QString::from(string));
    }
    list
}

/// The game's cover as a local file URL; empty without one.
fn cover_url(game: &Game) -> QUrl {
    game.cover
        .as_deref()
        .and_then(|cover| cover.to_str())
        .map(|cover| QUrl::from_local_file(&QString::from(cover)))
        .unwrap_or_default()
}

/// Labels of a later protocol version are unknown: hints fall back to
/// positions.
fn button_marks(labels: ffi::ButtonLabels) -> ButtonMarks {
    match labels {
        ffi::ButtonLabels::Xbox => ButtonMarks::Xbox,
        ffi::ButtonLabels::PlayStation => ButtonMarks::PlayStation,
        ffi::ButtonLabels::Nintendo => ButtonMarks::Nintendo,
        _ => ButtonMarks::Unknown,
    }
}

fn dialog_kind(dialog: Option<Dialog>) -> ffi::Dialog {
    match dialog.map(|dialog| dialog.confirm) {
        None => ffi::Dialog::NoDialog,
        Some(Confirm::Switch { .. }) => ffi::Dialog::SwitchDialog,
        Some(Confirm::Close) => ffi::Dialog::CloseDialog,
        Some(Confirm::RemoveGame { .. }) => ffi::Dialog::RemoveGameDialog,
        Some(Confirm::GoBack { .. }) => ffi::Dialog::GoBackDialog,
        Some(Confirm::DeletePrevious { .. }) => ffi::Dialog::DeletePreviousDialog,
        Some(Confirm::DeleteSave) => ffi::Dialog::DeleteSaveDialog,
        Some(Confirm::ForgetDrive { .. }) => ffi::Dialog::ForgetDriveDialog,
        Some(Confirm::PrepareDrive) => ffi::Dialog::PrepareDriveDialog,
        Some(Confirm::StopImport) => ffi::Dialog::StopImportDialog,
        Some(Confirm::ReplaceProgram) => ffi::Dialog::ReplaceProgramDialog,
        Some(Confirm::RemoveTransfer) => ffi::Dialog::RemoveTransferDialog,
        Some(Confirm::OpenInstaller) => ffi::Dialog::OpenInstallerDialog,
        Some(Confirm::SwitchProfile { .. }) => ffi::Dialog::SwitchProfileDialog,
        Some(Confirm::RemoveProfile) => ffi::Dialog::RemoveProfileDialog,
        Some(Confirm::Erase) => ffi::Dialog::EraseDialog,
        Some(Confirm::Install) => ffi::Dialog::InstallDialog,
        Some(Confirm::ForgetNetwork) => ffi::Dialog::ForgetNetworkDialog,
        Some(Confirm::Joining) => ffi::Dialog::JoiningDialog,
        Some(Confirm::JoinFailed) => ffi::Dialog::JoinFailedDialog,
        Some(Confirm::ForgetDevice) => ffi::Dialog::ForgetDeviceDialog,
        Some(Confirm::CompareCode) => ffi::Dialog::CompareCodeDialog,
        Some(Confirm::TypeCode) => ffi::Dialog::TypeCodeDialog,
    }
}

/// The place of the focused button; 0 without a dialog.
fn dialog_focus(dialog: Option<Dialog>) -> i32 {
    let focused = dialog.and_then(|dialog| {
        let mut buttons = dialog.confirm.buttons().iter();
        buttons.position(|&button| button == dialog.focus)
    });
    focused.map_or(0, index)
}

fn menu_entry(entry: MenuEntry) -> ffi::MenuEntry {
    match entry {
        MenuEntry::Volume => ffi::MenuEntry::VolumeRow,
        MenuEntry::Screen => ffi::MenuEntry::ScreenRow,
        MenuEntry::Brightness => ffi::MenuEntry::BrightnessRow,
        MenuEntry::AirplaneMode => ffi::MenuEntry::AirplaneEntry,
        MenuEntry::Keyboard => ffi::MenuEntry::KeyboardEntry,
        MenuEntry::ChangeDisc => ffi::MenuEntry::ChangeDisc,
        MenuEntry::CloseGame => ffi::MenuEntry::CloseGame,
        MenuEntry::Sleep => ffi::MenuEntry::SleepEntry,
        MenuEntry::Power => ffi::MenuEntry::PowerEntry,
    }
}

fn game_option(entry: GameOption) -> ffi::GameOption {
    match entry {
        GameOption::Play => ffi::GameOption::PlayOption,
        GameOption::Details => ffi::GameOption::DetailsOption,
        GameOption::Buttons => ffi::GameOption::ButtonsOption,
        GameOption::Close => ffi::GameOption::CloseOption,
        GameOption::Remove => ffi::GameOption::RemoveOption,
    }
}

fn system(system: SystemId) -> ffi::System {
    match system {
        SystemId::Gba => ffi::System::GameBoyAdvance,
        SystemId::Gb => ffi::System::FirstGameBoy,
        SystemId::Gbc => ffi::System::GameBoyColor,
        SystemId::Nes => ffi::System::Nes,
        SystemId::Snes => ffi::System::SuperNes,
        SystemId::Md => ffi::System::MegaDrive,
        SystemId::Ps1 => ffi::System::FirstPlayStation,
        SystemId::Nds => ffi::System::NintendoDs,
        SystemId::N3ds => ffi::System::Nintendo3ds,
        SystemId::Psp => ffi::System::PlayStationPortable,
        SystemId::Pc => ffi::System::Pc,
        SystemId::Native => ffi::System::Native,
    }
}

fn power_row(row: PowerRequest) -> ffi::PowerRow {
    match row {
        PowerRequest::Sleep => ffi::PowerRow::Sleep,
        PowerRequest::Restart => ffi::PowerRow::Restart,
        PowerRequest::PowerOff => ffi::PowerRow::PowerOff,
    }
}

fn seconds(duration: Duration) -> i32 {
    i32::try_from(duration.as_secs()).unwrap_or(i32::MAX)
}

fn display_mode(mode: Option<Mode>) -> ffi::DisplayMode {
    match mode {
        None => ffi::DisplayMode::NoChoice,
        Some(Mode::External) => ffi::DisplayMode::ExternalScreen,
        Some(Mode::ThisScreen) => ffi::DisplayMode::ThisScreen,
        Some(Mode::Both) => ffi::DisplayMode::BothScreens,
    }
}

fn system_button(button: Option<SystemButton>) -> ffi::SystemButton {
    match button {
        None => ffi::SystemButton::NoButton,
        Some(SystemButton::Profile) => ffi::SystemButton::ProfileButton,
        Some(SystemButton::Add) => ffi::SystemButton::AddButton,
        Some(SystemButton::Settings) => ffi::SystemButton::SettingsButton,
        Some(SystemButton::Power) => ffi::SystemButton::PowerButton,
    }
}

fn add_row(row: AddRow) -> ffi::AddRow {
    match row {
        AddRow::Transfers => ffi::AddRow::TransfersRow,
        AddRow::UsbDrive => ffi::AddRow::UsbDriveRow,
    }
}

fn settings_place(place: Place) -> ffi::SettingsPlace {
    match place {
        Place::Sections => ffi::SettingsPlace::AtSections,
        Place::Rows => ffi::SettingsPlace::AtRows,
        Place::Network(_) => ffi::SettingsPlace::AtNetwork,
        Place::Controller(_) => ffi::SettingsPlace::AtController,
        Place::ControllerTest => ffi::SettingsPlace::AtControllerTest,
        Place::PlayerOrder => ffi::SettingsPlace::AtPlayerOrder,
        Place::Pairing => ffi::SettingsPlace::AtPairing,
        Place::StorageGames(_) => ffi::SettingsPlace::AtStorageGames,
        Place::KeptSaves(_) => ffi::SettingsPlace::AtKeptSaves,
        Place::GamesDrive { .. } => ffi::SettingsPlace::AtGamesDrive,
        Place::Language(_) => ffi::SettingsPlace::AtLanguage,
        Place::DateAndTime(_) => ffi::SettingsPlace::AtDateAndTime,
        Place::UpdateStage { .. } => ffi::SettingsPlace::AtUpdateStage,
        Place::About => ffi::SettingsPlace::AtAbout,
        Place::FactoryReset(_) => ffi::SettingsPlace::AtFactoryReset,
    }
}

fn settings_page_focus(shell: &Shell) -> i32 {
    match shell.settings_screen().place() {
        Place::StorageGames(game) => {
            optional_index(shell.storage_games().iter().position(|&at| at == game))
        }
        Place::KeptSaves(row) => index(row),
        Place::GamesDrive { id, focus } => {
            optional_index(shell.drive_page(id).iter().position(|&at| at == focus))
        }
        Place::Language(language) => language_index(language),
        Place::DateAndTime(Edited::Date) => ffi::ClockRow::DateRow.repr,
        Place::DateAndTime(Edited::Time) => ffi::ClockRow::TimeRow.repr,
        Place::Controller(row) => controller_page_row(row).repr,
        Place::Network(NetworkRow::Connection) => 0,
        Place::Network(NetworkRow::Forget) => 1,
        Place::FactoryReset(ResetButton::Back) => 0,
        Place::FactoryReset(ResetButton::Erase) => 1,
        Place::UpdateStage { step, focus } => {
            optional_index(step.buttons().iter().position(|&button| button == focus))
        }
        _ => -1,
    }
}

/// Its place in the list of the languages.
pub fn language_index(language: Language) -> i32 {
    optional_index(Language::all().position(|other| other == language))
}

fn settings_section(section: Section) -> ffi::SettingsSection {
    match section {
        Section::Display => ffi::SettingsSection::DisplaySection,
        Section::Sound => ffi::SettingsSection::SoundSection,
        Section::Controllers => ffi::SettingsSection::ControllersSection,
        Section::Network => ffi::SettingsSection::NetworkSection,
        Section::Storage => ffi::SettingsSection::StorageSection,
        Section::Region => ffi::SettingsSection::RegionSection,
        Section::System => ffi::SettingsSection::SystemSection,
    }
}

fn settings_row(row: SettingsRow) -> ffi::SettingsRow {
    match row {
        SettingsRow::InterfaceSize => ffi::SettingsRow::InterfaceSizeRow,
        SettingsRow::ScreenOff => ffi::SettingsRow::ScreenOffRow,
        SettingsRow::SleepAfter => ffi::SettingsRow::SleepAfterRow,
        SettingsRow::SleepAfterOnTv => ffi::SettingsRow::SleepAfterOnTvRow,
        SettingsRow::Picture => ffi::SettingsRow::PictureRow,
        SettingsRow::Surround => ffi::SettingsRow::SurroundRow,
        SettingsRow::FillScreen => ffi::SettingsRow::FillScreenRow,
        SettingsRow::Screen => ffi::SettingsRow::DisplayModeRow,
        SettingsRow::ConfirmButton => ffi::SettingsRow::ConfirmButtonRow,
        SettingsRow::ButtonsInGames => ffi::SettingsRow::ButtonsInGamesRow,
        SettingsRow::Volume => ffi::SettingsRow::VolumeSettingRow,
        SettingsRow::InterfaceSounds => ffi::SettingsRow::InterfaceSoundsRow,
        SettingsRow::Vibration => ffi::SettingsRow::VibrationRow,
        SettingsRow::Controller(_) => ffi::SettingsRow::ControllerRow,
        SettingsRow::PlayerOrder => ffi::SettingsRow::PlayerOrderRow,
        SettingsRow::PairHeadphones => ffi::SettingsRow::PairHeadphonesRow,
        SettingsRow::Headphones(_) => ffi::SettingsRow::HeadphonesRow,
        SettingsRow::PairController => ffi::SettingsRow::PairControllerRow,
        SettingsRow::Device(_) => ffi::SettingsRow::DeviceRow,
        SettingsRow::AirplaneMode => ffi::SettingsRow::AirplaneModeRow,
        SettingsRow::Bluetooth => ffi::SettingsRow::BluetoothRow,
        SettingsRow::WiredConnection => ffi::SettingsRow::WiredRow,
        SettingsRow::Wifi => ffi::SettingsRow::WifiRow,
        SettingsRow::Network(_) => ffi::SettingsRow::NetworkRow,
        SettingsRow::OtherNetwork => ffi::SettingsRow::OtherNetworkRow,
        SettingsRow::GamesOnConsole => ffi::SettingsRow::StorageGamesRow,
        SettingsRow::Saves => ffi::SettingsRow::SavesRow,
        SettingsRow::KeptSaves => ffi::SettingsRow::KeptSavesRow,
        SettingsRow::SystemData => ffi::SettingsRow::SystemDataRow,
        SettingsRow::FreeSpace => ffi::SettingsRow::FreeSpaceRow,
        SettingsRow::NewGamesPlace => ffi::SettingsRow::NewGamesPlaceRow,
        SettingsRow::GamesDrive(_) => ffi::SettingsRow::GamesDriveRow,
        SettingsRow::Disk(_) => ffi::SettingsRow::DiskRow,
        SettingsRow::Language => ffi::SettingsRow::LanguageRow,
        SettingsRow::KeyboardLayout => ffi::SettingsRow::KeyboardLayoutRow,
        SettingsRow::TimeZone => ffi::SettingsRow::ZoneRow,
        SettingsRow::DateAndTime => ffi::SettingsRow::DateAndTimeRow,
        SettingsRow::TimeFormat => ffi::SettingsRow::HourCycleRow,
        SettingsRow::ReducedMotion => ffi::SettingsRow::ReducedMotionRow,
        SettingsRow::SystemUpdate => ffi::SettingsRow::SystemUpdateRow,
        SettingsRow::LookForUpdates => ffi::SettingsRow::LookForUpdatesRow,
        SettingsRow::About => ffi::SettingsRow::AboutRow,
        SettingsRow::FactoryReset => ffi::SettingsRow::FactoryResetRow,
    }
}

/// A delay as the view takes it: 0 for never.
fn minutes(delay: Option<u16>) -> i32 {
    delay.map_or(0, i32::from)
}

fn ffi_light(light: Light) -> ffi::DisplayLight {
    match light {
        Light::Lit => ffi::DisplayLight::Lit,
        Light::Dimmed => ffi::DisplayLight::Dimmed,
        Light::Off => ffi::DisplayLight::Off,
    }
}

fn text_subject(subject: TextSubject) -> ffi::TextSubject {
    match subject {
        TextSubject::Name => ffi::TextSubject::NameText,
        TextSubject::Password => ffi::TextSubject::PasswordText,
        TextSubject::NetworkPassword => ffi::TextSubject::NetworkPasswordText,
        TextSubject::WrongPassword => ffi::TextSubject::WrongPasswordText,
        TextSubject::NetworkName => ffi::TextSubject::NetworkNameText,
    }
}

fn confirm_choice(button: ConfirmButton) -> ffi::ConfirmChoice {
    match button {
        ConfirmButton::Follow => ffi::ConfirmChoice::FollowsController,
        ConfirmButton::Bottom => ffi::ConfirmChoice::AlwaysBottom,
    }
}

fn button_layout(layout: ButtonLayout) -> ffi::ButtonLayout {
    match layout {
        ButtonLayout::Original => ffi::ButtonLayout::OriginalLayout,
        ButtonLayout::Matching => ffi::ButtonLayout::MatchingLabels,
    }
}

pub fn button_labels(marks: ButtonMarks) -> ffi::ButtonLabels {
    match marks {
        ButtonMarks::Unknown => ffi::ButtonLabels::Position,
        ButtonMarks::Xbox => ffi::ButtonLabels::Xbox,
        ButtonMarks::PlayStation => ffi::ButtonLabels::PlayStation,
        ButtonMarks::Nintendo => ffi::ButtonLabels::Nintendo,
    }
}

fn game_layout(choice: LayoutChoice) -> ffi::GameLayout {
    match choice {
        LayoutChoice::Console => ffi::GameLayout::ConsoleLayout,
        LayoutChoice::Original => ffi::GameLayout::OriginalGameLayout,
        LayoutChoice::Matching => ffi::GameLayout::MatchingGameLayout,
        LayoutChoice::Custom => ffi::GameLayout::CustomGameLayout,
    }
}

fn game_button_mark(button: ConsoleButton) -> ffi::GameButtonMark {
    match button {
        ConsoleButton::A => ffi::GameButtonMark::MarkA,
        ConsoleButton::B => ffi::GameButtonMark::MarkB,
        ConsoleButton::C => ffi::GameButtonMark::MarkC,
        ConsoleButton::X => ffi::GameButtonMark::MarkX,
        ConsoleButton::Y => ffi::GameButtonMark::MarkY,
        ConsoleButton::Z => ffi::GameButtonMark::MarkZ,
        ConsoleButton::L => ffi::GameButtonMark::MarkL,
        ConsoleButton::R => ffi::GameButtonMark::MarkR,
        ConsoleButton::Mode => ffi::GameButtonMark::MarkMode,
        ConsoleButton::Cross => ffi::GameButtonMark::MarkCross,
        ConsoleButton::Circle => ffi::GameButtonMark::MarkCircle,
        ConsoleButton::Square => ffi::GameButtonMark::MarkSquare,
        ConsoleButton::Triangle => ffi::GameButtonMark::MarkTriangle,
        ConsoleButton::L1 => ffi::GameButtonMark::MarkL1,
        ConsoleButton::R1 => ffi::GameButtonMark::MarkR1,
        ConsoleButton::L2 => ffi::GameButtonMark::MarkL2,
        ConsoleButton::R2 => ffi::GameButtonMark::MarkR2,
        ConsoleButton::L3 => ffi::GameButtonMark::MarkL3,
        ConsoleButton::R3 => ffi::GameButtonMark::MarkR3,
        ConsoleButton::Select => ffi::GameButtonMark::MarkSelect,
        ConsoleButton::Start => ffi::GameButtonMark::MarkStart,
    }
}

fn drawing_tone(tone: Tone) -> ffi::DrawingTone {
    match tone {
        Tone::Nothing => ffi::DrawingTone::NoTone,
        Tone::Well => ffi::DrawingTone::WellTone,
        Tone::Cap => ffi::DrawingTone::CapTone,
        Tone::Body => ffi::DrawingTone::BodyTone,
        Tone::Edge => ffi::DrawingTone::EdgeTone,
        Tone::Outline => ffi::DrawingTone::OutlineTone,
        Tone::Sign => ffi::DrawingTone::SignTone,
    }
}

fn controller_button(place: Position) -> ControllerButton {
    match place {
        Position::South => ControllerButton::BottomButton,
        Position::East => ControllerButton::RightButton,
        Position::North => ControllerButton::TopButton,
        Position::West => ControllerButton::LeftButton,
        Position::L1 => ControllerButton::L1Button,
        Position::R1 => ControllerButton::R1Button,
        Position::L2 => ControllerButton::L2Button,
        Position::R2 => ControllerButton::R2Button,
        Position::L3 => ControllerButton::L3Button,
        Position::R3 => ControllerButton::R3Button,
        Position::Select => ControllerButton::SelectButton,
        Position::Start => ControllerButton::StartButton,
    }
}

/// The buttons a game sees, as the protocol numbers them.
fn seen_values(seen: SeenButtons) -> QList<u32> {
    let mut values = QList::default();
    for position in seen.0 {
        values.append(position.map_or(GameButton::Nothing, game_button).repr);
    }
    values
}

fn game_button(position: Position) -> GameButton {
    match position {
        Position::South => GameButton::South,
        Position::East => GameButton::East,
        Position::North => GameButton::North,
        Position::West => GameButton::West,
        Position::L1 => GameButton::L1,
        Position::R1 => GameButton::R1,
        Position::L2 => GameButton::L2,
        Position::R2 => GameButton::R2,
        Position::L3 => GameButton::L3,
        Position::R3 => GameButton::R3,
        Position::Select => GameButton::Select,
        Position::Start => GameButton::Start,
    }
}

pub(crate) fn interface_size(scale: UiScale) -> ffi::InterfaceSize {
    match scale {
        UiScale::Standard => ffi::InterfaceSize::StandardSize,
        UiScale::Large => ffi::InterfaceSize::LargeSize,
        UiScale::Larger => ffi::InterfaceSize::LargerSize,
    }
}

fn picture(picture: Picture) -> ffi::Picture {
    match picture {
        Picture::Sharp => ffi::Picture::SharpPicture,
        Picture::Soft => ffi::Picture::SoftPicture,
        Picture::Original => ffi::Picture::OriginalPicture,
    }
}

fn surround(surround: Surround) -> ffi::Surround {
    match surround {
        Surround::Black => ffi::Surround::BlackBars,
        Surround::Blurred => ffi::Surround::BlurredPicture,
    }
}

fn save_error(error: Option<SaveError>) -> ffi::SaveError {
    match error {
        None => ffi::SaveError::NoSaveError,
        Some(SaveError::NoSpace) => ffi::SaveError::StorageFull,
        Some(SaveError::Failed) => ffi::SaveError::OtherSaveError,
    }
}

fn tone(tone: NoticeTone) -> ffi::Tone {
    match tone {
        NoticeTone::Info => ffi::Tone::InfoTone,
        NoticeTone::Success => ffi::Tone::SuccessTone,
        NoticeTone::Warning => ffi::Tone::WarningTone,
        NoticeTone::Danger => ffi::Tone::DangerTone,
    }
}

fn notice_kind(kind: &NoticeKind) -> ffi::NoticeKind {
    match kind {
        NoticeKind::Crashed => ffi::NoticeKind::Crashed,
        NoticeKind::DisplayLost => ffi::NoticeKind::DisplayLost,
        NoticeKind::SaveFailed => ffi::NoticeKind::SaveFailed,
        NoticeKind::NotSaved(SaveError::NoSpace) => ffi::NoticeKind::NotSavedStorageFull,
        NoticeKind::NotSaved(SaveError::Failed) => ffi::NoticeKind::NotSaved,
        NoticeKind::ClosedUnsaved => ffi::NoticeKind::ClosedUnsaved,
        NoticeKind::CrashedUnsaved => ffi::NoticeKind::CrashedUnsaved,
        NoticeKind::CrashedUnwatched => ffi::NoticeKind::CrashedUnwatched,
        NoticeKind::ContentUnreadable => ffi::NoticeKind::ContentUnreadable,
        NoticeKind::DisplayFailed => ffi::NoticeKind::DisplayFailed,
        NoticeKind::StartFailed => ffi::NoticeKind::StartFailed,
        NoticeKind::Unresponsive => ffi::NoticeKind::Unresponsive,
        NoticeKind::CloseFailed => ffi::NoticeKind::CloseFailed,
        NoticeKind::NotRemoved => ffi::NoticeKind::NotRemoved,
        NoticeKind::NotWentBack => ffi::NoticeKind::NotWentBack,
        NoticeKind::PreviousNotDeleted => ffi::NoticeKind::PreviousNotDeleted,
        NoticeKind::SaveNotDeleted => ffi::NoticeKind::SaveNotDeleted,
        NoticeKind::DriveRemovedInGame => ffi::NoticeKind::DriveRemovedInGame,
        NoticeKind::ConnectDrive(_) => ffi::NoticeKind::ConnectDrive,
        NoticeKind::DriveReady => ffi::NoticeKind::DriveReady,
        NoticeKind::DriveNotPrepared => ffi::NoticeKind::DriveNotPrepared,
        NoticeKind::DriveEjected => ffi::NoticeKind::DriveEjected,
        NoticeKind::DriveNotEjected => ffi::NoticeKind::DriveNotEjected,
        NoticeKind::DriveNotForgotten => ffi::NoticeKind::DriveNotForgotten,
        NoticeKind::GamesDriveUnreadable => ffi::NoticeKind::GamesDriveUnreadable,
        NoticeKind::WaitForDrive => ffi::NoticeKind::WaitForDrive,
        NoticeKind::DiscNotChanged => ffi::NoticeKind::DiscNotChanged,
        NoticeKind::SleepFailed => ffi::NoticeKind::SleepFailed,
        NoticeKind::RestartFailed => ffi::NoticeKind::RestartFailed,
        NoticeKind::PowerOffFailed => ffi::NoticeKind::PowerOffFailed,
        NoticeKind::ResetFailed => ffi::NoticeKind::ResetFailed,
        NoticeKind::NowShowing(DisplayName::ThisScreen) => ffi::NoticeKind::NowOnThisScreen,
        NoticeKind::NowShowing(DisplayName::External) => ffi::NoticeKind::NowOnExternalScreen,
        NoticeKind::NowShowing(DisplayName::Display(_)) => ffi::NoticeKind::NowOnDisplay,
        NoticeKind::SoundOn(SoundOutput::Speakers) => ffi::NoticeKind::SoundOnSpeakers,
        NoticeKind::SoundOn(SoundOutput::Headphones) => ffi::NoticeKind::SoundOnHeadphones,
        NoticeKind::SoundOn(SoundOutput::Display(None)) => ffi::NoticeKind::SoundOnTv,
        NoticeKind::SoundOn(SoundOutput::Display(Some(_)) | SoundOutput::Device(_)) => {
            ffi::NoticeKind::SoundOnDevice
        }
        NoticeKind::ClockFailed => ffi::NoticeKind::ClockFailed,
        NoticeKind::LanguageFailed => ffi::NoticeKind::LanguageFailed,
        NoticeKind::SwitchFailed => ffi::NoticeKind::SwitchFailed,
        NoticeKind::GamesToImport(_) => ffi::NoticeKind::GamesToImport,
        NoticeKind::ProgramFound(_) => ffi::NoticeKind::ProgramFound,
        NoticeKind::ProgramsToInstall(_) => ffi::NoticeKind::ProgramsToInstall,
        NoticeKind::NoGamesFound => ffi::NoticeKind::NoGamesFound,
        NoticeKind::DriveUnreadable => ffi::NoticeKind::DriveUnreadable,
        NoticeKind::DriveRemoved => ffi::NoticeKind::DriveRemoved,
        NoticeKind::RemovedDuringImport { .. } => ffi::NoticeKind::RemovedDuringImport,
        NoticeKind::ImportFinished { .. } => ffi::NoticeKind::ImportFinished,
        NoticeKind::GamesUpdated { .. } => ffi::NoticeKind::GamesUpdated,
        NoticeKind::TransferAdded(_) => ffi::NoticeKind::TransferAdded,
        NoticeKind::TransferNeedsPlayer(_) => ffi::NoticeKind::TransferNeedsPlayer,
        NoticeKind::TransferFailed(_) => ffi::NoticeKind::TransferFailed,
        NoticeKind::NotEnoughSpace => ffi::NoticeKind::NotEnoughSpace,
        NoticeKind::NothingSelected => ffi::NoticeKind::NothingSelected,
        NoticeKind::GameBeyondConsole => ffi::NoticeKind::GameBeyondConsole,
        NoticeKind::CannotInstall(refusal) => recipe_refusal(refusal),
        NoticeKind::NothingToSupply => ffi::NoticeKind::NothingToSupply,
        NoticeKind::BeingInstalled => ffi::NoticeKind::BeingInstalled,
        NoticeKind::WaitForImport => ffi::NoticeKind::WaitForImport,
        NoticeKind::ProfileNotAdded => ffi::NoticeKind::ProfileNotAdded,
        NoticeKind::ProfileNotChanged => ffi::NoticeKind::ProfileNotChanged,
        NoticeKind::ProfileNotRemoved => ffi::NoticeKind::ProfileNotRemoved,
        NoticeKind::BatteryLow(_) => ffi::NoticeKind::BatteryLow,
        NoticeKind::BatteryAlmostEmpty(_) => ffi::NoticeKind::BatteryAlmostEmpty,
        NoticeKind::Charging(_) => ffi::NoticeKind::Charging,
        NoticeKind::Charged => ffi::NoticeKind::Charged,
        NoticeKind::WaitForUpdate => ffi::NoticeKind::WaitForUpdate,
        NoticeKind::WaitForInstallation => ffi::NoticeKind::WaitForInstallation,
        NoticeKind::ConnectToUpdate => ffi::NoticeKind::ConnectToUpdate,
        NoticeKind::ConnectToInstall => ffi::NoticeKind::ConnectToInstall,
        NoticeKind::UpdateFound(_) => ffi::NoticeKind::UpdateFound,
        NoticeKind::UpdateOnline(_) => ffi::NoticeKind::UpdateOnline,
        NoticeKind::UpdateDamaged => ffi::NoticeKind::UpdateDamaged,
        NoticeKind::UpdateReady => ffi::NoticeKind::UpdateReady,
        NoticeKind::UpdateStopped => ffi::NoticeKind::UpdateStopped,
        NoticeKind::Updated(_) => ffi::NoticeKind::Updated,
        NoticeKind::RolledBack(_) => ffi::NoticeKind::RolledBack,
        NoticeKind::ControllerConnected => ffi::NoticeKind::ControllerConnected,
        NoticeKind::ControllerDisconnected => ffi::NoticeKind::ControllerDisconnected,
        NoticeKind::NetworkNeedsAccount => ffi::NoticeKind::NetworkNeedsAccount,
        NoticeKind::NetworkSetsClock => ffi::NoticeKind::NetworkSetsClock,
        NoticeKind::NetworkTooOld => ffi::NoticeKind::NetworkTooOld,
        NoticeKind::WifiBlocked => ffi::NoticeKind::WifiBlocked,
        NoticeKind::BluetoothOff => ffi::NoticeKind::BluetoothOff,
        NoticeKind::BluetoothNeeded => ffi::NoticeKind::BluetoothNeeded,
        NoticeKind::DeviceConnecting => ffi::NoticeKind::DeviceConnecting,
        NoticeKind::WaitForDevice => ffi::NoticeKind::WaitForDevice,
        NoticeKind::DeviceNotForgotten => ffi::NoticeKind::DeviceNotForgotten,
        NoticeKind::CloseToTest => ffi::NoticeKind::CloseToTest,
        NoticeKind::CloseFirst => ffi::NoticeKind::CloseFirst,
        NoticeKind::GameClosing => ffi::NoticeKind::GameClosing,
        NoticeKind::TestFailed => ffi::NoticeKind::TestFailed,
    }
}

fn import_step(step: ImportStep) -> ffi::ImportStep {
    match step {
        ImportStep::NoDrive => ffi::ImportStep::ImportNoDrive,
        ImportStep::Reading => ffi::ImportStep::ImportReading,
        ImportStep::Unreadable => ffi::ImportStep::ImportUnreadable,
        ImportStep::NothingFound => ffi::ImportStep::ImportNothingFound,
        ImportStep::SeveralDrives => ffi::ImportStep::ImportSeveralDrives,
        ImportStep::Choose => ffi::ImportStep::ImportChoose,
        ImportStep::Copy => ffi::ImportStep::ImportCopy,
        ImportStep::Done => ffi::ImportStep::ImportDone,
        ImportStep::DriveRemoved => ffi::ImportStep::ImportDriveRemoved,
        ImportStep::StorageFull => ffi::ImportStep::ImportStorageFull,
        ImportStep::Help => ffi::ImportStep::ImportHelp,
        ImportStep::Recipe => ffi::ImportStep::ImportRecipe,
        ImportStep::RecipeFile => ffi::ImportStep::ImportRecipeFile,
        ImportStep::Destination => ffi::ImportStep::ImportDestination,
    }
}

fn program_standing(shell: &Shell, recipe: &Recipe) -> ffi::ProgramStanding {
    if shell.is_to_be_installed(&GameId::of_recipe(&recipe.id)) {
        ffi::ProgramStanding::ProgramUnderWay
    } else if shell.has_program(recipe) {
        ffi::ProgramStanding::ProgramOnConsole
    } else {
        ffi::ProgramStanding::NewProgram
    }
}

fn supply_from(supply: Option<&Supply>) -> ffi::SupplyFrom {
    match supply.map(|supply| supply.from) {
        Some(SupplyFrom::Program) => ffi::SupplyFrom::FromProgram,
        Some(SupplyFrom::Drive) => ffi::SupplyFrom::FromDrive,
        Some(SupplyFrom::Game) => ffi::SupplyFrom::FromGame,
        None => ffi::SupplyFrom::FromNowhere,
    }
}

fn recipe_refusal(refusal: &RecipeRefusal) -> ffi::NoticeKind {
    match refusal {
        RecipeRefusal::Busy => ffi::NoticeKind::RecipeBusy,
        RecipeRefusal::Unreadable => ffi::NoticeKind::RecipeUnreadable,
        RecipeRefusal::LacksDownload(_) => ffi::NoticeKind::RecipeLacksDownload,
        RecipeRefusal::LacksFile(_) => ffi::NoticeKind::RecipeLacksFile,
        RecipeRefusal::UnderWay => ffi::NoticeKind::RecipeUnderWay,
        RecipeRefusal::Installed => ffi::NoticeKind::RecipeInstalled,
        RecipeRefusal::OtherKind => ffi::NoticeKind::RecipeOtherKind,
        RecipeRefusal::Open => ffi::NoticeKind::RecipeOpen,
        RecipeRefusal::NoRoom => ffi::NoticeKind::NotEnoughSpace,
    }
}

/// The file that the refusal is about; empty for the others.
fn refused_name(refusal: &RecipeRefusal) -> &str {
    match refusal {
        RecipeRefusal::LacksDownload(name) | RecipeRefusal::LacksFile(name) => name,
        _ => "",
    }
}

fn import_failure(reason: Reason) -> ffi::ImportFailure {
    match reason {
        Reason::Damaged => ffi::ImportFailure::DamagedFile,
        Reason::NeedsNewerHearth => ffi::ImportFailure::NeedsNewerHearth,
        Reason::NotRecognised => ffi::ImportFailure::NotRecognised,
        Reason::Encrypted => ffi::ImportFailure::EncryptedGame,
        Reason::DoesNotGoWith => ffi::ImportFailure::DoesNotGoWith,
        Reason::AfterAnother => ffi::ImportFailure::AfterAnother,
        Reason::GameOpen => ffi::ImportFailure::GameOpen,
        Reason::ForWhichGame => ffi::ImportFailure::ForWhichGame,
        Reason::NotInstalled => ffi::ImportFailure::NotInstalled,
        Reason::Unreadable => ffi::ImportFailure::UnreadableFile,
        Reason::NotEnoughSpace => ffi::ImportFailure::NoSpace,
        Reason::NotCopied => ffi::ImportFailure::NotCopied,
    }
}

/// A number of bytes as QML's `real`, exact for any storage.
pub(crate) fn bytes(value: u64) -> f64 {
    value as f64
}

fn ffi_direction(direction: Option<state::Direction>) -> ffi::Direction {
    match direction {
        Some(state::Direction::Up) => ffi::Direction::Up,
        Some(state::Direction::Down) => ffi::Direction::Down,
        Some(state::Direction::Left) => ffi::Direction::Left,
        Some(state::Direction::Right) => ffi::Direction::Right,
        None => ffi::Direction::InPlace,
    }
}

/// Milliseconds since the Unix epoch, as `QDateTime` counts them; 0 for a
/// time before it.
fn unix_ms(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}

pub(crate) fn list(values: impl Iterator<Item = i32>) -> QList<i32> {
    let mut list = QList::default();
    for value in values {
        list.append(value);
    }
    list
}

pub(crate) fn count(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// A number of its own for one of the kinds of subjects that are counted,
/// drives and transfers; `first` is that of the number 0.
fn numbered_subject(number: impl TryInto<i32>, first: i32) -> i32 {
    number.try_into().map_or(i32::MIN, |number| {
        first.saturating_sub(number.saturating_mul(3))
    })
}

/// A count or position as Qt's `int`; libraries never come near the limit.
pub(crate) fn index(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

pub fn optional_index(value: Option<usize>) -> i32 {
    value.map_or(-1, index)
}

/// `None` for a value that C++ made up.
fn touched_list(list: ffi::TouchedList) -> Option<List> {
    Some(match list {
        ffi::TouchedList::CriticalButtons => List::CriticalButtons,
        ffi::TouchedList::PowerRows => List::PowerRows,
        ffi::TouchedList::DialogButtons => List::DialogButtons,
        ffi::TouchedList::WhoPlaysProfiles => List::WhoPlays,
        ffi::TouchedList::RecentRow => List::RecentRow,
        ffi::TouchedList::HomeButtons => List::HomeButtons,
        ffi::TouchedList::LibraryTabs => List::LibraryTabs,
        ffi::TouchedList::LibraryGrid => List::Library,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use hearth_games::{Exit, InvalidGameId};
    use std::collections::HashMap;

    use super::*;
    use crate::drives::Drive;
    use crate::importer::Report;
    use crate::importer::tests::{Finding, found};
    use crate::library::tests::{game, library, played};
    use crate::profiles::tests::{players, profile};
    use crate::profiles::{Player, Report as ProfileReport};
    use crate::settings::{Settings, UiScale};
    use crate::state::tests::{opened, opened_for};
    use crate::state::{Action, INDICATOR_MS, LevelKey, ScanId, Volume};

    const UNIT: &str = "hearth-game-1.service";

    fn press(shell: &mut Shell, action: Action) {
        shell.handle(0, Input::Pressed(action));
        shell.handle(0, Input::Released(action));
    }

    #[test]
    fn the_view_follows_settings() -> Result<(), InvalidGameId> {
        let mut shell = opened(library(3)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        press(&mut shell, Action::Down);
        assert!(View::of(&shell).system_focus == ffi::SystemButton::AddButton);
        press(&mut shell, Action::Right);
        let button = View::of(&shell);
        assert!(button.system_focus == ffi::SystemButton::SettingsButton);
        assert!(!button.settings_open);
        press(&mut shell, Action::Accept);
        let sections = View::of(&shell);
        assert!(sections.screen == ffi::Screen::SettingsScreen);
        assert!(sections.settings_open);
        assert!(sections.settings_place == ffi::SettingsPlace::AtSections);
        assert!(
            sections.settings_rows
                == [
                    ffi::SettingsRow::InterfaceSizeRow,
                    ffi::SettingsRow::ReducedMotionRow,
                    ffi::SettingsRow::ScreenOffRow,
                    ffi::SettingsRow::PictureRow,
                    ffi::SettingsRow::FillScreenRow,
                    ffi::SettingsRow::SurroundRow,
                ]
        );
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Left);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Left);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Right);
        press(&mut shell, Action::Quick);
        let menu = View::of(&shell);
        assert!(menu.screen == ffi::Screen::QuickAccess && menu.settings_open);
        assert!(menu.settings_place == ffi::SettingsPlace::AtRows);
        assert_eq!(menu.settings_focus, 3);
        assert!(menu.interface_size == ffi::InterfaceSize::LargerSize);
        assert_eq!(menu.ui_scale, UiScale::Larger.factor());
        assert_eq!((menu.screen_off_minutes, menu.sleep_minutes), (2, 10));
        assert!(menu.picture == ffi::Picture::SoftPicture);
        Ok(())
    }

    #[test]
    fn the_view_follows_the_confirm_button() -> Result<(), InvalidGameId> {
        let mut shell = opened(library(3)?, Settings::default());
        let bottom = View::of(&shell);
        assert!(!bottom.confirms_right);
        assert!(bottom.confirm_choice == ffi::ConfirmChoice::FollowsController);
        shell.handle(0, Input::ConfirmsRight(true));
        assert!(View::of(&shell).confirms_right);

        let mut settings = Settings::default();
        settings.preferences.confirm_button = ConfirmButton::Bottom;
        let shell = opened(library(3)?, settings);
        assert!(View::of(&shell).confirm_choice == ffi::ConfirmChoice::AlwaysBottom);
        Ok(())
    }

    #[test]
    fn an_imported_game_counts_at_once() -> Result<(), InvalidGameId> {
        let mut shell = opened(library(12)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        let before = View::of(&shell);
        assert_eq!((before.library_games, before.library_tile), (12, false));

        shell.handle(0, Input::Import(Report::Imported(game(12)?)));
        let after = View::of(&shell);
        assert_eq!((after.library_games, after.library_tile), (13, true));
        Ok(())
    }

    #[test]
    fn the_game_being_copied_is_one_of_those_found() -> Result<(), Box<dyn std::error::Error>> {
        const SETTLED_MS: u64 = 1_000;
        let (drive, scan) = (DriveId(1), ScanId(1));
        let mut shell = opened(library(3)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Accept);
        shell.handle(
            0,
            Input::Drives(vec![Drive {
                id: drive,
                label: None,
                size: 0,
                mounts: vec!["/run/media/1".into()],
                plugged_in: true,
            }]),
        );
        let found = found(&[
            Finding::new("Left out"),
            Finding::new("First"),
            Finding::new("Second"),
        ])?;
        shell.handle(
            0,
            Input::Import(Report::Scanned {
                drive,
                scan,
                found: Some(found.clone()),
            }),
        );
        for action in [Action::Down, Action::Accept, Action::Up, Action::Accept] {
            shell.handle(SETTLED_MS, Input::Pressed(action));
            shell.handle(SETTLED_MS, Input::Released(action));
        }

        for index in 0..2 {
            shell.handle(SETTLED_MS, Input::Import(Report::Copying { index }));
            let import = View::of(&shell).import;
            assert!(import.step == ffi::ImportStep::ImportCopy);
            assert_eq!(import.found, Some(found.clone()));
            let position = i32::try_from(index)?;
            assert_eq!((import.index, import.copying), (position, position + 1));
            let transfers = View::of(&shell).add.transfers;
            assert_eq!(transfers.len(), 1);
            assert_eq!((transfers[0].title.as_str(), transfers[0].games), ("", 2));
        }
        Ok(())
    }

    #[test]
    fn the_view_follows_the_state() -> Result<(), InvalidGameId> {
        let mut shell = opened(library(20)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        shell.handle(0, Input::LibraryColumns(6));
        let home = View::of(&shell);
        assert!(home.screen == ffi::Screen::Home);
        assert!(!home.library_open);
        assert_eq!(home.recent_games, (0..12).collect::<Vec<_>>());
        assert_eq!((home.recent_slots, home.library_tile), (13, true));
        assert_eq!(home.library_games, 20);
        assert_eq!(
            (home.session_game, home.spinner_game, home.dialog_target),
            (-1, -1, -1)
        );

        for _ in 0..12 {
            press(&mut shell, Action::Right);
        }
        assert_eq!(View::of(&shell).recent_focus, 12);
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Down);
        assert!(View::of(&shell).library_open);
        assert_eq!(View::of(&shell).library_focus, 6);
        press(&mut shell, Action::Accept);
        let launching = View::of(&shell);
        assert!(launching.screen == ffi::Screen::Launching);
        assert_eq!(launching.session_game, 6);

        shell.handle(
            0,
            Input::GameStarted {
                instance: UNIT.into(),
            },
        );
        shell.handle(0, Input::GameMapped(UNIT.into()));
        shell.handle(0, Input::Foreground(Some(UNIT.into())));
        press(&mut shell, Action::Quick);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Accept);
        let menu = View::of(&shell);
        assert!(menu.screen == ffi::Screen::QuickAccess);
        assert!(menu.menu_dialog == ffi::Dialog::CloseDialog);
        assert!(menu.home_dialog == ffi::Dialog::NoDialog);
        assert!(
            menu.menu_entries
                == [
                    ffi::MenuEntry::VolumeRow,
                    ffi::MenuEntry::CloseGame,
                    ffi::MenuEntry::PowerEntry,
                ]
        );
        assert_eq!((menu.menu_focus, menu.session_game), (1, 6));
        assert_eq!(menu.recent_games[..2], [6, 0]);

        shell.handle(0, Input::GameExited(Exit::GpuFailed));
        let ended = View::of(&shell);
        assert!(ended.screen == ffi::Screen::QuickAccess);
        assert!(ended.menu_dialog == ffi::Dialog::NoDialog);
        assert!(
            ended.notices
                == [NoticeView {
                    kind: ffi::NoticeKind::DisplayFailed,
                    tone: ffi::Tone::DangerTone,
                    subject: 6,
                    name: "0006".into(),
                    app: false,
                    count: 0,
                    others: 0,
                }]
        );
        Ok(())
    }

    #[test]
    fn the_menu_over_home_keeps_the_dialog_under_it() -> Result<(), InvalidGameId> {
        let mut shell = opened(library(3)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        shell.handle(0, Input::LibraryColumns(6));
        press(&mut shell, Action::Right);
        let home = View::of(&shell);
        assert_eq!(home.recent_slots, 12);
        assert!(!home.library_tile);
        press(&mut shell, Action::Quick);
        let menu = View::of(&shell);
        assert!(menu.screen == ffi::Screen::QuickAccess);
        assert_eq!((menu.menu_entries.len(), menu.menu_focus), (2, 0));

        press(&mut shell, Action::Back);
        press(&mut shell, Action::Left);
        press(&mut shell, Action::Accept);
        shell.handle(
            0,
            Input::GameStarted {
                instance: UNIT.into(),
            },
        );
        shell.handle(0, Input::GameMapped(UNIT.into()));
        shell.handle(0, Input::Foreground(Some(UNIT.into())));
        press(&mut shell, Action::Guide);
        shell.handle(0, Input::Foreground(None));

        press(&mut shell, Action::Right);
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Right);
        press(&mut shell, Action::Quick);
        let menu = View::of(&shell);
        assert!(menu.home_dialog == ffi::Dialog::SwitchDialog);
        assert_eq!((menu.home_dialog_focus, menu.dialog_target), (1, 1));
        assert!(menu.menu_dialog == ffi::Dialog::NoDialog);
        assert!(menu.menu_entries[..2] == [ffi::MenuEntry::VolumeRow, ffi::MenuEntry::CloseGame]);
        assert_eq!(menu.menu_focus, 0);
        Ok(())
    }

    fn as_shown(shell: &Shell, before: &View) -> View {
        View::of(shell).after(before)
    }

    #[test]
    fn the_view_follows_profiles_and_keeps_what_fades_out() -> Result<(), InvalidGameId> {
        let mut shell = opened_for(players(3), library(3)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        press(&mut shell, Action::Up);
        let home = View::of(&shell);
        assert!(home.system_focus == ffi::SystemButton::ProfileButton);
        assert_eq!(home.profiles.listed.len(), 3);
        assert_eq!((home.profiles.current, home.profiles.spinner), (0, -1));

        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Right);
        let row = as_shown(&shell, &home);
        assert!(row.screen == ffi::Screen::ProfilesScreen);
        assert!(row.profiles.open && row.profiles.add_tile);
        assert!(row.profiles.place == ffi::ProfilesPlace::AtProfiles);
        assert_eq!(row.profiles.focus, 1);

        press(&mut shell, Action::Action);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Accept);
        let page = as_shown(&shell, &row);
        assert!(page.profiles.place == ffi::ProfilesPlace::AtProfilePage);
        assert!(page.home_dialog == ffi::Dialog::RemoveProfileDialog);
        assert_eq!(page.profiles.chosen.number, 2);
        assert_eq!((page.profiles.rows.len(), page.profiles.row_focus), (3, 2));

        press(&mut shell, Action::Back);
        press(&mut shell, Action::Up);
        press(&mut shell, Action::Accept);
        let pictures = as_shown(&shell, &page);
        assert!(pictures.profiles.place == ffi::ProfilesPlace::AtProfilePicture);
        let marked = pictures.profiles.avatar_marked.clone();
        assert_eq!(marked, profile(1).avatar);
        assert_eq!(pictures.profiles.avatar_tab, 0);
        press(&mut shell, Action::R1);
        assert_eq!(as_shown(&shell, &pictures).profiles.avatar_tab, 1);
        press(&mut shell, Action::Back);
        assert_eq!(as_shown(&shell, &pictures).profiles.avatar_marked, marked);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Accept);

        press(&mut shell, Action::Right);
        press(&mut shell, Action::Accept);
        let removed = as_shown(&shell, &page);
        assert_eq!(removed.profiles.listed.len(), 2);
        assert_eq!(removed.profiles.focus, 1);
        assert_eq!(removed.profiles.chosen.number, 2);
        assert_eq!(removed.profiles.row_focus, 2);

        press(&mut shell, Action::Accept);
        shell.handle(6_000, Input::Tick);
        let waits = as_shown(&shell, &removed);
        assert_eq!(waits.profiles.spinner, 1);
        press(&mut shell, Action::Back);
        shell.handle(9_000, Input::ShuttingDown);
        assert_eq!(as_shown(&shell, &waits).profiles.spinner, 1);
        Ok(())
    }

    #[test]
    fn a_profile_shows_its_number_or_the_name_chosen_for_it() {
        let default = ProfileView::of(&profile(1));
        assert_eq!((default.number, &*default.name), (2, ""));
        let chosen = ProfileView::of(&Profile {
            name: ProfileName::Chosen("Player 7".into()),
            ..profile(1)
        });
        assert_eq!((chosen.number, &*chosen.name), (0, "Player 7"));
    }

    #[test]
    fn the_options_of_a_game_tell_what_the_new_current_profile_did() -> Result<(), InvalidGameId> {
        let title = |shell: &Shell| {
            let title = View::of(shell).option_title;
            title.map(|title| (title.play_seconds, title.last_played))
        };
        let mut shell = opened_for(players(2), library(3)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        press(&mut shell, Action::Option);
        assert_eq!(title(&shell), Some((0, None)));

        let play = Play {
            play_time: Duration::from_secs(90),
            ..played(20)
        };
        for details in [false, true] {
            for (number, history, told) in [
                (1, HashMap::from([(game(0)?.id, play)]), (90, Some(20_000))),
                (0, HashMap::new(), (0, None)),
            ] {
                let player = Player {
                    profile: profile(number).id,
                    history,
                };
                shell.handle(0, Input::Profile(ProfileReport::MadeCurrent(player)));
                assert_eq!(title(&shell), Some(told));
                assert_eq!(View::of(&shell).details_open, details);
            }
            press(&mut shell, Action::Down);
            press(&mut shell, Action::Accept);
        }
        Ok(())
    }

    #[test]
    fn the_view_follows_who_plays_under_the_switch_dialog() -> Result<(), InvalidGameId> {
        let mut shell = opened_for(players(2), library(3)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        let home = View::of(&shell);
        assert_eq!(
            (home.dialog_target, home.profiles.who_plays_focus),
            (-1, -1)
        );

        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Accept);
        shell.handle(
            0,
            Input::GameStarted {
                instance: "game".into(),
            },
        );
        shell.handle(0, Input::GameMapped("game".into()));
        press(&mut shell, Action::Guide);
        shell.handle(0, Input::Foreground(None));
        press(&mut shell, Action::Right);
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Right);
        let asks = View::of(&shell);
        assert!(asks.screen == ffi::Screen::Home);
        assert_eq!((asks.dialog_target, asks.profiles.who_plays_focus), (1, 1));

        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Quick);
        let menu = as_shown(&shell, &asks);
        assert!(menu.home_dialog == ffi::Dialog::SwitchDialog);
        assert_eq!((menu.dialog_target, menu.profiles.who_plays_focus), (1, 1));
        assert_eq!(menu.session_game, 0);

        press(&mut shell, Action::Quick);
        press(&mut shell, Action::Back);
        press(&mut shell, Action::Back);
        let closed = as_shown(&shell, &menu);
        assert_eq!(
            (closed.dialog_target, closed.profiles.who_plays_focus),
            (1, -1)
        );
        Ok(())
    }

    #[test]
    fn the_entries_of_a_menu_stand_while_it_fades_out() -> Result<(), InvalidGameId> {
        let mut shell = opened(library(20)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        shell.handle(0, Input::LibraryColumns(6));
        press(&mut shell, Action::Quick);
        press(&mut shell, Action::Down);
        let menu = View::of(&shell);
        assert!(menu.menu_entries == [ffi::MenuEntry::VolumeRow, ffi::MenuEntry::PowerEntry]);
        press(&mut shell, Action::Back);
        let closed = View::of(&shell).after(&menu);
        assert!(closed.screen == ffi::Screen::Home);
        assert!(closed.menu_entries == menu.menu_entries);
        assert_eq!(closed.menu_focus, 1);

        press(&mut shell, Action::Quick);
        let reopened = View::of(&shell).after(&closed);
        assert_eq!((reopened.menu_entries.len(), reopened.menu_focus), (2, 0));
        Ok(())
    }

    #[test]
    fn the_level_of_the_indicator_stands_while_it_fades_out() -> Result<(), InvalidGameId> {
        let mut shell = opened(library(3)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        let connected = DisplayEvent::Connected(Display {
            id: 1,
            connector: "eDP-1".into(),
            built_in: true,
            identity: None,
        });
        let configured = DisplayEvent::Configured {
            serial: 0,
            configuration: Configuration {
                enabled: vec![1],
                primary: Some(1),
            },
        };
        shell.handle(0, Input::Display(DisplayEvent::LidClosed(false)));
        shell.handle(0, Input::Display(connected));
        shell.handle(0, Input::Display(configured));
        shell.handle(0, Input::Brightness(Some(50)));
        let key = LevelKey::Step {
            level: Level::Brightness,
            up: true,
        };
        shell.handle(0, Input::LevelKey { key, pressed: true });
        shell.handle(
            0,
            Input::LevelKey {
                key,
                pressed: false,
            },
        );
        let shown = View::of(&shell);
        assert!(shown.indicator_shown);
        assert!(shown.indicator_level == ffi::Level::BrightnessLevel);
        shell.handle(INDICATOR_MS, Input::Tick);
        let hidden = View::of(&shell).after(&shown);
        assert!(!hidden.indicator_shown);
        assert!(hidden.indicator_level == ffi::Level::BrightnessLevel);
        assert_eq!(hidden.indicator_percent, 50);
        Ok(())
    }

    #[test]
    fn the_indicator_keeps_its_value_when_the_output_goes() -> Result<(), InvalidGameId> {
        let mut shell = opened(library(3)?, Settings::default());
        let volume = Volume {
            percent: 40,
            muted: true,
        };
        shell.handle(0, Input::Volume(Some(volume)));
        let key = LevelKey::Mute;
        shell.handle(0, Input::LevelKey { key, pressed: true });
        let shown = View::of(&shell);
        shell.handle(0, Input::Volume(None));
        let hidden = View::of(&shell).after(&shown);
        assert_eq!((hidden.volume, hidden.muted), (-1, false));
        assert!(!hidden.indicator_shown);
        assert_eq!(
            (hidden.indicator_percent, hidden.indicator_muted),
            (40, true)
        );
        Ok(())
    }

    #[test]
    fn only_the_buttons_that_change_are_asked_for() {
        let changes = |before, after| changed_buttons(before, after).collect::<Vec<_>>();
        let in_place = ButtonMarks::ALL.map(|marks| (marks, SeenButtons::default()));
        let mut moved = in_place;
        moved[1].1.0.swap(0, 1);
        assert_eq!(changes(None, Some(in_place)), in_place, "after a start");
        assert_eq!(changes(Some(in_place), Some(in_place)), []);
        assert_eq!(changes(Some(in_place), Some(moved)), [moved[1]]);
        assert_eq!(changes(Some(moved), None), []);
    }

    #[test]
    fn labels_of_a_later_protocol_show_positions() {
        assert_eq!(
            button_marks(ffi::ButtonLabels::Nintendo),
            ButtonMarks::Nintendo
        );
        assert_eq!(
            button_marks(ffi::ButtonLabels { repr: i32::MAX }),
            ButtonMarks::Unknown
        );
    }
}
