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

use std::pin::Pin;
use std::time::{Duration, SystemTime};

use async_channel::Sender;
use cxx::UniquePtr;
use cxx_qt::CxxQtType;
use cxx_qt_lib::{
    ItemDataRole, QByteArray, QHash, QHashPair_i32_QByteArray, QList, QMap,
    QMapPair_QString_QVariant, QString, QUrl, QVariant,
};
use hearth_games::{
    ButtonLayout, ButtonMarks, Picture, Position, SaveError, SeenButtons, Surround, SystemId,
};
use hearth_library::Game;
use tracing::{debug, error, info};

use crate::about::About;
use crate::audio::VolumeSender;
use crate::backlight::BrightnessCommand;
use crate::input::{self, DisplayInfo, GameButton, Key, ShellAction, SystemKey};
use crate::language::Language;
use crate::library::{Library, key_hue};
use crate::logind::PowerCommand;
use crate::settings::UiScale;
use crate::state::text_entry::{self, Phase};
use crate::state::{
    self, Class, Configuration, Confirm, ControllerEvent, Dialog, DialogButton, Display,
    DisplayEvent, DisplayName, Effect, GameButtons, GameOption, HomeView, Identity, Input, Light,
    LightChange, MenuEntry, MenuOver, Milestone, Mode, Notice, NoticeKind, Page, Place,
    PowerRequest, Screen, Section, SettingsRow, Shell, Subject, SystemButton,
};
use crate::supervisor::Command;
use crate::text_view::{self, TextEntryView};

pub use crate::bridge::controller::ShellController;
use crate::bridge::controller::ffi;

/// Roles of the title list model, from `Qt::UserRole`.
const ROLES: [&str; 5] = ["name", "hue", "cover", "playSeconds", "lastPlayed"];

/// What runs the effects outside the interface.
pub struct Services {
    /// Games, the inhibitor and the settings.
    pub supervisor: Sender<Command>,
    pub power: Sender<PowerCommand>,
    pub volume: VolumeSender,
    pub brightness: Sender<BrightnessCommand>,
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
    pub fn create(shell: Shell, services: Services) -> UniquePtr<Self> {
        ffi::new_shell_controller(ffi::ShellSetup {
            state: Box::new(ShellControllerRust {
                view: View::of(&shell),
                shell,
                services,
                button_labels: ffi::ButtonLabels::Position,
                about: About::read(),
                text_entry: TextEntryView::create(),
            }),
        })
    }

