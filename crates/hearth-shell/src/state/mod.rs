//! The shell's application state, without rendering or I/O.
//!
//! [`Shell::handle`] takes one [`Input`] (a controller action, a system
//! key, a compositor event, a game lifecycle report or the passage of time)
//! at a given time, and returns the [`Effect`]s the main loop must run, in
//! order. The view renders the screen and the focus; it never decides
//! anything itself. `docs/design/experience.md` ("States and transitions")
//! is the specification.
//!
//! Game effects run one after the other on the game supervisor; display
//! effects run at once on the compositor connection. Effects that the
//! design orders after a foreground change (resuming a game once it shows,
//! unmapping the HOME menu and stopping a game once home shows) wait for the
//! compositor's `foreground` event naming the requested foreground.

mod home;
mod notices;
#[cfg(test)]
mod tests;

use std::collections::HashSet;

use hearth_games::Exit;

use crate::library::Library;

pub use home::{Home, HomeRow, HomeView, RECENT_GAMES, SYSTEM_BUTTONS, SystemButton};
pub use notices::{MAX_NOTICES, NOTICE_MS, Notice, NoticeKind, Notices};

/// A launch shows its spinner, and can be cancelled, after this long.
pub const SPINNER_AFTER_MS: u64 = 1000;
/// logind powers off on a power key press held this long
/// (`HandlePowerKeyLongPress`); a shorter press puts the console to sleep.
pub const POWER_LONG_PRESS_MS: u64 = 5000;

/// A held direction repeats after `REPEAT_DELAY_MS`, then every
/// `REPEAT_INTERVAL_MS`, and every `REPEAT_FAST_INTERVAL_MS` once held for
/// `REPEAT_FAST_AFTER_MS`.
pub const REPEAT_DELAY_MS: u64 = 400;
pub const REPEAT_INTERVAL_MS: u64 = 80;
pub const REPEAT_FAST_AFTER_MS: u64 = 1000;
pub const REPEAT_FAST_INTERVAL_MS: u64 = 40;

/// Controller actions the shell reacts to, from `hearth_shell_v1.action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Accept,
    Back,
    Up,
    Down,
    Left,
    Right,
    /// HOME: acts on release.
    Guide,
    /// The device's quick button: HOME, acting on press.
    Quick,
}

impl Action {
    fn direction(self) -> Option<Direction> {
        match self {
            Self::Up => Some(Direction::Up),
            Self::Down => Some(Direction::Down),
            Self::Left => Some(Direction::Left),
            Self::Right => Some(Direction::Right),
            Self::Accept | Self::Back | Self::Guide | Self::Quick => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// Something that happened, in the order it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Pressed(Action),
    Released(Action),
    /// `hearth_shell_v1.system_key` for the power key.
    PowerKey {
        pressed: bool,
    },
    /// The time given to [`Shell::handle`] has come; drives key repeat,
    /// the launch spinner and notice expiry.
    Tick,
    /// The number of columns the view gives the library grid.
    LibraryColumns(usize),
    /// `hearth_shell_v1.foreground`; `None` is home.
    Foreground(Option<String>),
    /// `hearth_shell_v1.game_mapped`.
    GameMapped(String),
    /// `hearth_shell_v1.game_gone`.
    GameGone(String),
    /// On startup, once: the game that survived a shell restart, if any.
    /// Arrives before or after the first `Foreground`; until it does, no
    /// game effect is issued.
    Recovered(Option<RecoveredGame>),
    /// The library's record of a game after a session of it ended; arrives
    /// before the end is reported.
    Played(hearth_library::Game),
    /// A `StartGame` succeeded: the unit runs and its control socket is
    /// connected.
    GameStarted {
        instance: String,
    },
    /// A `StartGame` failed; the exit status when the unit ran.
    GameStartFailed(Option<Exit>),
    /// A `PauseGame` or `ResumeGame` failed: the game's state is unknown.
    GameEffectFailed,
    /// A `StopGame` failed: the unit may still be alive.
    GameStopFailed,
    /// The game ended, by itself or after `StopGame`.
    GameExited(Exit),
    /// The supervisor can no longer watch the game unit.
    GameLost,
}

/// Work for the main loop, in the order returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    StartGame {
        game: usize,
    },
    /// `Pause()`, then `FreezeUnit`.
    PauseGame,
    /// Thaw, then `Resume()`.
    ResumeGame,
    StopGame,
    /// The open game came to the front for the first time: its session
    /// counts as play, recorded in the library when it ends.
    GameShown,
    /// logind `Suspend`, after the game effects issued before it.
    Suspend,
    ShowHome,
    ShowGame {
        instance: String,
    },
    /// Maps the HOME menu, an `overlay` toplevel.
    MapMenu,
    /// The HOME menu leaves once its panel has slid out.
    UnmapMenu,
    /// Focus cannot move this way: the focused element nudges.
    Boundary(Direction),
}

