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

use std::path::PathBuf;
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
use hearth_games::{
    ButtonLayout, ButtonMarks, Picture, Position, SaveError, SeenButtons, Surround, SystemId,
};
use hearth_library::{Candidate, Game, NotImported, Play, Profile, ProfileName, Reason};
use tracing::{debug, error, info};

use crate::about::About;
use crate::audio::VolumeSender;
use crate::backlight::BrightnessCommand;
use crate::drives::DriveId;
use crate::importer::{self, Found, Report};
use crate::input::{self, DisplayInfo, GameButton, Key, ShellAction, SystemKey};
use crate::language::Language;
use crate::library::{Library, key_hue};
use crate::logind::PowerCommand;
use crate::settings::UiScale;
use crate::state::text_entry::{self, Phase};
use crate::state::{
    self, Class, Configuration, Confirm, ControllerEvent, Copying, Dialog, DialogButton, Display,
    DisplayEvent, DisplayName, Effect, GameButtons, GameOption, HomeView, Identity, ImportStep,
    Input, Light, LightChange, MenuEntry, MenuOver, Milestone, Mode, Notice, NoticeKind, Outcome,
    Page, Place, PowerRequest, ProfileRow, ProfilesPlace, Screen, Section, SettingsRow, Shell,
    Subject, SystemButton,
};
use crate::supervisor::Command;
use crate::text_view::{self, TextEntryView};

pub use crate::bridge::controller::ShellController;
use crate::bridge::controller::ffi;

/// Roles of the title list model, from `Qt::UserRole`.
const ROLES: [&str; 6] = ["game", "name", "hue", "cover", "playSeconds", "lastPlayed"];

/// What runs the effects outside the interface.
pub struct Services {
    /// Games, the inhibitor and the settings.
    pub supervisor: Sender<Command>,
    pub power: Sender<PowerCommand>,
    pub volume: VolumeSender,
    pub brightness: Sender<BrightnessCommand>,
    pub importer: Sender<importer::Command>,
}

pub struct ShellControllerRust {
    shell: Shell,
    /// What the properties show, as last published.
    view: View,
    services: Services,
    /// Presentation only, so not part of the state machine.
    button_labels: ffi::ButtonLabels,
    /// Read once: none of it changes while the shell runs.
    about: About,
    /// The systems whose games the console runs.
    systems: Vec<SystemId>,
    /// Where the files of the pictures of profiles are.
    avatars: PathBuf,
    text_entry: UniquePtr<TextEntryView>,
}