    /// Feeds one input, at `now_ms`, to the state machine, publishes what
    /// changed and runs the effects in order.
    pub fn handle(mut self: Pin<&mut Self>, now_ms: u64, input: Input) {
        let effects = self.as_mut().rust_mut().shell.handle(now_ms, input);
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
        let changes: [(bool, Notify); 54] = [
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
                Some(title) => Command::Start(title.clone()),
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
            Effect::MapMenu => return self.menu_requested(true),
            Effect::UnmapMenu => return self.menu_requested(false),
            Effect::MapNotices => return self.notices_requested(true),
            Effect::UnmapNotices => return self.notices_requested(false),
            Effect::TitleChanged { game } => return self.title_changed(index(game)),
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

    fn ask_backlight(&self, command: BrightnessCommand) {
        if self.services.brightness.try_send(command).is_err() {
            error!(?command, "nothing follows the brightness any more");
        }
    }

    /// Every role of the title at `row` may have changed.
    fn title_changed(self: Pin<&mut Self>, row: i32) {
        let title = self.index(row, 0, &ffi::QModelIndex::default());
        self.data_changed(&title, &title, &QList::default());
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

    pub(crate) fn title_name(&self, row: i32) -> QString {
        self.title(row)
            .map(|title| QString::from(title.title.as_str()))
            .unwrap_or_default()
    }

    pub(crate) fn title_hue(&self, row: i32) -> i32 {
        self.title(row)
            .map(|title| i32::from(key_hue(&title.id)))
            .unwrap_or_default()
    }

    pub(crate) fn title_cover(&self, row: i32) -> QUrl {
        self.title(row).map(cover_url).unwrap_or_default()
    }

    fn title(&self, row: i32) -> Option<&Game> {
        usize::try_from(row)
            .ok()
            .and_then(|row| self.shell.library().get(row))
    }

    pub(crate) fn set_library_columns(self: Pin<&mut Self>, columns: i32) {
        let columns = usize::try_from(columns).unwrap_or_default();
        self.handle_now(Input::LibraryColumns(columns));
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
            notice.insert(QString::from("failure"), QVariant::from(&shown.failure));
            notice.insert(QString::from("subject"), QVariant::from(&shown.subject));
            notice.insert(
                QString::from("name"),
                QVariant::from(&QString::from(shown.name.as_str())),
            );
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
        let Some(title) = self.title(model_index.row()) else {
            return QVariant::default();
        };
        match role - ItemDataRole::UserRole.repr {
            0 => QVariant::from(&QString::from(title.title.as_str())),
            1 => QVariant::from(&i32::from(key_hue(&title.id))),
            2 => QVariant::from(&cover_url(title)),
            3 => QVariant::from(&title.play_time.as_secs()),
            4 => title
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
    fn of(game: &Game) -> Self {
        Self {
            system: system(game.system),
            size: game.size,
            added: unix_ms(game.added),
            play_seconds: game.play_time.as_secs(),
            last_played: game.last_played.map(unix_ms),
        }
    }
}

/// A notice as the view shows it; `subject` identifies it.
#[derive(Clone, PartialEq)]
struct NoticeView {
    kind: ffi::NoticeKind,
    failure: bool,
    subject: i32,
    name: String,
}

impl NoticeView {
    fn of(notice: &Notice, library: &Library) -> Self {
        let name = match (&notice.kind, notice.subject) {
            (NoticeKind::NowShowing(DisplayName::Display(name)), _) => name.clone(),
            (_, Subject::Game(game)) => library
                .get(game)
                .map(|game| game.title.clone())
                .unwrap_or_default(),
            (_, Subject::Console | Subject::Displays) => String::new(),
        };
        Self {
            kind: notice_kind(&notice.kind),
            failure: notice.kind.class() == Class::Failure,
            subject: match notice.subject {
                Subject::Game(game) => index(game),
                Subject::Console => -1,
                Subject::Displays => -2,
            },
            name,
        }
    }
}

impl View {
    fn of(shell: &Shell) -> Self {
        let screen = *shell.screen();
        let (home_dialog, menu_dialog) = match screen {
            Screen::Home { dialog, .. } => (dialog, None),
            Screen::HomeMenu {
                over: MenuOver::Home { dialog: under, .. },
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
                None | Some(Confirm::Close) => -1,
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
            option_title: options
                .and_then(|options| shell.library().get(options.game))
                .map(TitleView::of),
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

    /// This view as it follows `before`: what a menu or an options panel
    /// that closes shows stands until the next one opens, since it is still
    /// fading out.
    fn after(mut self, before: &Self) -> Self {
        if self.screen != ffi::Screen::HomeMenu {
            self.menu_entries.clone_from(&before.menu_entries);
            self.menu_focus = before.menu_focus;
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
    }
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

    use super::*;
    use crate::library::tests::library;
    use crate::settings::{Settings, UiScale};
    use crate::state::Action;

    const UNIT: &str = "hearth-game-1.service";

    fn press(shell: &mut Shell, action: Action) {
        shell.handle(0, Input::Pressed(action));
        shell.handle(0, Input::Released(action));
    }

    #[test]
    fn the_view_follows_settings() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(3)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        press(&mut shell, Action::Down);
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
    fn the_view_follows_the_state() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(20)?, Settings::default());
        shell.handle(0, Input::Recovered(None));
        shell.handle(0, Input::LibraryColumns(6));
        let home = View::of(&shell);
        assert!(home.screen == ffi::Screen::Home);
        assert!(!home.library_open);
        assert_eq!(home.recent_games, (0..12).collect::<Vec<_>>());
        assert_eq!((home.recent_slots, home.library_tile), (13, true));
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
                    failure: true,
                    subject: 6,
                    name: "0006".into(),
                }]
        );
        Ok(())
    }

    #[test]
    fn the_menu_over_home_keeps_the_dialog_under_it() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(3)?, Settings::default());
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

    #[test]
    fn the_entries_of_a_menu_stand_while_it_fades_out() -> Result<(), InvalidGameId> {
        let mut shell = Shell::new(library(20)?, Settings::default());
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