impl Effect {
    fn concerns_the_game(&self) -> bool {
        matches!(self, Self::PauseGame | Self::ResumeGame | Self::StopGame)
    }
}

/// An entry of the HOME menu. Each one shows only where it applies
/// ([`Shell::menu_entries`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEntry {
    Resume,
    Home,
    CloseGame,
}

/// What a confirm dialog asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirm {
    /// Close the suspended game to play `to`; over home.
    Switch { to: usize },
    /// Close the open game; over the HOME menu.
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogButton {
    /// The safe choice, focused when the dialog opens.
    Cancel,
    Confirm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dialog {
    pub confirm: Confirm,
    pub focus: DialogButton,
}

impl Dialog {
    fn new(confirm: Confirm) -> Self {
        Self {
            confirm,
            focus: DialogButton::Cancel,
        }
    }
}

/// The one current-screen type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Home in front, with a confirm dialog over it or not.
    Home { dialog: Option<Dialog> },
    /// From the chosen game to its first frame.
    Launching {
        game: usize,
        /// When the spinner shows and B or HOME may cancel.
        spinner_at: u64,
        spinner: bool,
        /// HOME was pressed before the spinner: the HOME menu opens as
        /// soon as the game shows.
        home_pressed: bool,
    },
    /// The game, nothing else.
    Playing,
    /// The HOME menu over `over`, with the close dialog over it or not.
    HomeMenu {
        over: MenuOver,
        dialog: Option<Dialog>,
    },
}

/// What the HOME menu opened over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuOver {
    /// The game in front, paused while the menu shows.
    Game,
    /// Home, with the dialog it showed, which the menu gives back when it
    /// closes.
    Home { dialog: Option<Dialog> },
}

impl Screen {
    const HOME: Self = Self::Home { dialog: None };
    const MENU_OVER_GAME: Self = Self::HomeMenu {
        over: MenuOver::Game,
        dialog: None,
    };

    /// Whether the shell receives controller actions other than HOME on
    /// this screen.
    fn takes_input(&self) -> bool {
        matches!(self, Self::Home { .. } | Self::HomeMenu { .. })
    }

    fn dialog_mut(&mut self) -> Option<&mut Dialog> {
        match self {
            Self::Home { dialog } | Self::HomeMenu { dialog, .. } => dialog.as_mut(),
            Self::Launching { .. } | Self::Playing => None,
        }
    }

    /// Whether the game is in front, or under the HOME menu.
    fn shows_the_game(&self) -> bool {
        matches!(
            self,
            Self::Playing
                | Self::HomeMenu {
                    over: MenuOver::Game,
                    ..
                }
        )
    }
}

/// What follows a requested stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterStop {
    Home,
    Start(usize),
}

/// The game unit the shell supervises; at most one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Session {
    game: usize,
    /// The unit's name, also its Wayland instance id; known once started.
    instance: Option<String>,
    /// Set when a stop is requested; the game then ends without a notice.
    stopping: Option<AfterStop>,
    /// Whether the game has come to the front once; it then leads the
    /// recent row.
    shown: bool,
}

impl Session {
    fn new(game: usize, instance: Option<String>) -> Self {
        Self {
            game,
            instance,
            stopping: None,
            shown: false,
        }
    }
}

/// Effects to run once the compositor reports a foreground.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wait {
    /// `None` is home.
    foreground: Option<String>,
    effects: Vec<Effect>,
}

/// A game that survived a shell restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveredGame {
    pub game: usize,
    pub instance: String,
    /// Whether its unit is frozen or its engine paused.
    pub paused: bool,
}

/// A held direction and when it repeats next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Held {
    direction: Direction,
    pressed_ms: u64,
    next_ms: u64,
}

impl Held {
    fn interval_at(&self, time_ms: u64) -> u64 {
        if time_ms.saturating_sub(self.pressed_ms) >= REPEAT_FAST_AFTER_MS {
            REPEAT_FAST_INTERVAL_MS
        } else {
            REPEAT_INTERVAL_MS
        }
    }
}

#[derive(Debug, Clone)]
pub struct Shell {
    library: Library,
    home: Home,
    screen: Screen,
    /// The HOME menu's focused entry, kept while the menu leaves.
    menu_entry: MenuEntry,
    /// The game whose launch view home shows, until home shows again.
    launch_view: Option<usize>,
    session: Option<Session>,
    /// Instance ids of the games that have mapped a toplevel.
    mapped: HashSet<String>,
    /// The last `Foreground`, once one has arrived.
    foreground: Option<Option<String>>,
    /// Until `Recovered` arrives, games cannot be started.
    recovering: bool,
    /// A recovered game, until the first `Foreground` is known.
    recovered: Option<RecoveredGame>,
    wait: Option<Wait>,
    /// Whether the effects issued so far leave the HOME menu mapped.
    menu_mapped: bool,
    notices: Notices,
    held: Option<Held>,
    /// HOME acts on a release that follows its press.
    guide_pressed: bool,
    power_pressed_ms: Option<u64>,
    now_ms: u64,
}