impl ShellControllerRust {
    fn publish_text_entry(&mut self) {
        if let Some(view) = self.text_entry.as_mut() {
            view.publish(self.shell.text_entry());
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
    /// `systems` are those whose games the console runs, `avatars` the
    /// directory of the pictures of profiles.
    pub fn create(
        shell: Shell,
        services: Services,
        systems: Vec<SystemId>,
        avatars: PathBuf,
    ) -> UniquePtr<Self> {
        ffi::new_shell_controller(ffi::ShellSetup {
            state: Box::new(ShellControllerRust {
                view: View::of(&shell),
                shell,
                services,
                button_labels: ffi::ButtonLabels::Position,
                about: About::read(),
                text_entry: TextEntryView::create(),
                systems,
                avatars,
            }),
        })
    }

    /// Feeds one input, at `now_ms`, to the state machine, publishes what
    /// changed and runs the effects in order.
    pub fn handle(mut self: Pin<&mut Self>, now_ms: u64, input: Input) {
        // Qt's views must know of a new row before and after it comes.
        let new_row = match &input {
            Input::Import(Report::Imported(game)) => self.shell.library().row_to_add(game),
            _ => None,
        };
        if let Some(row) = new_row.map(index) {
            let list = ffi::QModelIndex::default();
            self.as_mut().begin_insert_rows(&list, row, row);
        }
        let effects = self.as_mut().rust_mut().shell.handle(now_ms, input);
        if new_row.is_some() {
            self.as_mut().end_insert_rows();
        }
        let view = View::of(&self.shell).after(&self.view);
        let before = std::mem::replace(&mut self.as_mut().rust_mut().view, view);
        self.as_mut().publish(&before);
        self.as_mut().rust_mut().publish_text_entry();
        self.as_mut().request_game_buttons(&before);
        for effect in effects {
            self.as_mut().run(effect);
        }
        self.schedule_tick();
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
        let changes: [(bool, Notify); 57] = [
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
                before.library_focus != after.library_focus,
                Self::library_focus_changed,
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
                before.save_error != after.save_error,
                Self::save_error_changed,
            ),
            (
                before.spinner_game != after.spinner_game,
                Self::spinner_game_changed,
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
            // Before the options panel, whose place beside it a dialog that
            // fades out keeps.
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
            (
                before.request_pending != after.request_pending,
                Self::request_pending_changed,
            ),
            (
                before.power_rows != after.power_rows,
                Self::power_rows_changed,
            ),
            (
                before.power_focus != after.power_focus,
                Self::power_focus_changed,
            ),
            (before.volume != after.volume, Self::volume_changed),
            (before.muted != after.muted, Self::muted_changed),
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
            (before.players != after.players, Self::players_changed),
            (
                before.system_focus != after.system_focus,
                Self::system_focus_changed,
            ),
            (
                before.settings_open != after.settings_open,
                Self::settings_open_changed,
            ),
            (before.import != after.import, Self::import_changed),
            (
                before.settings_place != after.settings_place,
                Self::settings_place_changed,
            ),
            (
                before.settings_section != after.settings_section,
                Self::settings_section_changed,
            ),
            (
                before.settings_rows != after.settings_rows,
                Self::settings_rows_changed,
            ),
            (
                before.settings_focus != after.settings_focus,
                Self::settings_focus_changed,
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
            (before.vibration != after.vibration, Self::vibration_changed),
            (
                before.reduced_motion != after.reduced_motion,
                Self::reduced_motion_changed,
            ),
        ];
        for (changed, notify) in changes {
            if changed {
                notify(self.as_mut());
            }
        }
    }

    fn run(self: Pin<&mut Self>, effect: Effect) {
        let command = match effect {
            Effect::StartGame { game } => match self.shell.library().get(game) {
                Some(title) => Command::Start {
                    profile: self.shell.profiles().current(),
                    game: title.clone(),
                },
                None => {
                    error!(game, "no such title to start");
                    return;
                }
            },
            Effect::PauseGame => Command::Pause,
            Effect::ResumeGame => Command::Resume,
            Effect::StopGame => Command::Stop,
            Effect::KillGame => Command::Kill,
            Effect::GameShown => Command::Shown,
            Effect::Request(request) => return self.ask_logind(PowerCommand::Request(request)),
            Effect::ReadConsole => {
                self.ask_logind(PowerCommand::ReadSleepAvailable);
                return self.ask_backlight(BrightnessCommand::Read);
            }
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
            Effect::StoreSettings => Command::StoreSettings(self.shell.settings()),
            Effect::ConfigureDisplays {
                serial,
                enabled,
                primary,
            } => return self.displays_requested(serial, &enabled.into(), primary),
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
                        found: Arc::clone(copying.found()),
                        games: copying.games().to_vec(),
                    });
                }
                return;
            }
            Effect::StopImport => return self.ask_importer(importer::Command::Stop),
            Effect::ReadFreeSpace => {
                return self.ask_importer(importer::Command::ReadFreeSpace);
            }
            Effect::Profile(request) => Command::Profile(request),
            Effect::HistoryChanged => return self.history_changed(),
            Effect::MapMenu => return self.menu_requested(true),
            Effect::UnmapMenu => return self.menu_requested(false),
            Effect::MapNotices => return self.notices_requested(true),
            Effect::UnmapNotices => return self.notices_requested(false),
            Effect::TitleChanged { game } => return self.title_changed(game),
            Effect::Boundary(direction) => return self.boundary_reached(ffi_direction(direction)),
            Effect::Milestone(milestone) => return self.log_milestone(milestone),
        };
        if let Err(error) = self.services.supervisor.try_send(command) {
            error!(command = ?error.into_inner(), "the game supervisor is gone");
        }
    }

    fn ask_logind(&self, command: PowerCommand) {
        if self.services.power.try_send(command).is_err() {
            error!(?command, "nothing asks logind any more");
        }
    }

    fn ask_importer(&self, command: importer::Command) {
        if self.services.importer.try_send(command).is_err() {
            error!("nothing reads the USB drives any more");
        }
    }

    fn ask_backlight(&self, command: BrightnessCommand) {
        if self.services.brightness.try_send(command).is_err() {
            error!(?command, "nothing follows the brightness any more");
        }
    }

    /// Every role of the title of `game` may have changed.
    fn title_changed(self: Pin<&mut Self>, game: usize) {
        let Some(row) = self.shell.library().row(game) else {
            return;
        };
        let title = self.index(index(row), 0, &ffi::QModelIndex::default());
        self.data_changed(&title, &title, &QList::default());
    }

    /// The play times and dates of every title may have changed.
    fn history_changed(self: Pin<&mut Self>) {
        let list = ffi::QModelIndex::default();
        if let Some(last) = self.shell.library().len().checked_sub(1) {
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

    pub(crate) fn title_hue(&self, game: i32) -> i32 {
        self.title(game)
            .map(|title| i32::from(key_hue(&title.id)))
            .unwrap_or_default()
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

    pub(crate) fn game_at_row(&self, row: i32) -> i32 {
        let rows = self.shell.library().rows();
        optional_index(
            usize::try_from(row)
                .ok()
                .and_then(|row| rows.get(row).copied()),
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

    pub(crate) fn action(self: Pin<&mut Self>, action: ShellAction, pressed: bool, time: u32) {
        if let Some(action) = input::from_action(action) {
            self.press(action, pressed, time);
        }
    }

    pub(crate) fn key(
        mut self: Pin<&mut Self>,
        key: Key,
        text: &QString,
        pressed: bool,
        time: u32,
    ) {
        if self.shell.is_typing() {
            let now_ms = input::event_time(time, input::now_ms());
            for typed in input::typing_from_key(key, &text.to_string(), pressed) {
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
        let phase = match phase {
            ffi::TouchPhase::TouchDown => Phase::Down,
            ffi::TouchPhase::TouchMoved => Phase::Moved,
            ffi::TouchPhase::TouchUp => Phase::Up,
            _ => Phase::Cancelled,
        };
        self.handle_now(Input::Typing(text_entry::Input::Touch {
            finger,
            phase,
            x,
            y,
        }));
    }

    pub(crate) fn place_text_caret(self: Pin<&mut Self>, position: i32) {
        let Some((_, entry)) = self.shell.text_entry() else {
            return;
        };
        let index = text_view::char_index(&entry.text(), position);
        self.handle_now(Input::Typing(text_entry::Input::PlaceCaret(index)));
    }

    pub(crate) fn cancel_text(self: Pin<&mut Self>) {
        self.handle_now(Input::Typing(text_entry::Input::Cancel));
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

    pub(crate) fn set_button_labels(mut self: Pin<&mut Self>, labels: ffi::ButtonLabels) {
        let labels = known_labels(labels);
        if labels != self.button_labels {
            self.as_mut().rust_mut().button_labels = labels;
            self.button_labels_changed();
        }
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

    pub(crate) fn controller_removed(self: Pin<&mut Self>, id: u32) {
        self.handle_now(Input::Controller(ControllerEvent::Removed { id }));
    }

    pub(crate) fn controllers_done(self: Pin<&mut Self>) {
        self.handle_now(Input::Controller(ControllerEvent::Done));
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

    pub(crate) fn screen(&self) -> ffi::Screen {
        self.view.screen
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
        let mut games = QList::default();
        for &game in &self.view.recent_games {
            games.append(game);
        }
        games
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

    pub(crate) fn library_focus(&self) -> i32 {
        self.view.library_focus
    }

    pub(crate) fn suspended_game(&self) -> i32 {
        self.view.suspended_game
    }

    pub(crate) fn session_game(&self) -> i32 {
        self.view.session_game
    }

    pub(crate) fn save_error(&self) -> ffi::SaveError {
        self.view.save_error
    }

    pub(crate) fn spinner_game(&self) -> i32 {
        self.view.spinner_game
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
        }
        title
    }

    pub(crate) fn menu_over_game(&self) -> bool {
        self.view.menu_over_game
    }

    pub(crate) fn menu_entries(&self) -> QList<i32> {
        let mut entries = QList::default();
        for &entry in &self.view.menu_entries {
            entries.append(entry.repr);
        }
        entries
    }

    pub(crate) fn menu_focus(&self) -> i32 {
        self.view.menu_focus
    }

    pub(crate) fn request_pending(&self) -> bool {
        self.view.request_pending
    }

    pub(crate) fn power_rows(&self) -> QList<i32> {
        let mut rows = QList::default();
        for &row in &self.view.power_rows {
            rows.append(row.repr);
        }
        rows
    }

    pub(crate) fn power_focus(&self) -> i32 {
        self.view.power_focus
    }

    pub(crate) fn volume(&self) -> i32 {
        self.view.volume
    }

    pub(crate) fn muted(&self) -> bool {
        self.view.muted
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
            notice.insert(
                QString::from("noticeClass"),
                QVariant::from(&shown.class.repr),
            );
            notice.insert(QString::from("subject"), QVariant::from(&shown.subject));
            notice.insert(
                QString::from("name"),
                QVariant::from(&QString::from(shown.name.as_str())),
            );
            notice.insert(QString::from("count"), QVariant::from(&shown.count));
            notice.insert(QString::from("others"), QVariant::from(&shown.others));
            notices.append(QVariant::from(&notice));
        }
        notices
    }

    pub(crate) fn players(&self) -> QList<i32> {
        let mut players = QList::default();
        for &player in &self.view.players {
            players.append(player);
        }
        players
    }

    pub(crate) fn button_labels(&self) -> ffi::ButtonLabels {
        self.button_labels
    }

    pub(crate) fn system_focus(&self) -> ffi::SystemButton {
        self.view.system_focus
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

    pub(crate) fn import_free_bytes(&self) -> f64 {
        self.view.import.free_bytes
    }

    pub(crate) fn import_fits(&self) -> bool {
        self.view.import.fits
    }

    pub(crate) fn import_games(&self) -> i32 {
        self.view.import.games
    }

    pub(crate) fn import_title(&self) -> QString {
        QString::from(self.view.import.title.as_str())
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

    pub(crate) fn import_imported(&self) -> i32 {
        self.view.import.imported
    }

    pub(crate) fn import_already(&self) -> i32 {
        self.view.import.already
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

    pub(crate) fn found_has_cover(&self, found: i32) -> bool {
        self.found_game(found).is_some_and(Candidate::has_cover)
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

    pub(crate) fn set_import_lines(self: Pin<&mut Self>, lines: i32) {
        let lines = usize::try_from(lines).unwrap_or_default();
        self.handle_now(Input::ImportLines(lines));
    }

    /// The extensions of the game files the console imports, as the player
    /// reads them.
    pub(crate) fn game_extensions(&self) -> QString {
        let extensions: Vec<_> = hearth_library::extensions(&self.systems)
            .into_iter()
            .map(|extension| format!(".{extension}"))
            .collect();
        QString::from(extensions.join(", ").as_str())
    }

    pub(crate) fn settings_place(&self) -> ffi::SettingsPlace {
        self.view.settings_place
    }

    pub(crate) fn settings_section(&self) -> ffi::SettingsSection {
        self.view.settings_section
    }

    pub(crate) fn settings_rows(&self) -> QList<i32> {
        let mut rows = QList::default();
        for &row in &self.view.settings_rows {
            rows.append(row.repr);
        }
        rows
    }

    pub(crate) fn settings_focus(&self) -> i32 {
        self.view.settings_focus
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

    pub(crate) fn picture(&self) -> ffi::Picture {
        self.view.picture
    }

    pub(crate) fn surround(&self) -> ffi::Surround {
        self.view.surround
    }

    pub(crate) fn fill_screen(&self) -> bool {
        self.view.fill_screen
    }

    pub(crate) fn buttons_in_games(&self) -> ffi::ButtonLayout {
        self.view.buttons_in_games
    }

    pub(crate) fn vibration(&self) -> bool {
        self.view.vibration
    }

    pub(crate) fn reduced_motion(&self) -> bool {
        self.view.reduced_motion
    }

    pub(crate) fn settings_sections(&self) -> QList<i32> {
        let mut sections = QList::default();
        for section in Section::ALL {
            sections.append(settings_section(section).repr);
        }
        sections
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

    pub(crate) fn text_entry(&self) -> *mut TextEntryView {
        self.text_entry.as_mut_ptr()
    }

    pub(crate) fn row_count(&self, _parent: &ffi::QModelIndex) -> i32 {
        index(self.shell.library().len())
    }

    pub(crate) fn data(&self, model_index: &ffi::QModelIndex, role: i32) -> QVariant {
        let game = self.game_at_row(model_index.row());
        let Some(title) = self.title(game) else {
            return QVariant::default();
        };
        match role - ItemDataRole::UserRole.repr {
            0 => QVariant::from(&game),
            1 => QVariant::from(&QString::from(title.title.as_str())),
            2 => QVariant::from(&i32::from(key_hue(&title.id))),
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
    library_focus: i32,
    suspended_game: i32,
    session_game: i32,
    save_error: ffi::SaveError,
    spinner_game: i32,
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
    menu_over_game: bool,
    menu_entries: Vec<ffi::MenuEntry>,
    menu_focus: i32,
    request_pending: bool,
    power_rows: Vec<ffi::PowerRow>,
    power_focus: i32,
    volume: i32,
    muted: bool,
    brightness: i32,
    session_seconds: i32,
    played_seconds: i32,
    screen_choice: ffi::DisplayMode,
    display_mode: ffi::DisplayMode,
    notices: Vec<NoticeView>,
    players: Vec<i32>,
    system_focus: ffi::SystemButton,
    settings_open: bool,
    import: ImportView,
    profiles: ProfilesView,
    settings_place: ffi::SettingsPlace,
    settings_section: ffi::SettingsSection,
    settings_rows: Vec<ffi::SettingsRow>,
    settings_focus: i32,
    interface_size: ffi::InterfaceSize,
    ui_scale: f64,
    screen_off_minutes: i32,
    sleep_minutes: i32,
    picture: ffi::Picture,
    surround: ffi::Surround,
    fill_screen: bool,
    buttons_in_games: ffi::ButtonLayout,
    vibration: bool,
    reduced_motion: bool,
    /// What the open game, or the last one, sees for each button; none before
    /// the first.
    game_buttons: Option<GameButtons>,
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
    /// Whether each game found is chosen.
    included: Vec<bool>,
    /// The focused drive or game found; -1 for the button.
    focus: i32,
    selected: i32,
    selected_bytes: f64,
    /// What games may still take on the console; negative while unknown.
    free_bytes: f64,
    fits: bool,
    /// The games of the import that copies or ended.
    games: i32,
    title: String,
    index: i32,
    copied_bytes: f64,
    total_bytes: f64,
    /// -1 until the rate is steady.
    remaining_seconds: i32,
    imported: i32,
    already: i32,
    failures: Arc<[NotImported]>,
    first_line: i32,
}

impl ImportView {
    fn of(shell: &Shell) -> Self {
        let import = shell.import();
        let copying = import.copying();
        let outcome = import.outcome();
        let found = import.found().cloned();
        let games = found.as_ref().map_or(0, |found| found.contents.games.len());
        let (selected, selected_bytes) = import.selection();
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
            included: (0..games).map(|game| import.is_included(game)).collect(),
            found,
            focus: optional_index(import.focused_drive().or(import.focused_game())),
            selected: index(selected),
            selected_bytes: bytes(selected_bytes),
            free_bytes: import.free().map_or(-1.0, bytes),
            fits: import.selection_fits(),
            games: index(
                copying
                    .map(|copying| copying.games().len())
                    .or(outcome.map(Outcome::games))
                    .unwrap_or_default(),
            ),
            title: copying
                .map(|copying| copying.title().to_owned())
                .unwrap_or_default(),
            index: index(copying.map_or(0, Copying::index)),
            copied_bytes: bytes(copied),
            total_bytes: bytes(total),
            remaining_seconds: shell
                .import_remaining()
                .map_or(-1, |seconds| i32::try_from(seconds).unwrap_or(i32::MAX)),
            imported: index(outcome.map_or(0, Outcome::imported)),
            already: index(outcome.map_or(0, Outcome::already_on_console)),
            failures: outcome.map_or_else(
                || Arc::from([]),
                |outcome| Arc::clone(outcome.not_imported()),
            ),
            first_line: index(outcome.map_or(0, Outcome::first_line)),
        }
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
    /// The profile that a page or a dialog is about.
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
struct ProfileView {
    /// The number of a default name; 0 for a name the player chose.
    number: i32,
    /// The name the player chose; empty for a default name.
    name: String,
    avatar: String,
}

impl ProfileView {
    fn of(profile: &Profile) -> Self {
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

    fn to_map(&self) -> QMap<QMapPair_QString_QVariant> {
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
    system: ffi::System,
    size: u64,
    added: i64,
    play_seconds: u64,
    last_played: Option<i64>,
}

impl TitleView {
    fn of(game: &Game, play: Play) -> Self {
        Self {
            system: system(game.system),
            size: game.size,
            added: unix_ms(game.added),
            play_seconds: play.play_time.as_secs(),
            last_played: play.last_played.map(unix_ms),
        }
    }
}

/// A notice as the view shows it; `subject` identifies it.
#[derive(Clone, PartialEq)]
struct NoticeView {
    kind: ffi::NoticeKind,
    class: ffi::NoticeClass,
    subject: i32,
    name: String,
    /// The games the notice counts, and the others it sets against them.
    count: i32,
    others: i32,
}

impl NoticeView {
    fn of(notice: &Notice, library: &Library) -> Self {
        let name = match (&notice.kind, notice.subject) {
            (NoticeKind::NowShowing(DisplayName::Display(name)), _) => name.clone(),
            (_, Subject::Game(game)) => library
                .get(game)
                .map(|game| game.title.clone())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let (count, others) = match notice.kind {
            NoticeKind::GamesToImport(games) => (games, 0),
            NoticeKind::RemovedDuringImport { imported, games } => (imported, games),
            NoticeKind::ImportFinished {
                imported,
                not_imported,
            } => (imported, not_imported),
            _ => (0, 0),
        };
        Self {
            kind: notice_kind(&notice.kind),
            class: match notice.kind.class() {
                Class::Failure => ffi::NoticeClass::FailureNotice,
                Class::Warning => ffi::NoticeClass::WarningNotice,
                Class::Info => ffi::NoticeClass::InfoNotice,
            },
            subject: match notice.subject {
                Subject::Game(game) => index(game),
                Subject::Console => -1,
                Subject::Displays => -2,
                Subject::Import => -3,
                Subject::Profiles => -4,
                Subject::Drive(DriveId(drive)) => {
                    i32::try_from(drive).map_or(i32::MIN, |drive| -4 - drive)
                }
            },
            name,
            count: index(count),
            others: index(others),
        }
    }
}

impl View {
    fn of(shell: &Shell) -> Self {
        let screen = *shell.screen();
        let (home_dialog, menu_dialog) = match screen {
            Screen::Home { dialog, .. }
            | Screen::Import { dialog }
            | Screen::Profiles { dialog } => (dialog, None),
            Screen::HomeMenu {
                over:
                    MenuOver::Home { dialog: under, .. }
                    | MenuOver::Import { dialog: under }
                    | MenuOver::Profiles { dialog: under },
                dialog,
            } => (under, dialog),
            Screen::HomeMenu {
                over: MenuOver::Game | MenuOver::Settings | MenuOver::Launching { .. },
                dialog,
            } => (None, dialog),
            Screen::Settings
            | Screen::Launching { .. }
            | Screen::Playing
            | Screen::ShuttingDown => (None, None),
        };
        let home = shell.home();
        let recent = shell.recent();
        let options = shell.options();
        let option_entries = shell.option_entries();
        let menu_entries = shell.menu_entries();
        let power_rows = shell.power_rows();
        let volume = shell.volume();
        let settings = shell.settings_screen();
        let settings_rows = shell.settings_rows();
        let preferences = shell.preferences();
        Self {
            screen: match screen {
                Screen::Home { .. } => ffi::Screen::Home,
                Screen::Settings => ffi::Screen::SettingsScreen,
                Screen::Import { .. } => ffi::Screen::ImportScreen,
                Screen::Profiles { .. } => ffi::Screen::ProfilesScreen,
                Screen::Launching { .. } => ffi::Screen::Launching,
                Screen::Playing => ffi::Screen::Playing,
                Screen::HomeMenu { .. } => ffi::Screen::HomeMenu,
                Screen::ShuttingDown => ffi::Screen::ShuttingDown,
            },
            language: shell.language(),
            library_open: home.view == HomeView::Library,
            menu_over_game: matches!(
                screen,
                Screen::HomeMenu {
                    over: MenuOver::Game,
                    ..
                }
            ),
            recent_games: recent.games().iter().copied().map(index).collect(),
            recent_focus: index(home.recent_focus),
            recent_slots: index(recent.elements()),
            library_tile: recent.library_tile(),
            library_games: index(shell.library().len()),
            library_focus: index(home.library_focus),
            suspended_game: optional_index(shell.suspended_game()),
            session_game: optional_index(shell.session_game()),
            save_error: save_error(shell.save_error()),
            spinner_game: optional_index(shell.spinner_game()),
            home_dialog: dialog_kind(home_dialog),
            home_dialog_focus: dialog_focus(home_dialog),
            menu_dialog: dialog_kind(menu_dialog),
            menu_dialog_focus: dialog_focus(menu_dialog),
            dialog_target: match home_dialog.map(|dialog| dialog.confirm) {
                Some(Confirm::Switch { to }) => index(to),
                _ => optional_index(shell.who_plays().map(|(game, _)| game)),
            },
            options_open: options.is_some(),
            details_open: options.is_some_and(|options| options.details),
            options_game: optional_index(options.map(|options| options.game)),
            option_focus: optional_index(options.and_then(|options| {
                option_entries
                    .iter()
                    .position(|&entry| entry == options.focus)
            })),
            option_entries: option_entries.into_iter().map(game_option).collect(),
            option_title: options.map(|options| options.game).and_then(|game| {
                let library = shell.library();
                Some(TitleView::of(library.get(game)?, library.play(game)))
            }),
            menu_focus: optional_index(
                shell
                    .menu_entry()
                    .and_then(|focused| menu_entries.iter().position(|&entry| entry == focused)),
            ),
            menu_entries: menu_entries.into_iter().map(menu_entry).collect(),
            request_pending: shell.request_pending(),
            power_focus: optional_index(
                shell
                    .power_menu()
                    .and_then(|focused| power_rows.iter().position(|&row| row == focused)),
            ),
            power_rows: power_rows.into_iter().map(power_row).collect(),
            volume: volume.map_or(-1, |volume| i32::from(volume.percent)),
            muted: volume.is_some_and(|volume| volume.muted),
            brightness: shell.brightness().map_or(-1, i32::from),
            session_seconds: seconds(shell.session_length()),
            played_seconds: seconds(shell.play_time()),
            screen_choice: display_mode(shell.screen_choice()),
            display_mode: display_mode(shell.display_mode()),
            notices: shell
                .notices()
                .iter()
                .map(|notice| NoticeView::of(notice, shell.library()))
                .collect(),
            players: shell
                .players()
                .iter()
                .map(|&player| i32::try_from(player).unwrap_or(i32::MAX))
                .collect(),
            system_focus: system_button(home.system_focus),
            settings_open: shell.settings_open(),
            import: ImportView::of(shell),
            profiles: ProfilesView::of(shell, home_dialog),
            settings_place: settings_place(settings.place()),
            settings_section: settings_section(settings.section()),
            settings_focus: optional_index(
                shell
                    .settings_row()
                    .and_then(|focused| settings_rows.iter().position(|&row| row == focused)),
            ),
            interface_size: interface_size(preferences.ui_scale),
            ui_scale: preferences.ui_scale.factor(),
            screen_off_minutes: minutes(preferences.screen_off.minutes()),
            sleep_minutes: minutes(preferences.sleep_after.minutes()),
            picture: picture(preferences.picture.picture),
            surround: surround(preferences.picture.surround),
            fill_screen: preferences.picture.fill_screen,
            buttons_in_games: button_layout(preferences.buttons_in_games),
            vibration: preferences.vibration,
            reduced_motion: preferences.reduced_motion,
            settings_rows: settings_rows.into_iter().map(settings_row).collect(),
            game_buttons: shell.game_buttons(),
        }
    }

    /// This view as it follows `before`: what a menu, an options panel, a
    /// dialog, a profile's page or the Import screen that closes shows stands
    /// until the next one opens, since it is still fading out.
    fn after(mut self, before: &Self) -> Self {
        if self.dialog_target < 0 {
            self.dialog_target = before.dialog_target;
        }
        self.profiles = self.profiles.after(&before.profiles);
        if self.screen != ffi::Screen::HomeMenu {
            self.menu_entries.clone_from(&before.menu_entries);
            self.menu_focus = before.menu_focus;
        }
        if !self.import.open {
            self.import = ImportView {
                open: false,
                ..before.import.clone()
            };
        }
        if !self.options_open {
            self.options_game = before.options_game;
            self.option_entries.clone_from(&before.option_entries);
            self.option_focus = before.option_focus;
            self.option_title.clone_from(&before.option_title);
        }
        self.game_buttons = self.game_buttons.or(before.game_buttons);
        self
    }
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

fn string_list<'a>(strings: impl Iterator<Item = &'a str>) -> QStringList {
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
fn known_labels(labels: ffi::ButtonLabels) -> ffi::ButtonLabels {
    match labels {
        ffi::ButtonLabels::Xbox | ffi::ButtonLabels::PlayStation | ffi::ButtonLabels::Nintendo => {
            labels
        }
        _ => ffi::ButtonLabels::Position,
    }
}

fn dialog_kind(dialog: Option<Dialog>) -> ffi::Dialog {
    match dialog.map(|dialog| dialog.confirm) {
        None => ffi::Dialog::NoDialog,
        Some(Confirm::Switch { .. }) => ffi::Dialog::SwitchDialog,
        Some(Confirm::Close) => ffi::Dialog::CloseDialog,
        Some(Confirm::StopImport) => ffi::Dialog::StopImportDialog,
        Some(Confirm::SwitchProfile { .. }) => ffi::Dialog::SwitchProfileDialog,
        Some(Confirm::RemoveProfile) => ffi::Dialog::RemoveProfileDialog,
    }
}

/// 0 for the safe button, 1 for the other.
fn dialog_focus(dialog: Option<Dialog>) -> i32 {
    match dialog.map(|dialog| dialog.focus) {
        Some(DialogButton::Confirm) => 1,
        None | Some(DialogButton::Cancel) => 0,
    }
}

fn menu_entry(entry: MenuEntry) -> ffi::MenuEntry {
    match entry {
        MenuEntry::Resume => ffi::MenuEntry::Resume,
        MenuEntry::Home => ffi::MenuEntry::ReturnHome,
        MenuEntry::CloseGame => ffi::MenuEntry::CloseGame,
        MenuEntry::Volume => ffi::MenuEntry::VolumeRow,
        MenuEntry::Screen => ffi::MenuEntry::ScreenRow,
        MenuEntry::Brightness => ffi::MenuEntry::BrightnessRow,
        MenuEntry::Sleep => ffi::MenuEntry::SleepEntry,
        MenuEntry::Power => ffi::MenuEntry::PowerEntry,
    }
}

fn game_option(entry: GameOption) -> ffi::GameOption {
    match entry {
        GameOption::Play => ffi::GameOption::PlayOption,
        GameOption::Details => ffi::GameOption::DetailsOption,
        GameOption::Close => ffi::GameOption::CloseOption,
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
        Some(SystemButton::Import) => ffi::SystemButton::ImportButton,
        Some(SystemButton::Settings) => ffi::SystemButton::SettingsButton,
    }
}

fn settings_place(place: Place) -> ffi::SettingsPlace {
    match place {
        Place::Sections => ffi::SettingsPlace::AtSections,
        Place::Rows => ffi::SettingsPlace::AtRows,
        Place::Page(Page::About) => ffi::SettingsPlace::AtAbout,
    }
}

fn settings_section(section: Section) -> ffi::SettingsSection {
    match section {
        Section::Display => ffi::SettingsSection::DisplaySection,
        Section::Controllers => ffi::SettingsSection::ControllersSection,
        Section::System => ffi::SettingsSection::SystemSection,
    }
}

fn settings_row(row: SettingsRow) -> ffi::SettingsRow {
    match row {
        SettingsRow::InterfaceSize => ffi::SettingsRow::InterfaceSizeRow,
        SettingsRow::ScreenOff => ffi::SettingsRow::ScreenOffRow,
        SettingsRow::SleepAfter => ffi::SettingsRow::SleepAfterRow,
        SettingsRow::Picture => ffi::SettingsRow::PictureRow,
        SettingsRow::Surround => ffi::SettingsRow::SurroundRow,
        SettingsRow::FillScreen => ffi::SettingsRow::FillScreenRow,
        SettingsRow::Screen => ffi::SettingsRow::DisplayModeRow,
        SettingsRow::ButtonsInGames => ffi::SettingsRow::ButtonsInGamesRow,
        SettingsRow::Vibration => ffi::SettingsRow::VibrationRow,
        SettingsRow::ReducedMotion => ffi::SettingsRow::ReducedMotionRow,
        SettingsRow::About => ffi::SettingsRow::AboutRow,
    }
}

/// A delay as the view takes it: 0 for never.
fn minutes(delay: Option<u8>) -> i32 {
    delay.map_or(0, i32::from)
}

fn ffi_light(light: Light) -> ffi::DisplayLight {
    match light {
        Light::Lit => ffi::DisplayLight::Lit,
        Light::Dimmed => ffi::DisplayLight::Dimmed,
        Light::Off => ffi::DisplayLight::Off,
    }
}

fn button_layout(layout: ButtonLayout) -> ffi::ButtonLayout {
    match layout {
        ButtonLayout::Original => ffi::ButtonLayout::OriginalLayout,
        ButtonLayout::Matching => ffi::ButtonLayout::MatchingLabels,
    }
}

fn button_labels(marks: ButtonMarks) -> ffi::ButtonLabels {
    match marks {
        ButtonMarks::Unknown => ffi::ButtonLabels::Position,
        ButtonMarks::Xbox => ffi::ButtonLabels::Xbox,
        ButtonMarks::PlayStation => ffi::ButtonLabels::PlayStation,
        ButtonMarks::Nintendo => ffi::ButtonLabels::Nintendo,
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

fn interface_size(scale: UiScale) -> ffi::InterfaceSize {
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
        NoticeKind::SleepFailed => ffi::NoticeKind::SleepFailed,
        NoticeKind::RestartFailed => ffi::NoticeKind::RestartFailed,
        NoticeKind::PowerOffFailed => ffi::NoticeKind::PowerOffFailed,
        NoticeKind::NowShowing(DisplayName::ThisScreen) => ffi::NoticeKind::NowOnThisScreen,
        NoticeKind::NowShowing(DisplayName::External) => ffi::NoticeKind::NowOnExternalScreen,
        NoticeKind::NowShowing(DisplayName::Display(_)) => ffi::NoticeKind::NowOnDisplay,
        NoticeKind::SwitchFailed => ffi::NoticeKind::SwitchFailed,
        NoticeKind::GamesToImport(_) => ffi::NoticeKind::GamesToImport,
        NoticeKind::NoGamesFound => ffi::NoticeKind::NoGamesFound,
        NoticeKind::DriveUnreadable => ffi::NoticeKind::DriveUnreadable,
        NoticeKind::DriveRemoved => ffi::NoticeKind::DriveRemoved,
        NoticeKind::RemovedDuringImport { .. } => ffi::NoticeKind::RemovedDuringImport,
        NoticeKind::ImportFinished { .. } => ffi::NoticeKind::ImportFinished,
        NoticeKind::NotEnoughSpace => ffi::NoticeKind::NotEnoughSpace,
        NoticeKind::NothingSelected => ffi::NoticeKind::NothingSelected,
        NoticeKind::WaitForImport => ffi::NoticeKind::WaitForImport,
        NoticeKind::ProfileNotAdded => ffi::NoticeKind::ProfileNotAdded,
        NoticeKind::ProfileNotChanged => ffi::NoticeKind::ProfileNotChanged,
        NoticeKind::ProfileNotRemoved => ffi::NoticeKind::ProfileNotRemoved,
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
    }
}

fn import_failure(reason: Reason) -> ffi::ImportFailure {
    match reason {
        Reason::Damaged => ffi::ImportFailure::DamagedFile,
        Reason::NeedsNewerHearth => ffi::ImportFailure::NeedsNewerHearth,
        Reason::NotRecognised => ffi::ImportFailure::NotRecognised,
        Reason::Unreadable => ffi::ImportFailure::UnreadableFile,
        Reason::NotEnoughSpace => ffi::ImportFailure::NoSpace,
        Reason::NotCopied => ffi::ImportFailure::NotCopied,
    }
}

/// A number of bytes as QML's `real`, exact for any storage.
fn bytes(value: u64) -> f64 {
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

/// A count or position as Qt's `int`; libraries never come near the limit.
fn index(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

fn optional_index(value: Option<usize>) -> i32 {
    value.map_or(-1, index)
}

#[cfg(test)]
mod tests {
    use hearth_games::{Exit, InvalidGameId};
    use std::collections::HashMap;

    use super::*;
    use crate::library::tests::{game, library, played};
    use crate::profiles::tests::{players, profile};
    use crate::profiles::{Player, Report as ProfileReport};
    use crate::settings::{Settings, UiScale};
    use crate::state::Action;

    const UNIT: &str = "hearth-game-1.service";

    fn press(shell: &mut Shell, action: Action) {
        shell.handle(0, Input::Pressed(action));
        shell.handle(0, Input::Released(action));
    }

    #[test]
    fn the_view_follows_settings() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(3)?, players(1), Settings::default());
        shell.handle(0, Input::Recovered(None));
        press(&mut shell, Action::Down);
        assert!(View::of(&shell).system_focus == ffi::SystemButton::ImportButton);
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
                    ffi::SettingsRow::ScreenOffRow,
                    ffi::SettingsRow::PictureRow,
                    ffi::SettingsRow::SurroundRow,
                    ffi::SettingsRow::FillScreenRow,
                ]
        );
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Left);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Left);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Right);
        press(&mut shell, Action::Guide);
        let menu = View::of(&shell);
        assert!(menu.screen == ffi::Screen::HomeMenu && menu.settings_open);
        assert!(menu.settings_place == ffi::SettingsPlace::AtRows);
        assert_eq!(menu.settings_focus, 2);
        assert!(menu.interface_size == ffi::InterfaceSize::LargerSize);
        assert_eq!(menu.ui_scale, UiScale::Larger.factor());
        assert_eq!((menu.screen_off_minutes, menu.sleep_minutes), (2, 30));
        assert!(menu.picture == ffi::Picture::SoftPicture);
        Ok(())
    }

    #[test]
    fn an_imported_game_counts_at_once() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(12)?, players(1), Settings::default());
        shell.handle(0, Input::Recovered(None));
        let before = View::of(&shell);
        assert_eq!((before.library_games, before.library_tile), (12, false));

        shell.handle(0, Input::Import(Report::Imported(game(12)?)));
        let after = View::of(&shell);
        assert_eq!((after.library_games, after.library_tile), (13, true));
        Ok(())
    }

    #[test]
    fn the_view_follows_the_state() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(20)?, players(1), Settings::default());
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
        press(&mut shell, Action::Guide);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Accept);
        let menu = View::of(&shell);
        assert!(menu.screen == ffi::Screen::HomeMenu);
        assert!(menu.menu_dialog == ffi::Dialog::CloseDialog);
        assert!(menu.home_dialog == ffi::Dialog::NoDialog);
        assert!(
            menu.menu_entries
                == [
                    ffi::MenuEntry::Resume,
                    ffi::MenuEntry::ReturnHome,
                    ffi::MenuEntry::CloseGame,
                    ffi::MenuEntry::VolumeRow,
                    ffi::MenuEntry::PowerEntry,
                ]
        );
        assert_eq!((menu.menu_focus, menu.session_game), (2, 6));
        assert_eq!(menu.recent_games[..2], [6, 0]);

        shell.handle(0, Input::GameExited(Exit::GpuFailed));
        let ended = View::of(&shell);
        assert!(ended.screen == ffi::Screen::HomeMenu);
        assert!(ended.menu_dialog == ffi::Dialog::NoDialog);
        assert!(
            ended.notices
                == [NoticeView {
                    kind: ffi::NoticeKind::DisplayFailed,
                    class: ffi::NoticeClass::FailureNotice,
                    subject: 6,
                    name: "0006".into(),
                    count: 0,
                    others: 0,
                }]
        );
        Ok(())
    }

    #[test]
    fn the_menu_over_home_keeps_the_dialog_under_it() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(3)?, players(1), Settings::default());
        shell.handle(0, Input::Recovered(None));
        shell.handle(0, Input::LibraryColumns(6));
        press(&mut shell, Action::Right);
        let home = View::of(&shell);
        assert_eq!(home.recent_slots, 12);
        assert!(!home.library_tile);
        press(&mut shell, Action::Guide);
        let menu = View::of(&shell);
        assert!(menu.screen == ffi::Screen::HomeMenu);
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
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Accept);
        shell.handle(0, Input::Foreground(None));
        press(&mut shell, Action::Guide);
        assert!(
            View::of(&shell).menu_entries[..2]
                == [ffi::MenuEntry::Resume, ffi::MenuEntry::CloseGame],
            "no Home entry over the recent row"
        );
        press(&mut shell, Action::Back);

        press(&mut shell, Action::Right);
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Right);
        press(&mut shell, Action::Guide);
        let menu = View::of(&shell);
        assert!(menu.home_dialog == ffi::Dialog::SwitchDialog);
        assert_eq!((menu.home_dialog_focus, menu.dialog_target), (1, 1));
        assert!(menu.menu_dialog == ffi::Dialog::NoDialog);
        assert!(menu.menu_entries[..2] == [ffi::MenuEntry::Resume, ffi::MenuEntry::CloseGame]);
        assert_eq!(menu.menu_focus, 0);
        Ok(())
    }

    fn as_shown(shell: &Shell, before: &View) -> View {
        View::of(shell).after(before)
    }

    #[test]
    fn the_view_follows_profiles_and_keeps_what_fades_out() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(3)?, players(3), Settings::default());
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
        shell.handle(2_000, Input::Tick);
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
        let mut shell = Shell::new(library(3)?, players(2), Settings::default());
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
        let mut shell = Shell::new(library(3)?, players(2), Settings::default());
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
        press(&mut shell, Action::Down);
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Right);
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Right);
        let asks = View::of(&shell);
        assert!(asks.screen == ffi::Screen::Home);
        assert_eq!((asks.dialog_target, asks.profiles.who_plays_focus), (1, 1));

        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Guide);
        let menu = as_shown(&shell, &asks);
        assert!(menu.home_dialog == ffi::Dialog::SwitchDialog);
        assert_eq!((menu.dialog_target, menu.profiles.who_plays_focus), (1, 1));
        assert_eq!(menu.session_game, 0);

        press(&mut shell, Action::Guide);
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
        let mut shell = Shell::new(library(20)?, players(1), Settings::default());
        shell.handle(0, Input::Recovered(None));
        shell.handle(0, Input::LibraryColumns(6));
        for _ in 0..12 {
            press(&mut shell, Action::Right);
        }
        press(&mut shell, Action::Accept);
        press(&mut shell, Action::Guide);
        let menu = View::of(&shell);
        assert!(menu.menu_entries[0] == ffi::MenuEntry::ReturnHome);
        press(&mut shell, Action::Accept);
        let closed = View::of(&shell).after(&menu);
        assert!(closed.screen == ffi::Screen::Home);
        assert!(closed.menu_entries == menu.menu_entries);
        assert_eq!(closed.menu_focus, 0);

        press(&mut shell, Action::Guide);
        let reopened = View::of(&shell).after(&closed);
        assert_eq!((reopened.menu_entries.len(), reopened.menu_focus), (2, 0));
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
        assert!(known_labels(ffi::ButtonLabels::Nintendo) == ffi::ButtonLabels::Nintendo);
        assert!(known_labels(ffi::ButtonLabels { repr: 4 }) == ffi::ButtonLabels::Position);
    }
}