impl Shell {
    pub fn new(library: Library) -> Self {
        Self {
            library,
            home: Home::default(),
            screen: Screen::HOME,
            menu_entry: MenuEntry::Resume,
            launch_view: None,
            session: None,
            mapped: HashSet::new(),
            foreground: None,
            recovering: true,
            recovered: None,
            wait: None,
            menu_mapped: false,
            notices: Notices::default(),
            held: None,
            guide_pressed: false,
            power_pressed_ms: None,
            now_ms: 0,
        }
    }

    pub fn library(&self) -> &Library {
        &self.library
    }

    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    pub fn home(&self) -> &Home {
        &self.home
    }

    /// The games of the recent row, in order: the open game once it has
    /// shown, then the others by last play; the Library tile follows.
    pub fn recent(&self) -> Vec<usize> {
        let open = self
            .session
            .as_ref()
            .filter(|session| session.shown)
            .map(|session| session.game);
        open.into_iter()
            .chain(
                self.library
                    .by_last_play()
                    .into_iter()
                    .filter(|&game| Some(game) != open),
            )
            .take(RECENT_GAMES)
            .collect()
    }

    /// The entries the HOME menu shows: a game's entries while one is open,
    /// Home only where home's recent row is not on screen already.
    pub fn menu_entries(&self) -> Vec<MenuEntry> {
        if self.suspended_game().is_none() {
            return Vec::new();
        }
        let recent_on_screen = matches!(
            self.screen,
            Screen::HomeMenu {
                over: MenuOver::Home { .. },
                ..
            }
        ) && self.home.view == HomeView::Recent;
        let mut entries = vec![MenuEntry::Resume];
        if !recent_on_screen {
            entries.push(MenuEntry::Home);
        }
        entries.push(MenuEntry::CloseGame);
        entries
    }

    /// The focused entry of the HOME menu, if it shows.
    pub fn menu_entry(&self) -> Option<MenuEntry> {
        Some(self.menu_entry).filter(|entry| self.menu_entries().contains(entry))
    }

    /// The game whose launch view home shows.
    pub fn launch_view(&self) -> Option<usize> {
        self.launch_view
    }

    /// The game whose unit is alive, whatever it is doing.
    pub fn session_game(&self) -> Option<usize> {
        self.session.as_ref().map(|session| session.game)
    }

    /// The game that runs or is paused and is not being closed: the one A
    /// resumes.
    pub fn suspended_game(&self) -> Option<usize> {
        self.session
            .as_ref()
            .filter(|session| session.instance.is_some() && session.stopping.is_none())
            .map(|session| session.game)
    }

    pub fn notices(&self) -> &[Notice] {
        self.notices.as_slice()
    }

    /// When the main loop must send the next `Tick`, if ever.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let spinner = match self.screen {
            Screen::Launching {
                spinner_at,
                spinner: false,
                ..
            } => Some(spinner_at),
            _ => None,
        };
        [
            self.held.map(|held| held.next_ms),
            spinner,
            self.notices.next_expiry_ms(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub fn handle(&mut self, now_ms: u64, input: Input) -> Vec<Effect> {
        self.now_ms = now_ms;
        let effects = self.dispatch(input);
        for effect in &effects {
            match effect {
                Effect::MapMenu => self.menu_mapped = true,
                Effect::UnmapMenu => self.menu_mapped = false,
                _ => {}
            }
        }
        // A key held when the shell's window loses keyboard focus is never
        // released to it.
        if !self.screen.takes_input() {
            self.held = None;
        }
        self.home.clamp(self.recent().len(), self.library.len());
        effects
    }

    fn dispatch(&mut self, input: Input) -> Vec<Effect> {
        match input {
            Input::Pressed(action) => self.pressed(action),
            Input::Released(action) => self.released(action),
            Input::PowerKey { pressed } => self.power_key(pressed),
            Input::Tick => self.tick(),
            Input::LibraryColumns(columns) => {
                self.home.columns = columns.max(1);
                Vec::new()
            }
            Input::Foreground(foreground) => self.foreground_changed(foreground),
            Input::GameMapped(instance) => self.game_mapped(instance),
            Input::GameGone(instance) => {
                self.mapped.remove(&instance);
                Vec::new()
            }
            Input::Recovered(recovered) => {
                self.recovering = false;
                self.recovered = recovered;
                self.adopt()
            }
            Input::Played(game) => {
                self.library.update(game);
                Vec::new()
            }
            Input::GameStarted { instance } => self.started(instance),
            Input::GameStartFailed(exit) => self.start_failed(exit),
            Input::GameEffectFailed => self.control_failed(),
            Input::GameStopFailed => self.stop_failed(),
            Input::GameExited(exit) => self.ended(Some(exit)),
            Input::GameLost => self.ended(None),
        }
    }

    fn pressed(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Guide => {
                self.guide_pressed = true;
                return Vec::new();
            }
            Action::Quick => return self.act(Action::Guide, false),
            _ => {}
        }
        if let Some(direction) = action.direction() {
            self.held = Some(Held {
                direction,
                pressed_ms: self.now_ms,
                next_ms: self.now_ms + REPEAT_DELAY_MS,
            });
        }
        self.act(action, false)
    }

    fn released(&mut self, action: Action) -> Vec<Effect> {
        if action == Action::Guide {
            return if std::mem::take(&mut self.guide_pressed) {
                self.act(Action::Guide, false)
            } else {
                Vec::new()
            };
        }
        if self
            .held
            .is_some_and(|held| Some(held.direction) == action.direction())
        {
            self.held = None;
        }
        Vec::new()
    }

    fn power_key(&mut self, pressed: bool) -> Vec<Effect> {
        if pressed {
            self.power_pressed_ms = Some(self.now_ms);
            return Vec::new();
        }
        match self.power_pressed_ms.take() {
            Some(since) if self.now_ms.saturating_sub(since) < POWER_LONG_PRESS_MS => self.sleep(),
            _ => Vec::new(),
        }
    }

    /// A game is paused under the HOME menu before the console sleeps, and
    /// the menu greets the player on waking.
    fn sleep(&mut self) -> Vec<Effect> {
        let mut effects = if self.screen == Screen::Playing {
            self.pause_to_menu()
        } else {
            Vec::new()
        };
        effects.push(Effect::Suspend);
        effects
    }

    fn tick(&mut self) -> Vec<Effect> {
        self.notices.expire(self.now_ms);
        if let Screen::Launching {
            spinner_at,
            spinner,
            ..
        } = &mut self.screen
            && self.now_ms >= *spinner_at
        {
            *spinner = true;
        }
        self.repeat()
    }

    /// Repeats a held direction at most once per tick: after a stall, the
    /// focus does not jump by the missed repeats.
    fn repeat(&mut self) -> Vec<Effect> {
        let Some(held) = self.held.filter(|held| held.next_ms <= self.now_ms) else {
            return Vec::new();
        };
        self.held = Some(Held {
            next_ms: self.now_ms + held.interval_at(self.now_ms),
            ..held
        });
        let action = match held.direction {
            Direction::Up => Action::Up,
            Direction::Down => Action::Down,
            Direction::Left => Action::Left,
            Direction::Right => Action::Right,
        };
        self.act(action, true)
    }

    /// Acts on a press, or on a repeat of a held direction. `quick` comes
    /// as `Guide`.
    fn act(&mut self, action: Action, repeat: bool) -> Vec<Effect> {
        if self.screen.dialog_mut().is_some() {
            return self.act_dialog(action, repeat);
        }
        match self.screen {
            Screen::Home { .. } if action == Action::Guide => self.open_menu_over_home(),
            Screen::Home { .. } => self.act_home(action, repeat),
            Screen::Launching { .. } => self.act_launching(action),
            Screen::Playing if action == Action::Guide => self.pause_to_menu(),
            Screen::Playing => Vec::new(),
            Screen::HomeMenu { over, .. } => self.act_menu(over, action, repeat),
        }
    }

    /// The edge feedback for a move that cannot happen; a held direction
    /// stops at the edge without repeating it.
    fn boundary(direction: Direction, repeat: bool) -> Vec<Effect> {
        if repeat {
            Vec::new()
        } else {
            vec![Effect::Boundary(direction)]
        }
    }

    fn act_home(&mut self, action: Action, repeat: bool) -> Vec<Effect> {
        if let Some(direction) = action.direction() {
            let moved = match self.home.view {
                HomeView::Recent => self.home.move_recent(direction, self.recent().len()),
                HomeView::Library => self.home.move_library(direction, self.library.len()),
            };
            return if moved {
                Vec::new()
            } else {
                Self::boundary(direction, repeat)
            };
        }
        match (self.home.view, self.home.row, action) {
            (HomeView::Recent, HomeRow::Games, Action::Accept) => {
                match self.recent().get(self.home.recent_focus).copied() {
                    Some(game) => self.activate(game),
                    None => {
                        self.home.view = HomeView::Library;
                        Vec::new()
                    }
                }
            }
            (HomeView::Recent, HomeRow::System, Action::Accept) => {
                match self.home.system_button() {
                    Some(SystemButton::Library) => self.home.view = HomeView::Library,
                    None => {}
                }
                Vec::new()
            }
            (HomeView::Recent, HomeRow::System, Action::Back) => {
                self.home.row = HomeRow::Games;
                Vec::new()
            }
            (HomeView::Library, _, Action::Accept)
                if self.home.library_focus < self.library.len() =>
            {
                self.activate(self.home.library_focus)
            }
            (HomeView::Library, _, Action::Back) => {
                self.home.show_recent(self.recent().len());
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// A on a game, from the recent row or the library. A game a previous
    /// shell left running may still be adopted: nothing starts until
    /// recovery is done.
    fn activate(&mut self, game: usize) -> Vec<Effect> {
        if self.recovering {
            return Vec::new();
        }
        let Some(session) = &mut self.session else {
            return self.start(game);
        };
        if session.stopping.is_some() {
            session.stopping = Some(AfterStop::Start(game));
            self.launch(game);
            return Vec::new();
        }
        if session.game == game {
            return self.resume_from_home();
        }
        self.screen = Screen::Home {
            dialog: Some(Dialog::new(Confirm::Switch { to: game })),
        };
        Vec::new()
    }

    fn launch(&mut self, game: usize) {
        self.screen = Screen::Launching {
            game,
            spinner_at: self.now_ms + SPINNER_AFTER_MS,
            spinner: false,
            home_pressed: false,
        };
        self.launch_view = Some(game);
    }

    fn start(&mut self, game: usize) -> Vec<Effect> {
        self.launch(game);
        self.begin(game)
    }

    fn begin(&mut self, game: usize) -> Vec<Effect> {
        self.session = Some(Session::new(game, None));
        vec![Effect::StartGame { game }]
    }

    /// The suspended game shows first and resumes once it is in front: a
    /// game is never hidden while running.
    fn resume_from_home(&mut self) -> Vec<Effect> {
        let Some(instance) = self
            .session
            .as_ref()
            .and_then(|session| session.instance.clone())
        else {
            return Vec::new();
        };
        self.screen = Screen::Playing;
        let mut effects = self.wait_for(Some(instance.clone()), vec![Effect::ResumeGame]);
        effects.push(Effect::ShowGame { instance });
        effects
    }

    fn act_dialog(&mut self, action: Action, repeat: bool) -> Vec<Effect> {
        let Some(dialog) = self.screen.dialog_mut() else {
            return Vec::new();
        };
        match (action, dialog.focus) {
            (Action::Left, DialogButton::Confirm) => {
                dialog.focus = DialogButton::Cancel;
                Vec::new()
            }
            (Action::Right, DialogButton::Cancel) => {
                dialog.focus = DialogButton::Confirm;
                Vec::new()
            }
            (Action::Accept, DialogButton::Confirm) => {
                let confirm = dialog.confirm;
                self.confirm(confirm)
            }
            (Action::Accept, DialogButton::Cancel) | (Action::Back, _) => {
                self.dismiss_dialog();
                Vec::new()
            }
            (Action::Guide, _) => match self.screen {
                Screen::HomeMenu { over, .. } => self.close_menu(over),
                _ => self.open_menu_over_home(),
            },
            (_, _) => match action.direction() {
                Some(direction) => Self::boundary(direction, repeat),
                None => Vec::new(),
            },
        }
    }

    /// Closes the dialog; focus returns to the screen under it.
    fn dismiss_dialog(&mut self) {
        if let Screen::Home { dialog } | Screen::HomeMenu { dialog, .. } = &mut self.screen {
            *dialog = None;
        }
    }

    fn confirm(&mut self, confirm: Confirm) -> Vec<Effect> {
        match (confirm, self.screen) {
            (Confirm::Switch { to }, _) => self.switch_to(to),
            (Confirm::Close, Screen::HomeMenu { over, .. }) => self.close_from_menu(over),
            (Confirm::Close, _) => Vec::new(),
        }
    }

    /// Stops the suspended game, then starts `game` once it has ended.
    fn switch_to(&mut self, game: usize) -> Vec<Effect> {
        let Some(session) = &mut self.session else {
            return self.start(game);
        };
        session.stopping = Some(AfterStop::Start(game));
        self.launch(game);
        vec![Effect::StopGame]
    }

    fn act_launching(&mut self, action: Action) -> Vec<Effect> {
        let Screen::Launching {
            spinner,
            home_pressed,
            ..
        } = &mut self.screen
        else {
            return Vec::new();
        };
        match action {
            Action::Guide if !*spinner => {
                *home_pressed = true;
                Vec::new()
            }
            Action::Back | Action::Guide if *spinner => self.cancel_launch(),
            _ => Vec::new(),
        }
    }

    /// Gives up a launch that takes too long: the game is stopped, or not
    /// started after the game it replaces has ended.
    fn cancel_launch(&mut self) -> Vec<Effect> {
        self.enter_home(self.home.recent_focus);
        match &mut self.session {
            Some(session) => {
                let already_stopping = session.stopping.is_some();
                session.stopping = Some(AfterStop::Home);
                if already_stopping {
                    Vec::new()
                } else {
                    vec![Effect::StopGame]
                }
            }
            None => Vec::new(),
        }
    }

    fn act_menu(&mut self, over: MenuOver, action: Action, repeat: bool) -> Vec<Effect> {
        let entries = self.menu_entries();
        let index = entries.iter().position(|&entry| entry == self.menu_entry);
        match action {
            Action::Up | Action::Down => {
                let next = match (index, action) {
                    (Some(index), Action::Up) => index.checked_sub(1),
                    (Some(index), _) => Some(index + 1),
                    (None, _) => None,
                };
                match next.and_then(|next| entries.get(next)) {
                    Some(&entry) => {
                        self.menu_entry = entry;
                        Vec::new()
                    }
                    None => action
                        .direction()
                        .map(|direction| Self::boundary(direction, repeat))
                        .unwrap_or_default(),
                }
            }
            Action::Left => Self::boundary(Direction::Left, repeat),
            Action::Right => Self::boundary(Direction::Right, repeat),
            Action::Back | Action::Guide | Action::Quick => self.close_menu(over),
            Action::Accept => match index.map(|_| self.menu_entry) {
                Some(MenuEntry::Resume) => self.resume_from_menu(over),
                Some(MenuEntry::Home) => self.menu_home(over),
                Some(MenuEntry::CloseGame) => {
                    self.screen = Screen::HomeMenu {
                        over,
                        dialog: Some(Dialog::new(Confirm::Close)),
                    };
                    Vec::new()
                }
                None => Vec::new(),
            },
        }
    }

    /// HOME over home maps the menu over it, dialog included.
    fn open_menu_over_home(&mut self) -> Vec<Effect> {
        let Screen::Home { dialog } = self.screen else {
            return Vec::new();
        };
        self.menu_entry = MenuEntry::Resume;
        self.screen = Screen::HomeMenu {
            over: MenuOver::Home { dialog },
            dialog: None,
        };
        vec![Effect::MapMenu]
    }

    /// HOME during play: the menu maps first, so HOME answers at once. A
    /// game shown but not yet resumed stays paused.
    fn pause_to_menu(&mut self) -> Vec<Effect> {
        self.menu_entry = MenuEntry::Resume;
        self.screen = Screen::MENU_OVER_GAME;
        let mut effects = vec![Effect::MapMenu];
        let resume_pending = self
            .wait
            .as_ref()
            .is_some_and(|wait| wait.effects.contains(&Effect::ResumeGame));
        if resume_pending {
            self.wait = None;
        } else {
            effects.push(Effect::PauseGame);
        }
        effects
    }

    /// B, HOME or `quick` in the menu: the game under it resumes, or the
    /// screen under it takes the focus back.
    fn close_menu(&mut self, over: MenuOver) -> Vec<Effect> {
        match over {
            MenuOver::Game => {
                self.screen = Screen::Playing;
                vec![Effect::ResumeGame, Effect::UnmapMenu]
            }
            MenuOver::Home { dialog } => {
                self.screen = Screen::Home { dialog };
                vec![Effect::UnmapMenu]
            }
        }
    }

    /// Over home, the game shows first and resumes once in front, and the
    /// menu leaves with home.
    fn resume_from_menu(&mut self, over: MenuOver) -> Vec<Effect> {
        let instance = self
            .session
            .as_ref()
            .and_then(|session| session.instance.clone());
        match (over, instance) {
            (MenuOver::Game, _) => self.close_menu(over),
            (MenuOver::Home { .. }, Some(instance)) => {
                self.screen = Screen::Playing;
                let mut effects = self.wait_for(
                    Some(instance.clone()),
                    vec![Effect::ResumeGame, Effect::UnmapMenu],
                );
                effects.push(Effect::ShowGame { instance });
                effects
            }
            (MenuOver::Home { .. }, None) => Vec::new(),
        }
    }

    /// The game stays paused, first in the recent row and focused.
    fn menu_home(&mut self, over: MenuOver) -> Vec<Effect> {
        self.enter_home(0);
        match over {
            MenuOver::Game => {
                let mut effects = self.wait_for(None, vec![Effect::UnmapMenu]);
                effects.push(Effect::ShowHome);
                effects
            }
            MenuOver::Home { .. } => vec![Effect::UnmapMenu],
        }
    }

    /// Over the game, home shows first and the game is stopped once home is
    /// in front, the row keeping its place focused; over home, home stays as
    /// it was.
    fn close_from_menu(&mut self, over: MenuOver) -> Vec<Effect> {
        if let Some(session) = &mut self.session {
            session.stopping = Some(AfterStop::Home);
        }
        match over {
            MenuOver::Game => {
                self.enter_home(0);
                let mut effects = self.wait_for(None, vec![Effect::UnmapMenu, Effect::StopGame]);
                effects.push(Effect::ShowHome);
                effects
            }
            MenuOver::Home { .. } => {
                self.screen = Screen::HOME;
                vec![Effect::UnmapMenu, Effect::StopGame]
            }
        }
    }

    fn enter_home(&mut self, recent_focus: usize) {
        self.screen = Screen::HOME;
        self.home.show_recent(recent_focus);
        self.launch_view = None;
    }

    /// Holds `effects` until the compositor reports `foreground`. A wait it
    /// replaces is no longer awaited: its effects are returned to run now.
    fn wait_for(&mut self, foreground: Option<String>, effects: Vec<Effect>) -> Vec<Effect> {
        self.wait
            .replace(Wait {
                foreground,
                effects,
            })
            .map(|wait| wait.effects)
            .unwrap_or_default()
    }

    fn foreground_changed(&mut self, foreground: Option<String>) -> Vec<Effect> {
        self.foreground = Some(foreground.clone());
        let mut effects = self.adopt();
        if self
            .wait
            .as_ref()
            .is_some_and(|wait| wait.foreground == foreground)
        {
            effects.extend(
                self.wait
                    .take()
                    .map(|wait| wait.effects)
                    .unwrap_or_default(),
            );
        } else if foreground.is_none() && self.wait.is_none() && self.screen.shows_the_game() {
            // Home came to the front without the shell asking: the game
            // disconnected, and its exit report follows. While a game is
            // awaited, home may still be reported from an earlier request;
            // if that game is gone, its exit report ends the wait.
            self.wait = None;
            self.enter_home(0);
            effects.extend(self.unmap_menu());
        }
        effects
    }

    fn game_mapped(&mut self, instance: String) -> Vec<Effect> {
        let is_session = self
            .session
            .as_ref()
            .is_some_and(|session| session.instance.as_ref() == Some(&instance));
        self.mapped.insert(instance);
        if is_session {
            self.launched()
        } else {
            Vec::new()
        }
    }

    fn started(&mut self, instance: String) -> Vec<Effect> {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.instance.is_none())
        else {
            return Vec::new();
        };
        session.instance = Some(instance.clone());
        if self.mapped.contains(&instance) {
            self.launched()
        } else {
            Vec::new()
        }
    }

    /// The launched game has mapped its first toplevel: it comes to the
    /// front, under the HOME menu if HOME was pressed meanwhile.
    fn launched(&mut self) -> Vec<Effect> {
        let Screen::Launching {
            game, home_pressed, ..
        } = self.screen
        else {
            return Vec::new();
        };
        let Some(instance) = self
            .session
            .as_ref()
            .filter(|session| session.game == game && session.stopping.is_none())
            .and_then(|session| session.instance.clone())
        else {
            return Vec::new();
        };
        let mut effects = vec![Effect::ShowGame { instance }];
        effects.extend(self.shown());
        if home_pressed {
            self.menu_entry = MenuEntry::Resume;
            self.screen = Screen::MENU_OVER_GAME;
            effects.extend([Effect::MapMenu, Effect::PauseGame]);
        } else {
            self.screen = Screen::Playing;
        }
        effects
    }

    /// The open game has come to the front for the first time.
    fn shown(&mut self) -> Vec<Effect> {
        match &mut self.session {
            Some(session) if !session.shown => {
                session.shown = true;
                vec![Effect::GameShown]
            }
            _ => Vec::new(),
        }
    }

    /// Rebuilds the state a previous shell left, once both the recovered
    /// game and the foreground are known (`docs/design/experience.md`,
    /// recovery table). The compositor sends `game_mapped` for every
    /// mapped game before the first `foreground`.
    fn adopt(&mut self) -> Vec<Effect> {
        if self.foreground.is_none() {
            return Vec::new();
        }
        let Some(RecoveredGame {
            game,
            instance,
            paused,
        }) = self.recovered.take()
        else {
            return Vec::new();
        };
        let mapped = self.mapped.contains(&instance);
        let in_front = self.foreground.as_ref() == Some(&Some(instance.clone()));
        self.session = Some(Session::new(game, Some(instance)));
        if !mapped {
            self.launch(game);
            return if paused {
                vec![Effect::ResumeGame]
            } else {
                Vec::new()
            };
        }
        let mut effects = self.shown();
        match (in_front, paused) {
            (true, false) => self.screen = Screen::Playing,
            (true, true) => {
                self.menu_entry = MenuEntry::Resume;
                self.screen = Screen::MENU_OVER_GAME;
                effects.push(Effect::MapMenu);
            }
            (false, true) => self.enter_home(0),
            (false, false) => {
                self.enter_home(0);
                effects.push(Effect::PauseGame);
            }
        }
        effects
    }

    fn start_failed(&mut self, exit: Option<Exit>) -> Vec<Effect> {
        let Some(session) = self.session.take() else {
            return Vec::new();
        };
        match session.stopping {
            Some(AfterStop::Start(next)) => self.begin(next),
            Some(AfterStop::Home) => Vec::new(),
            None => {
                self.notices
                    .push(NoticeKind::of_start(exit), session.game, self.now_ms);
                if self.is_launching(session.game) {
                    self.enter_home(self.home.recent_focus);
                }
                Vec::new()
            }
        }
    }

    fn is_launching(&self, game: usize) -> bool {
        matches!(self.screen, Screen::Launching { game: launching, .. } if launching == game)
    }

    /// The game ended; `exit` is `None` when the supervisor lost track of
    /// it. Only an end the shell did not request has a notice.
    fn ended(&mut self, exit: Option<Exit>) -> Vec<Effect> {
        let Some(session) = self.session.take() else {
            return Vec::new();
        };
        let launching = self.is_launching(session.game);
        // What waited for the foreground still runs, apart from game
        // effects: the game is gone.
        let mut effects: Vec<Effect> = self
            .wait
            .take()
            .map(|wait| wait.effects)
            .unwrap_or_default()
            .into_iter()
            .filter(|effect| !effect.concerns_the_game())
            .collect();
        match session.stopping {
            Some(AfterStop::Start(next)) => effects.extend(self.begin(next)),
            Some(AfterStop::Home) => {}
            None => {
                let notice = match exit {
                    _ if launching => Some(NoticeKind::of_start(exit)),
                    Some(exit) => NoticeKind::of(exit),
                    None => Some(NoticeKind::Crashed),
                };
                if let Some(kind) = notice {
                    self.notices.push(kind, session.game, self.now_ms);
                }
            }
        }
        if self.screen.shows_the_game() {
            self.enter_home(0);
        }
        match &mut self.screen {
            Screen::Launching { .. } if launching => self.enter_home(self.home.recent_focus),
            // Dialogs over home and over the menu ask to close the game
            // that is gone; the menu over home stays, without its entries.
            Screen::Home { dialog } => *dialog = None,
            Screen::HomeMenu {
                over: MenuOver::Home { dialog: under },
                dialog,
            } => {
                *under = None;
                *dialog = None;
            }
            Screen::Launching { .. } | Screen::Playing | Screen::HomeMenu { .. } => {}
        }
        let menu_stays = matches!(self.screen, Screen::HomeMenu { .. });
        if self.menu_mapped && !menu_stays && !effects.contains(&Effect::UnmapMenu) {
            effects.push(Effect::UnmapMenu);
        }
        effects
    }

    /// The game's state is unknown after a failed pause or resume: home
    /// shows and the game is stopped.
    fn control_failed(&mut self) -> Vec<Effect> {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.stopping.is_none())
        else {
            return Vec::new();
        };
        session.stopping = Some(AfterStop::Home);
        self.notices
            .push(NoticeKind::Unresponsive, session.game, self.now_ms);
        let mut effects: Vec<Effect> = self
            .wait
            .take()
            .map(|wait| wait.effects)
            .unwrap_or_default()
            .into_iter()
            .filter(|effect| !effect.concerns_the_game())
            .collect();
        if self.foreground != Some(None) {
            effects.push(Effect::ShowHome);
        }
        self.enter_home(0);
        if self.menu_mapped && !effects.contains(&Effect::UnmapMenu) {
            effects.push(Effect::UnmapMenu);
        }
        effects.push(Effect::StopGame);
        effects
    }

    fn stop_failed(&mut self) -> Vec<Effect> {
        let Some(session) = &mut self.session else {
            return Vec::new();
        };
        let game = session.game;
        let after = session.stopping.take();
        self.notices
            .push(NoticeKind::CloseFailed, game, self.now_ms);
        if let Some(AfterStop::Start(next)) = after
            && self.is_launching(next)
        {
            self.enter_home(self.home.recent_focus);
        }
        Vec::new()
    }

    fn unmap_menu(&self) -> Vec<Effect> {
        if self.menu_mapped {
            vec![Effect::UnmapMenu]
        } else {
            Vec::new()
        }
    }
}
