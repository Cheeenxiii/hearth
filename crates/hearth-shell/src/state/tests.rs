//! The transitions of `docs/design/experience.md`, one test per rule.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::SystemTime;

use hearth_design::avatars::COLLECTIONS;
use hearth_design::navigation::{REPEAT_DELAY_MS, REPEAT_FAST_AFTER_MS, REPEAT_INTERVAL_MS};
use hearth_design::text_entry::{Arrangement, Charset, Edit, Kind, Limit, Phase};
use hearth_games::{Exit, InvalidGameId, Position, SaveError, Termination};
use hearth_library::{
    Addition, Additions, Game, GamesDrive, GamesDriveId, ImportEnd, ImportReport, Interruption,
    KnownProgram, MAX_PROFILES, NotImported, Place as GamesPlace, PreviousVersion, Prospect,
    STORAGE_RESERVE, Save, Usage,
};
use hearth_wireless::bluetooth::{self, DeviceId};
use hearth_wireless::network::{
    Command, JoinFailure, Link, Network, NetworkId, Passphrase, Refusal, Security, Signal, Ssid,
    State, Wifi, Wired, WiredLink,
};

use super::battery::CRITICAL_COUNT_MS;
use super::devices::NOTHING_FOUND_MS;
use super::options::{AdditionsPage, DetailsRow, PreviousRow};
use super::recipe::{RecipePage, RecipeRefusal};
use super::update::RETRY_MS;
use super::*;
use crate::drives::{Drive, DriveId, GamesDrives, GamesPartition};
use crate::importer::tests::{Finding, found, found_folders};
use crate::importer::{Found, Report, VersionCommand};
use crate::installers;
use crate::library::Library;
use crate::library::tests::{
    added, game, library, library_for_windows, library_of_apps, library_with_buttons, played,
    windows_game,
};
use crate::profiles::Player;
use crate::profiles::tests::{players, profile};
use crate::recipes::{self, Find};
use crate::settings::{AirplaneMode, ScreenOff, SleepAfter, SleepAfterOnTv, UiScale};
use crate::storage::{self, DriveReport};
use crate::updates::{self, Failure, Update};

const UNIT: &str = "hearth-game-1.service";
const OTHER_UNIT: &str = "hearth-game-2.service";
const COLUMNS: usize = 6;

type TestResult = Result<(), InvalidGameId>;

/// A shell whose first screen is ready, past the time when the first A is
/// swallowed.
pub(crate) fn opened(library: Library, settings: Settings) -> Shell {
    opened_for(players(1), library, settings)
}

/// [`opened`], with `profiles`, the first one current.
pub(crate) fn opened_for(profiles: Vec<Profile>, library: Library, settings: Settings) -> Shell {
    ready(Shell::new(settings), library, profiles)
}

/// [`opened`], at `step` of the first boot.
fn opened_at(step: Step, library: Library, settings: Settings) -> Shell {
    let mut shell = Shell::new(settings);
    shell.handle(0, Input::FirstBoot(step));
    ready(shell, library, players(1))
}

/// A keyboard that drives the interface, so that no controller is missed.
pub(super) const KEYBOARD: KeyboardEvent = KeyboardEvent::Connected {
    id: 0,
    connection: Connection::Unknown,
    address: None,
};

/// Past the times when the first A is swallowed and controllers come back.
fn ready(mut shell: Shell, library: Library, profiles: Vec<Profile>) -> Shell {
    shell.handle(0, Input::Keyboard(KEYBOARD));
    shell.handle(0, opening_for(profiles, library));
    shell.handle(0, Input::ScreenReady);
    shell.handle(GRACE_MS, Input::Tick);
    shell.accept_from_ms = None;
    shell
}

/// The options panel of a game that the console runs, as it opens.
fn panel(game: usize) -> Options {
    let conditions = GameConditions {
        suspended: false,
        runs: true,
        removable: true,
        has_buttons: false,
    };
    Options::new(game, conditions)
}

/// The library opens, with one profile.
fn opening(library: Library) -> Input {
    opening_for(players(1), library)
}

/// [`opening`], with `profiles`, the first one current.
pub(super) fn opening_for(profiles: Vec<Profile>, library: Library) -> Input {
    Input::LibraryOpened {
        library,
        current: profiles[0].id,
        profiles,
    }
}

/// A shell, its clock, and what the supervisor knows of the game's
/// session.
struct Console {
    shell: Shell,
    now: u64,
    /// The open game, once `GameShown` made its session count as play.
    shown: Option<usize>,
    /// Sessions recorded so far, the clock of `last_played`.
    sessions: u64,
    /// The milestones of the inputs so far, kept out of the effects that
    /// [`Console::input`] returns.
    milestones: Vec<Milestone>,
    /// The changes of light of the inputs so far, kept out in the same way.
    lights: Vec<(u32, Light)>,
}

/// The default settings, without the idle timers.
fn attended() -> Settings {
    let mut settings = Settings::default();
    settings.preferences.screen_off = ScreenOff::Never;
    settings.preferences.sleep_after = SleepAfter::Never;
    settings.preferences.sleep_after_on_tv = SleepAfterOnTv::Never;
    settings
}

impl Console {
    fn new(len: usize) -> Result<Self, InvalidGameId> {
        Self::with_profiles(len, 1)
    }

    /// The first of `profiles` profiles is the current one.
    fn with_profiles(len: usize, profiles: usize) -> Result<Self, InvalidGameId> {
        let shell = Shell::new(attended());
        Ok(Self::with(ready(shell, library(len)?, players(profiles))))
    }

    fn with(shell: Shell) -> Self {
        let mut console = Self {
            shell,
            now: 0,
            shown: None,
            sessions: 0,
            milestones: Vec::new(),
            lights: Vec::new(),
        };
        console.input(Input::LibraryColumns(COLUMNS));
        console.input(Input::DefaultName("Profile %1".into()));
        console.input(Input::Foreground(None));
        console.input(Input::Recovered(None));
        console.input(Input::SleepAvailable(true));
        console
    }

    fn input(&mut self, input: Input) -> Vec<Effect> {
        let mut effects = self.shell.handle(self.now, input);
        if effects.contains(&Effect::GameShown) {
            self.shown = self.shell.session_game();
        }
        effects.retain(|effect| match effect {
            Effect::Milestone(milestone) => {
                self.milestones.push(*milestone);
                false
            }
            Effect::LightDisplay(change) => {
                self.lights.push((change.display, change.light));
                false
            }
            _ => true,
        });
        effects
    }

    /// The milestones since the last call.
    fn milestones(&mut self) -> Vec<Milestone> {
        std::mem::take(&mut self.milestones)
    }

    /// The game ends: the supervisor records a session that came to the
    /// front, then reports the end.
    fn end(&mut self, exit: Exit) -> Vec<Effect> {
        if let Some(game) = self.shown.take() {
            self.sessions += 1;
            let listed = self.shell.library().get(game).map(|game| game.id);
            let play = played(self.sessions);
            // Asleep, the shell keeps the report until it wakes.
            let shown = if self.shell.sleep == Sleep::Asleep {
                vec![]
            } else {
                vec![Effect::TitleChanged { game }]
            };
            assert_eq!(
                listed.map(|game| self.input(Input::Played { game, play })),
                Some(shown)
            );
        }
        self.input(Input::GameExited(exit))
    }

    /// A press and its release.
    fn press(&mut self, action: Action) -> Vec<Effect> {
        let mut effects = self.input(Input::Pressed(action));
        effects.extend(self.input(Input::Released(action)));
        effects
    }

    /// HOME held until it opens or closes the menu, then released.
    fn hold_home(&mut self) -> Vec<Effect> {
        let mut effects = self.input(Input::Pressed(Action::Guide));
        effects.extend(self.wait(HOME_HOLD_MS));
        effects.extend(self.input(Input::Released(Action::Guide)));
        effects
    }

    fn presses(&mut self, action: Action, count: usize) {
        for _ in 0..count {
            self.press(action);
        }
    }

    /// Lets `ms` pass, ticking at every deadline on the way.
    fn wait(&mut self, ms: u64) -> Vec<Effect> {
        let end = self.now + ms;
        let mut effects = Vec::new();
        while let Some(deadline) = self.shell.next_deadline_ms().filter(|&at| at <= end) {
            self.now = self.now.max(deadline);
            effects.extend(self.input(Input::Tick));
        }
        self.now = end;
        effects
    }

    fn screen(&self) -> &Screen {
        self.shell.screen()
    }

    /// Whether the menu offers to close the game.
    fn offers_close(&self) -> bool {
        self.shell.menu_entries().contains(&MenuEntry::CloseGame)
    }

    /// Moves down to an entry of the menu.
    fn focus_entry(&mut self, entry: MenuEntry) {
        for _ in self.shell.menu_entries() {
            if self.shell.menu_entry() == Some(entry) {
                break;
            }
            self.press(Action::Down);
        }
        assert_eq!(self.shell.menu_entry(), Some(entry));
    }

    /// Moves down to an entry of the menu, then presses A on it.
    fn choose(&mut self, entry: MenuEntry) -> Vec<Effect> {
        self.focus_entry(entry);
        self.press(Action::Accept)
    }

    /// The notices about games, and the games they are about.
    fn notices(&self) -> Vec<(NoticeKind, usize)> {
        self.shell
            .notices()
            .iter()
            .filter_map(|notice| match notice.subject {
                Subject::Game(game) => Some((notice.kind.clone(), game)),
                Subject::Console
                | Subject::Displays
                | Subject::Sound
                | Subject::Import
                | Subject::Transfer(_)
                | Subject::Profiles
                | Subject::Drive(_)
                | Subject::Update
                | Subject::UpdateOnline
                | Subject::Installation
                | Subject::UpdateOn(_)
                | Subject::Controller(_)
                | Subject::GamesDrives
                | Subject::Battery => None,
            })
            .collect()
    }

    /// The games of the recent row, in order.
    fn recent(&self) -> Vec<usize> {
        self.shell.recent().games().to_vec()
    }

    /// Opens the library from its tile at the end of the recent row.
    fn open_library(&mut self) {
        self.presses(Action::Right, self.shell.recent().elements());
        assert_eq!(
            self.shell.recent().slot(self.shell.home().recent_focus),
            Some(Slot::Library)
        );
        self.settle();
        assert_eq!(self.press(Action::Accept), []);
    }

    /// Lets the time pass in which A is swallowed, if it is.
    fn settle(&mut self) {
        if let Some(from) = self.shell.accept_from_ms {
            self.wait(from.saturating_sub(self.now));
        }
    }

    /// Focuses `game` in its tab of the library, from anywhere on home.
    fn focus_in_library(&mut self, game: usize) {
        if self.shell.home().view == HomeView::Recent {
            self.open_library();
        }
        assert_eq!(self.shell.home().view, HomeView::Library);
        if !self.shell.in_tab().contains(&game) {
            self.press(match self.shell.home().library_tab {
                LibraryTab::Games => Action::R1,
                LibraryTab::Apps => Action::L1,
            });
        }
        let tab = self.shell.in_tab();
        let place = tab.iter().position(|&title| title == game);
        let place = place.unwrap_or_default();
        while self.shell.home().library_focus / COLUMNS > place / COLUMNS {
            self.press(Action::Up);
        }
        while self.shell.home().library_focus / COLUMNS < place / COLUMNS {
            self.press(Action::Down);
        }
        while self.shell.home().library_focus > place {
            self.press(Action::Left);
        }
        while self.shell.home().library_focus < place {
            self.press(Action::Right);
        }
        assert_eq!(self.shell.focused_game(), Some(game));
    }

    /// The game's unit ends: the supervisor reports it, the compositor
    /// forgets its toplevels.
    fn exit(&mut self, exit: Exit, unit: &str) -> Vec<Effect> {
        let effects = self.end(exit);
        self.input(Input::GameGone(unit.into()));
        effects
    }

    /// Starts `game` from the library and brings it to the front as `unit`.
    fn play(&mut self, game: usize, unit: &str) {
        self.focus_in_library(game);
        self.settle();
        assert_eq!(self.press(Action::Accept), [Effect::StartGame { game }]);
        assert_eq!(
            self.input(Input::GameStarted {
                instance: unit.into()
            }),
            []
        );
        assert_eq!(
            self.input(Input::GameMapped(unit.into())),
            [
                Effect::ShowGame {
                    instance: unit.into()
                },
                Effect::GameShown
            ]
        );
        assert_eq!(self.screen(), &Screen::Playing);
        assert_eq!(self.input(Input::Foreground(Some(unit.into()))), []);
    }

    /// Plays `game`, then leaves it suspended on home.
    fn suspend(&mut self, game: usize, unit: &str) {
        self.play(game, unit);
        assert_eq!(
            self.press(Action::Guide),
            [Effect::PauseGame, Effect::ShowHome]
        );
        assert_eq!(self.input(Input::Foreground(None)), []);
    }
}

fn home() -> Screen {
    Screen::Home {
        options: None,
        dialog: None,
    }
}

fn menu_over_game() -> Screen {
    Screen::QuickAccess {
        over: MenuOver::Game,
        dialog: None,
    }
}

fn menu_over_home() -> Screen {
    Screen::QuickAccess {
        over: MenuOver::Home {
            options: None,
            dialog: None,
        },
        dialog: None,
    }
}

#[test]
fn the_recent_row_lists_games_by_last_play_then_the_library_tile() -> TestResult {
    let mut console = Console::new(30)?;
    assert_eq!(
        console.recent(),
        (0..ROW_SLOTS).collect::<Vec<_>>(),
        "nothing played yet: by date added, then by title"
    );
    assert_eq!(console.shell.recent().elements(), ROW_SLOTS + 1);
    console.open_library();
    assert_eq!(console.shell.home().view, HomeView::Library);
    console.press(Action::Back);

    for game in [3, 7, 3, 25] {
        console.play(game, UNIT);
        console.press(Action::Quick);
        console.focus_entry(MenuEntry::CloseGame);
        console.press(Action::Accept);
        console.press(Action::Right);
        console.press(Action::Accept);
        console.input(Input::Foreground(None));
        console.exit(Exit::Normal, UNIT);
    }
    assert_eq!(console.recent()[..4], [25, 3, 7, 0]);
    Ok(())
}

#[test]
fn a_game_added_last_comes_before_older_games_never_played() -> TestResult {
    let shell = opened(
        Library::new(
            vec![game(0)?, added(1, 60)?, added(2, 10)?],
            HashMap::from([(game(0)?.id, played(50))]),
        ),
        Settings::default(),
    );
    assert_eq!(shell.recent().games(), [1, 0, 2]);
    Ok(())
}

#[test]
fn an_empty_console_shows_twelve_empty_slots_the_first_focused() -> TestResult {
    let mut console = Console::new(0)?;
    let row = console.shell.recent();
    assert_eq!(
        (row.elements(), row.games(), row.library_tile()),
        (ROW_SLOTS, &[][..], false)
    );
    assert_eq!(console.shell.home().recent_focus, 0);
    for _ in 1..ROW_SLOTS {
        assert_eq!(console.press(Action::Right), []);
    }
    assert_eq!(
        console.press(Action::Right),
        [Effect::Boundary(Some(Direction::Right))]
    );
    Ok(())
}

#[test]
fn nothing_acts_on_an_empty_slot_and_no_sound_plays() -> TestResult {
    let mut console = Console::new(3)?;
    console.presses(Action::Right, 3);
    assert_eq!(console.shell.recent().slot(3), Some(Slot::Empty));
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.home().recent_focus, 3);
    Ok(())
}

#[test]
fn twelve_games_or_fewer_have_no_library_tile() -> TestResult {
    let mut console = Console::new(ROW_SLOTS)?;
    assert!(!console.shell.recent().library_tile());
    console.presses(Action::Right, ROW_SLOTS);
    assert_eq!(console.shell.home().recent_focus, ROW_SLOTS - 1);
    assert_eq!(
        console.shell.recent().slot(ROW_SLOTS - 1),
        Some(Slot::Game(ROW_SLOTS - 1))
    );
    Ok(())
}

#[test]
fn the_suspended_game_comes_first_and_focused() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(4, UNIT);
    console.exit(Exit::Normal, UNIT);
    console.suspend(9, UNIT);
    assert_eq!(console.recent()[..2], [9, 4]);
    assert_eq!(console.shell.home().recent_focus, 0);
    assert_eq!(console.shell.home().view, HomeView::Recent);
    assert_eq!(console.shell.suspended_game(), Some(9));
    Ok(())
}

#[test]
fn back_leaves_the_library_for_the_recent_row() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(2, UNIT);
    console.exit(Exit::Normal, UNIT);
    console.focus_in_library(8);
    console.press(Action::Back);
    assert_eq!(console.shell.home().view, HomeView::Recent);
    assert_eq!(
        console.shell.home().recent_focus,
        ROW_SLOTS,
        "the Library tile"
    );
    console.press(Action::Accept);
    assert_eq!(
        console.press(Action::Quick),
        [Effect::MapMenu, Effect::ReadConsole]
    );
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    assert_eq!(
        console.shell.home().view,
        HomeView::Library,
        "the menu gives the screen under it back"
    );
    Ok(())
}

#[test]
fn the_library_opens_on_its_first_tile_and_back_focuses_the_library_tile() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(8);
    console.press(Action::Back);
    assert_eq!(console.shell.home().view, HomeView::Recent);
    assert_eq!(
        console
            .shell
            .recent()
            .slot(console.shell.home().recent_focus),
        Some(Slot::Library),
        "B: the Library tile that opened it"
    );
    console.press(Action::Accept);
    assert_eq!(
        console.shell.home().library_focus,
        0,
        "leaving by B discarded the grid's focus"
    );
    Ok(())
}

#[test]
fn the_players_follow_the_controllers_once_each_change_is_done() -> TestResult {
    let mut console = Console::new(3)?;
    for event in [
        ControllerEvent::Connected { id: 1 },
        ControllerEvent::Player { id: 1, number: 1 },
        ControllerEvent::Connected { id: 2 },
        ControllerEvent::Player { id: 2, number: 2 },
    ] {
        assert_eq!(console.input(Input::Controller(event)), []);
    }
    assert_eq!(console.shell.controllers().players(), [] as [u32; 0]);
    console.input(Input::Controller(ControllerEvent::Done));
    assert_eq!(console.shell.controllers().players(), [1, 2]);
    console.input(Input::Controller(ControllerEvent::Removed { id: 1 }));
    console.input(Input::Controller(ControllerEvent::Player {
        id: 2,
        number: 1,
    }));
    console.input(Input::Controller(ControllerEvent::Done));
    assert_eq!(console.shell.controllers().players(), [1]);
    Ok(())
}

#[test]
fn a_hold_and_quick_open_the_menu_over_home_and_closing_it_gives_focus_back() -> TestResult {
    let mut console = Console::new(20)?;
    for game in 0..3 {
        console.play(game, UNIT);
        console.exit(Exit::Normal, UNIT);
    }
    console.presses(Action::Right, 2);
    assert_eq!(console.hold_home(), [Effect::MapMenu, Effect::ReadConsole]);
    assert_eq!(
        console.screen(),
        &Screen::QuickAccess {
            over: MenuOver::Home {
                options: None,
                dialog: None
            },
            dialog: None,
        }
    );
    assert!(!console.offers_close(), "no game is open");
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Volume));
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.home().recent_focus, 2);

    assert_eq!(
        console.input(Input::Pressed(Action::Quick)),
        [Effect::MapMenu, Effect::ReadConsole]
    );
    assert_eq!(console.input(Input::Released(Action::Quick)), []);
    assert_eq!(console.press(Action::Quick), [Effect::UnmapMenu]);
    assert_eq!(console.hold_home(), [Effect::MapMenu, Effect::ReadConsole]);
    assert_eq!(console.hold_home(), [Effect::UnmapMenu]);
    assert_eq!(console.shell.home().recent_focus, 2);
    Ok(())
}

#[test]
fn edges_nudge_once_and_never_wrap() -> TestResult {
    let mut console = Console::new(20)?;
    assert_eq!(
        console.press(Action::Left),
        [Effect::Boundary(Some(Direction::Left))]
    );
    console.press(Action::Up);
    assert_eq!(
        console.press(Action::Up),
        [Effect::Boundary(Some(Direction::Up))]
    );
    console.press(Action::Down);
    console.open_library();
    assert_eq!(
        console.input(Input::Pressed(Action::Up)),
        [Effect::Boundary(Some(Direction::Up))]
    );
    assert_eq!(
        console.wait(2000),
        [],
        "a held direction stops at the edge without repeating the nudge"
    );
    Ok(())
}

#[test]
fn a_held_direction_repeats_then_accelerates() -> TestResult {
    let mut console = Console::new(500)?;
    console.open_library();
    console.input(Input::Pressed(Action::Down));
    assert_eq!(console.shell.home().library_focus, COLUMNS);
    assert_eq!(console.shell.next_deadline_ms(), Some(REPEAT_DELAY_MS));
    console.wait(REPEAT_DELAY_MS - 1);
    assert_eq!(console.shell.home().library_focus, COLUMNS);
    console.wait(1200 - (REPEAT_DELAY_MS - 1));
    // 400 to 1000 every 80 ms (8 repeats), then every 40 ms up to 1200.
    let repeats = 8 + 5;
    assert_eq!(console.shell.home().library_focus, COLUMNS * (1 + repeats));
    console.input(Input::Released(Action::Down));
    assert_eq!(console.shell.next_deadline_ms(), None);
    Ok(())
}

#[test]
fn a_stalled_clock_repeats_once() -> TestResult {
    let mut console = Console::new(500)?;
    console.open_library();
    console.input(Input::Pressed(Action::Down));
    console.now = 5000;
    console.input(Input::Tick);
    assert_eq!(console.shell.home().library_focus, 2 * COLUMNS);
    Ok(())
}

#[test]
fn another_direction_starts_its_own_repeat() -> TestResult {
    let mut console = Console::new(500)?;
    console.open_library();
    console.input(Input::Pressed(Action::Down));
    console.wait(300);
    console.input(Input::Pressed(Action::Right));
    console.wait(300);
    assert_eq!(console.shell.home().library_focus, COLUMNS + 1);
    console.input(Input::Released(Action::Down));
    assert!(
        console.shell.next_deadline_ms().is_some(),
        "releasing the old direction keeps the new one"
    );
    Ok(())
}

#[test]
fn a_game_shows_once_it_maps_whatever_comes_first() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(1);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 1 }]
    );
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch { game: 1, .. })
    ));
    assert_eq!(console.input(Input::GameMapped(UNIT.into())), []);
    assert_eq!(
        console.input(Input::GameStarted {
            instance: UNIT.into()
        }),
        [
            Effect::ShowGame {
                instance: UNIT.into()
            },
            Effect::GameShown
        ]
    );
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn back_does_nothing_before_the_spinner_and_the_menu_opens_over_the_launch() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(0);
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.wait(SPINNER_AFTER_MS - 100);
    assert_eq!(console.press(Action::Back), []);
    assert!(matches!(console.screen(), Screen::Launching(_)));
    console.wait(200);
    assert_eq!(console.press(Action::Back), [Effect::StopGame], "spinner");
    console.exit(Exit::Normal, UNIT);

    console.focus_in_library(0);
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    assert_eq!(
        console.press(Action::Quick),
        [Effect::MapMenu, Effect::ReadConsole]
    );
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    assert!(
        matches!(
            console.screen(),
            Screen::Launching(Launch {
                spinner: Spinner::Waiting { .. },
                ..
            })
        ),
        "the launch as it was"
    );
    console.press(Action::Quick);
    assert_eq!(console.wait(SPINNER_AFTER_MS), []);
    assert_eq!(
        console.shell.spinner_game(),
        Some(0),
        "the spinner shows under the menu"
    );
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch {
            spinner: Spinner::Shown,
            ..
        })
    ));
    assert_eq!(console.press(Action::Back), [Effect::StopGame], "spinner");
    console.exit(Exit::Normal, UNIT);
    assert_eq!(console.notices(), []);

    console.focus_in_library(0);
    console.press(Action::Accept);
    console.press(Action::Quick);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    assert_eq!(
        console.input(Input::GameMapped(UNIT.into())),
        [
            Effect::ShowGame {
                instance: UNIT.into()
            },
            Effect::GameShown
        ],
        "the game starts under the menu"
    );
    assert_eq!(console.screen(), &menu_over_game());
    Ok(())
}

#[test]
fn the_spinner_shows_after_a_second() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(0);
    console.press(Action::Accept);
    assert_eq!(console.shell.next_deadline_ms(), Some(SPINNER_AFTER_MS));
    console.wait(SPINNER_AFTER_MS);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch {
            spinner: Spinner::Shown,
            ..
        })
    ));
    assert_eq!(console.shell.next_deadline_ms(), None);
    Ok(())
}

#[test]
fn a_launch_cancelled_before_it_starts_ends_silently() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(0);
    console.press(Action::Accept);
    console.wait(SPINNER_AFTER_MS);
    assert_eq!(console.press(Action::Back), [Effect::StopGame]);
    assert_eq!(console.screen(), &home());
    assert_eq!(
        console.input(Input::GameStarted {
            instance: UNIT.into()
        }),
        []
    );
    assert_eq!(console.input(Input::GameMapped(UNIT.into())), []);
    assert_eq!(console.end(Exit::Normal), []);
    assert_eq!(console.notices(), []);

    console.focus_in_library(1);
    console.press(Action::Accept);
    console.wait(SPINNER_AFTER_MS);
    console.press(Action::Back);
    console.input(Input::GameStartFailed(Some(Exit::ContentUnreadable)));
    assert_eq!(console.notices(), [], "a cancelled start fails silently");
    assert_eq!(console.shell.session_game(), None);
    Ok(())
}

#[test]
fn a_game_that_ends_before_its_first_frame_returns_home_with_a_notice() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(2);
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    assert_eq!(console.end(Exit::Normal), [Effect::MapNotices]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.notices(), [(NoticeKind::StartFailed, 2)]);
    assert_eq!(
        console.recent(),
        (0..ROW_SLOTS).collect::<Vec<_>>(),
        "a game never shown keeps its place"
    );

    console.focus_in_library(3);
    console.settle();
    console.press(Action::Accept);
    console.input(Input::GameStartFailed(Some(Exit::ContentUnreadable)));
    assert_eq!(console.screen(), &home());
    assert_eq!(
        console.notices(),
        [
            (NoticeKind::ContentUnreadable, 3),
            (NoticeKind::StartFailed, 2)
        ]
    );
    console.focus_in_library(4);
    console.settle();
    console.press(Action::Accept);
    console.input(Input::GameStartFailed(None));
    assert_eq!(console.notices()[0], (NoticeKind::StartFailed, 4));
    Ok(())
}

#[test]
fn home_acts_on_release_its_hold_at_500_ms_and_quick_on_press() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    assert_eq!(
        console.input(Input::Released(Action::Guide)),
        [],
        "a release without its press"
    );
    assert_eq!(console.input(Input::Pressed(Action::Guide)), []);
    assert_eq!(console.wait(HOME_HOLD_MS - 1), []);
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(
        console.wait(1),
        [Effect::MapMenu, Effect::ReadConsole, Effect::ReadSession],
        "still held at 500 ms"
    );
    assert_eq!(console.wait(5000), [], "a hold acts once");
    assert_eq!(console.input(Input::Released(Action::Guide)), []);
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(
        console.input(Input::Pressed(Action::Quick)),
        [Effect::UnmapMenu]
    );
    assert_eq!(console.input(Input::Released(Action::Quick)), []);
    assert_eq!(
        console.input(Input::Pressed(Action::Quick)),
        [Effect::MapMenu, Effect::ReadConsole, Effect::ReadSession]
    );
    assert_eq!(console.screen(), &menu_over_game());
    Ok(())
}

#[test]
fn the_menu_opens_and_closes_over_a_game_that_goes_on() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    for action in [Action::Back, Action::Quick] {
        assert_eq!(
            console.press(Action::Quick),
            [Effect::MapMenu, Effect::ReadConsole, Effect::ReadSession]
        );
        assert_eq!(console.press(action), [Effect::UnmapMenu], "{action:?}");
        assert_eq!(console.screen(), &Screen::Playing);
    }
    console.hold_home();
    assert_eq!(console.hold_home(), [Effect::UnmapMenu]);
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn the_menu_list_moves_one_entry_at_a_time_without_wrapping() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    assert_eq!(
        console.press(Action::Up),
        [Effect::Boundary(Some(Direction::Up))]
    );
    assert_eq!(
        console.shell.menu_entries(),
        [
            MenuEntry::Volume,
            MenuEntry::CloseGame,
            MenuEntry::Sleep,
            MenuEntry::Power,
        ]
    );
    console.presses(Action::Down, 3);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Power));
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    assert_eq!(
        console.press(Action::Left),
        [Effect::Boundary(Some(Direction::Left))]
    );
    console.press(Action::Back);
    console.press(Action::Quick);
    assert_eq!(
        console.shell.menu_entry(),
        Some(MenuEntry::Volume),
        "the menu opens on Volume"
    );
    Ok(())
}

#[test]
fn a_launch_leaves_the_row_until_the_game_hides_home() -> TestResult {
    for menu in [false, true] {
        let mut console = Console::new(10)?;
        let row = console.recent();
        let game = row[5];
        console.presses(Action::Right, 5);
        console.press(Action::Accept);
        console.input(Input::GameStarted {
            instance: UNIT.into(),
        });
        console.input(Input::GameMapped(UNIT.into()));
        if menu {
            console.press(Action::Quick);
        }
        assert_eq!(console.recent(), row);
        assert_eq!(console.shell.home().recent_focus, 5);
        console.input(Input::Foreground(Some(UNIT.into())));
        assert_eq!(console.recent()[0], game);
        assert_eq!(console.shell.home().recent_focus, 0);
    }
    Ok(())
}

/// The library open on a console whose titles after the first `games` are apps.
fn library_with_apps(games: usize, len: usize) -> Result<Console, InvalidGameId> {
    let mut titles = (0..len).map(game).collect::<Result<Vec<_>, _>>()?;
    for title in &mut titles[games..] {
        title.program = Some(hearth_recipe::Kind::App);
    }
    let library = Library::new(titles, HashMap::new());
    let mut console = Console::with(opened(library, attended()));
    console.open_library();
    Ok(console)
}

/// The tab of the library, what it holds and the place of its focus.
fn tab(console: &Console) -> (LibraryTab, Vec<usize>, usize) {
    let home = console.shell.home();
    (home.library_tab, console.shell.in_tab(), home.library_focus)
}

#[test]
fn games_and_apps_have_a_tab_each_in_the_library() -> TestResult {
    let mut console = library_with_apps(11, 14)?;
    let games: Vec<_> = (0..11).collect();
    assert_eq!(tab(&console), (LibraryTab::Games, games.clone(), 0));
    let left = Effect::Boundary(Some(Direction::Left));
    assert_eq!(console.press(Action::L1), [left]);
    console.press(Action::Right);
    console.press(Action::R1);
    assert_eq!(tab(&console), (LibraryTab::Apps, vec![11, 12, 13], 0));

    console.press(Action::Right);
    console.input(Input::Played {
        game: game(12)?.id,
        play: played(1),
    });
    assert_eq!(
        tab(&console),
        (LibraryTab::Apps, vec![12, 11, 13], 0),
        "the last opened comes first, and keeps the focus"
    );
    assert_eq!(console.shell.focused_game(), Some(12));
    assert_eq!(console.shell.titles(), [&games[..], &[12, 11, 13]].concat());
    let right = Effect::Boundary(Some(Direction::Right));
    assert_eq!(console.press(Action::R1), [right]);
    console.press(Action::L1);
    assert_eq!(tab(&console), (LibraryTab::Games, games, 0));
    Ok(())
}

#[test]
fn a_tab_that_empties_gives_way_to_the_other() -> TestResult {
    let mut console = library_with_apps(13, 14)?;
    console.press(Action::R1);
    assert_eq!(
        remove_focused(&mut console),
        [Effect::RemoveGame(game(13)?.id)]
    );
    assert_eq!(console.shell.library_tabs(), [LibraryTab::Games]);
    assert_eq!(tab(&console), (LibraryTab::Games, (0..13).collect(), 0));
    assert_eq!(console.shell.home().view, HomeView::Library);
    Ok(())
}

#[test]
fn a_console_with_apps_alone_opens_the_library_on_them() -> TestResult {
    let console = library_with_apps(0, 13)?;
    assert_eq!(console.shell.library_tabs(), [LibraryTab::Apps]);
    assert_eq!(tab(&console).0, LibraryTab::Apps);
    Ok(())
}

#[test]
fn the_focus_of_the_row_follows_its_game_when_its_play_is_recorded() -> TestResult {
    let mut console = Console::new(10)?;
    let game = console.recent()[5];
    console.presses(Action::Right, 5);
    console.input(Input::Played {
        game: super::super::library::tests::game(game)?.id,
        play: played(1),
    });
    assert_eq!(console.recent()[0], game);
    assert_eq!(console.shell.home().recent_focus, 0);
    Ok(())
}

/// What the shell is told of a console that lacks what its games need.
fn beyond() -> Input {
    Input::Beyond(vec![SystemId::Gba])
}

#[test]
fn a_game_that_the_console_lacks_something_for_does_not_start() -> TestResult {
    let mut console = Console::new(20)?;
    assert_eq!(console.input(beyond()), []);
    assert_eq!(console.press(Action::Accept), [Effect::MapNotices]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.notices(), [(NoticeKind::GameBeyondConsole, 0)]);

    console.input(Input::Beyond(Vec::new()));
    console.settle();
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }],
        "the console has it now"
    );
    Ok(())
}

#[test]
fn a_game_that_the_console_lacks_something_for_has_no_play() -> TestResult {
    let mut console = Console::new(20)?;
    console.press(Action::Option);
    console.input(beyond());
    assert_eq!(
        console.shell.option_entries(),
        [GameOption::Details, GameOption::Remove]
    );
    let focus = |console: &Console| console.shell.options().map(|options| options.focus);
    assert_eq!(focus(&console), Some(GameOption::Details));
    console.press(Action::Option);
    console.press(Action::Option);
    assert_eq!(focus(&console), Some(GameOption::Details), "opened again");
    Ok(())
}

#[test]
fn a_suspended_game_resumes_whatever_the_console_is_found_to_lack() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(5, UNIT);
    console.input(beyond());
    console.press(Action::Option);
    assert!(console.shell.option_entries().contains(&GameOption::Play));
    console.press(Action::Option);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::ShowGame {
            instance: UNIT.into()
        }]
    );
    Ok(())
}

#[test]
fn a_suspended_game_shows_then_resumes_once_in_front() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(5, UNIT);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::ShowGame {
            instance: UNIT.into()
        }]
    );
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(
        console.input(Input::Foreground(Some(UNIT.into()))),
        [Effect::ResumeGame]
    );
    Ok(())
}

#[test]
fn a_game_resumes_in_front_under_the_menu() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(5, UNIT);
    console.press(Action::Accept);
    assert_eq!(
        console.press(Action::Quick),
        [Effect::MapMenu, Effect::ReadConsole, Effect::ReadSession]
    );
    assert_eq!(
        console.input(Input::Foreground(Some(UNIT.into()))),
        [Effect::ResumeGame]
    );
    assert_eq!(console.screen(), &menu_over_game());
    Ok(())
}

#[test]
fn resuming_before_home_is_in_front_keeps_the_menu_until_the_game_is() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(5, UNIT);
    console.press(Action::Quick);
    console.press(Action::Guide);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::ShowGame {
            instance: UNIT.into()
        }]
    );
    assert_eq!(console.input(Input::Foreground(None)), []);
    assert_eq!(
        console.input(Input::Foreground(Some(UNIT.into()))),
        [Effect::ResumeGame, Effect::UnmapMenu]
    );
    Ok(())
}

/// The discs numbered `numbers`, the one at `current` in the drive.
fn drive(numbers: &[u32], current: usize) -> Discs {
    Discs {
        numbers: numbers.to_vec(),
        current,
        failed: false,
    }
}

/// Discs 1 and 3 of game 3, in front, the first one in the drive.
fn playing_two_discs() -> Result<Console, InvalidGameId> {
    let mut console = Console::new(20)?;
    console.play(3, UNIT);
    console.input(Input::Discs(drive(&[1, 3], 0)));
    Ok(console)
}

#[test]
fn the_menu_offers_other_discs_only_over_a_game_that_has_some() -> TestResult {
    let offers = |console: &Console| {
        console
            .shell
            .menu_entries()
            .contains(&MenuEntry::ChangeDisc)
    };
    let mut console = playing_two_discs()?;
    console.press(Action::Quick);
    assert_eq!(console.screen(), &menu_over_game());
    assert!(offers(&console));

    console.input(Input::Discs(drive(&[1], 0)));
    assert!(!offers(&console));
    console.input(Input::Discs(drive(&[1, 3], 0)));
    console.press(Action::Quick);

    console.press(Action::Guide);
    console.input(Input::Foreground(None));
    console.press(Action::Quick);
    assert_eq!(console.screen(), &menu_over_home());
    assert!(!offers(&console), "the game is not in front");
    Ok(())
}

#[test]
fn another_disc_goes_in_and_the_game_goes_on() -> TestResult {
    let mut console = playing_two_discs()?;
    console.press(Action::Quick);
    assert_eq!(console.choose(MenuEntry::ChangeDisc), []);
    assert_eq!(console.shell.disc_menu(), Some(0));
    assert_eq!(
        console.press(Action::Up),
        [Effect::Boundary(Some(Direction::Up))]
    );
    assert_eq!(console.press(Action::Down), []);
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    let effects = console.press(Action::Accept);
    assert!(effects.contains(&Effect::ChangeDisc(1)), "{effects:?}");
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(console.shell.disc_menu(), None);

    console.input(Input::Discs(drive(&[1, 3], 1)));
    console.press(Action::Quick);
    console.choose(MenuEntry::ChangeDisc);
    assert_eq!(console.shell.disc_menu(), Some(1));
    Ok(())
}

#[test]
fn the_disc_in_the_drive_and_back_lead_back_to_the_menu() -> TestResult {
    let mut console = playing_two_discs()?;
    console.press(Action::Quick);
    for action in [Action::Accept, Action::Back] {
        console.choose(MenuEntry::ChangeDisc);
        assert_eq!(console.press(action), []);
        assert_eq!(console.shell.disc_menu(), None);
        assert_eq!(console.screen(), &menu_over_game());
        assert_eq!(console.shell.menu_entry(), Some(MenuEntry::ChangeDisc));
    }
    Ok(())
}

#[test]
fn a_disc_that_cannot_go_in_is_told_and_can_be_put_in_again() -> TestResult {
    let mut console = playing_two_discs()?;
    let failed = Discs {
        failed: true,
        ..drive(&[1, 3], 0)
    };
    console.input(Input::Discs(drive(&[1, 3], 1)));
    console.input(Input::Discs(failed.clone()));
    assert_eq!(console.notices(), [(NoticeKind::DiscNotChanged, 3)]);
    console.wait(FAILURE_MS);
    console.input(Input::Discs(failed));
    assert_eq!(console.notices(), [], "it was told");

    console.press(Action::Quick);
    console.choose(MenuEntry::ChangeDisc);
    let effects = console.press(Action::Accept);
    assert!(effects.contains(&Effect::ChangeDisc(0)), "{effects:?}");

    console.input(Input::DiscNotTaken);
    assert_eq!(console.notices(), [(NoticeKind::DiscNotChanged, 3)]);
    Ok(())
}

#[test]
fn the_discs_told_before_a_recovered_game_is_adopted_are_offered_then() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, recovered(false));
    shell.handle(0, Input::GameMapped(UNIT.into()));
    shell.handle(0, Input::Discs(drive(&[1, 3], 0)));
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    shell.handle(0, Input::Pressed(Action::Quick));
    assert_eq!(shell.screen(), &menu_over_game());
    assert!(shell.menu_entries().contains(&MenuEntry::ChangeDisc));
    Ok(())
}

#[test]
fn the_list_of_discs_closes_with_its_game() -> TestResult {
    let mut console = playing_two_discs()?;
    console.press(Action::Quick);
    console.choose(MenuEntry::ChangeDisc);
    console.exit(Exit::Normal, UNIT);
    assert_eq!(console.shell.disc_menu(), None);
    assert_eq!(console.screen(), &menu_over_home());
    console.press(Action::Quick);

    console.play(4, OTHER_UNIT);
    console.press(Action::Quick);
    assert!(
        !console
            .shell
            .menu_entries()
            .contains(&MenuEntry::ChangeDisc)
    );
    Ok(())
}

#[test]
fn closing_from_the_menu_shows_home_then_stops_the_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(1, OTHER_UNIT);
    console.exit(Exit::Normal, OTHER_UNIT);
    console.play(3, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.screen(),
        &Screen::QuickAccess {
            over: MenuOver::Game,
            dialog: Some(Dialog {
                confirm: Confirm::Close,
                focus: DialogButton::Cancel
            })
        }
    );
    assert_eq!(
        console.press(Action::Left),
        [Effect::Boundary(Some(Direction::Left))]
    );
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.suspended_game(), None);
    assert_eq!(
        console.input(Input::Foreground(None)),
        [Effect::StopGame, Effect::UnmapMenu]
    );
    assert_eq!(console.end(Exit::Normal), []);
    assert_eq!(console.shell.session_game(), None);
    assert_eq!(console.recent()[..2], [3, 1]);
    assert_eq!(
        console.shell.home().recent_focus,
        0,
        "focused where the closed game was"
    );
    assert_eq!(console.notices(), []);
    Ok(())
}

#[test]
fn the_close_dialog_over_the_menu_goes_back_or_closes_with_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::CloseGame));
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Accept), [], "Cancel is focused");
    assert_eq!(console.screen(), &menu_over_game());
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Quick), [Effect::UnmapMenu]);
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn playing_another_game_asks_then_closes_the_suspended_one() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.focus_in_library(4);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.screen(),
        &Screen::Home {
            options: None,
            dialog: Some(Dialog {
                confirm: Confirm::Switch { to: 4 },
                focus: DialogButton::Cancel
            })
        }
    );
    assert_eq!(console.press(Action::Accept), [], "Cancel");
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.home().view, HomeView::Library);

    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Right),
        [Effect::Boundary(Some(Direction::Right))]
    );
    assert_eq!(console.press(Action::Accept), [Effect::StopGame]);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch { game: 4, .. })
    ));
    assert_eq!(console.end(Exit::Normal), [Effect::StartGame { game: 4 }]);
    assert_eq!(console.notices(), []);
    Ok(())
}

#[test]
fn home_over_the_switch_dialog_opens_the_menu_and_gives_the_dialog_back() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.focus_in_library(4);
    console.press(Action::Accept);
    console.press(Action::Right);
    let switch = Some(Dialog {
        confirm: Confirm::Switch { to: 4 },
        focus: DialogButton::Confirm,
    });
    assert_eq!(
        console.press(Action::Quick),
        [Effect::MapMenu, Effect::ReadConsole]
    );
    assert_eq!(
        console.screen(),
        &Screen::QuickAccess {
            over: MenuOver::Home {
                options: None,
                dialog: switch
            },
            dialog: None,
        }
    );
    assert!(console.offers_close());
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    assert_eq!(
        console.screen(),
        &Screen::Home {
            options: None,
            dialog: switch
        }
    );
    Ok(())
}

#[test]
fn closing_from_the_menu_over_home_stops_the_game_and_home_stays() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(3, UNIT);
    console.focus_in_library(7);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StopGame, Effect::UnmapMenu]
    );
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.home().view, HomeView::Library);
    assert_eq!(
        console.exit(Exit::Crashed(Termination::Signal(9)), UNIT),
        []
    );
    assert_eq!(console.notices(), [], "a requested close is silent");
    Ok(())
}

#[test]
fn home_in_the_close_dialog_over_the_menu_over_home_closes_both() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(3, UNIT);
    console.press(Action::Quick);
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Quick), [Effect::UnmapMenu]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.suspended_game(), Some(3));
    Ok(())
}

#[test]
fn a_game_that_ends_under_the_menu_over_home_leaves_it_open() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(3, UNIT);
    console.press(Action::Quick);
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(
        console.exit(Exit::Crashed(Termination::Signal(9)), UNIT),
        [Effect::MapNotices]
    );
    assert_eq!(
        console.screen(),
        &Screen::QuickAccess {
            over: MenuOver::Home {
                options: None,
                dialog: None
            },
            dialog: None,
        }
    );
    assert!(!console.offers_close());
    assert_eq!(console.notices(), [(NoticeKind::Crashed, 3)]);
    Ok(())
}

#[test]
fn a_suspended_game_that_ends_by_itself_leaves_the_screen_and_its_focus() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(3, UNIT);
    console.presses(Action::Right, 4);
    let focused = console.recent()[4];
    assert_eq!(
        console.input(Input::GameExited(Exit::Crashed(Termination::Signal(9)))),
        [Effect::MapNotices]
    );
    assert_ne!(console.recent()[0], 3, "its session was not recorded");
    assert_eq!(
        console.recent()[console.shell.home().recent_focus],
        focused,
        "focus stays on the game, not on its place"
    );
    assert_eq!(console.shell.suspended_game(), None);
    assert_eq!(console.notices(), [(NoticeKind::Crashed, 3)]);
    Ok(())
}

#[test]
fn the_switch_dialog_closes_without_acting_when_its_game_ends() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(3, UNIT);
    console.focus_in_library(6);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert!(matches!(
        console.screen(),
        Screen::Home {
            dialog: Some(_),
            ..
        }
    ));
    assert_eq!(console.exit(Exit::Normal, UNIT), []);
    assert_eq!(console.screen(), &home());
    assert_eq!(
        (
            console.shell.home().view,
            console.shell.home().library_focus
        ),
        (HomeView::Library, 6)
    );
    assert_eq!(console.notices(), []);
    Ok(())
}

#[test]
fn a_game_chosen_while_another_closes_starts_once_it_has_ended() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Accept);
    console.focus_in_library(6);
    assert_eq!(console.press(Action::Accept), []);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch { game: 6, .. })
    ));
    assert_eq!(
        console.input(Input::Foreground(None)),
        [Effect::StopGame, Effect::UnmapMenu]
    );
    assert_eq!(console.end(Exit::Normal), [Effect::StartGame { game: 6 }]);
    Ok(())
}

#[test]
fn an_unrequested_end_during_play_returns_home_with_its_notice() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(2, UNIT);
    assert_eq!(
        console.exit(Exit::Crashed(Termination::Signal(11)), UNIT),
        [Effect::MapNotices],
        "the compositor brings home back when the game disconnects"
    );
    assert_eq!(console.screen(), &home());
    assert_eq!(console.notices(), [(NoticeKind::Crashed, 2)]);

    console.play(3, UNIT);
    console.press(Action::Quick);
    assert_eq!(console.exit(Exit::DisplayLost, UNIT), []);
    assert_eq!(
        console.screen(),
        &Screen::QuickAccess {
            over: MenuOver::Home {
                options: None,
                dialog: None
            },
            dialog: None
        },
        "quick access stays, over home"
    );
    assert_eq!(console.notices()[0], (NoticeKind::DisplayLost, 3));
    console.press(Action::Back);

    console.play(4, UNIT);
    console.input(Input::GameLost);
    console.input(Input::Foreground(None));
    console.input(Input::GameGone(UNIT.into()));
    assert_eq!(console.notices()[0], (NoticeKind::Crashed, 4));

    console.play(5, UNIT);
    console.exit(Exit::Normal, UNIT);
    assert_eq!(console.notices().len(), MAX_NOTICES);
    assert_eq!(
        console.notices()[0],
        (NoticeKind::Crashed, 4),
        "a normal end has none"
    );
    Ok(())
}

#[test]
fn a_crash_while_closing_is_silent() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Accept);
    console.input(Input::Foreground(None));
    console.end(Exit::Crashed(Termination::Signal(9)));
    assert_eq!(console.notices(), []);
    Ok(())
}

#[test]
fn notices_last_six_seconds() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.end(Exit::GpuFailed);
    assert_eq!(console.notices(), [(NoticeKind::DisplayFailed, 0)]);
    console.press(Action::Right);
    assert_eq!(console.notices().len(), 1, "a press does not dismiss it");
    assert_eq!(
        console.shell.next_deadline_ms(),
        Some(console.now + FAILURE_MS)
    );
    console.wait(FAILURE_MS - 1);
    assert_eq!(console.notices().len(), 1);
    assert_eq!(console.wait(1), [Effect::UnmapNotices]);
    assert_eq!(console.notices(), []);
    assert_eq!(console.shell.next_deadline_ms(), None);
    Ok(())
}

const NOT_SAVED: NoticeKind = NoticeKind::NotSaved(SaveError::NoSpace);

#[test]
fn failing_saves_are_told_at_most_every_five_minutes_of_play() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(3, UNIT);
    console.input(Input::SaveError(None));
    assert_eq!(console.notices(), []);
    let failing = Input::SaveError(Some(SaveError::NoSpace));
    console.input(failing.clone());
    let told = console.now;
    assert_eq!(console.notices(), [(NOT_SAVED, 3)]);
    assert_eq!(console.shell.save_error(), Some(SaveError::NoSpace));

    console.wait(FAILURE_MS);
    console.input(Input::SaveError(None));
    assert_eq!(console.shell.save_error(), None);
    console.input(failing);
    assert_eq!(console.notices(), [], "it was told a moment ago");
    console.wait(told + SAVE_ERROR_EVERY_MS - console.now - 1);
    assert_eq!(console.notices(), []);
    console.wait(1);
    assert_eq!(console.notices(), [(NOT_SAVED, 3)]);

    console.wait(FAILURE_MS);
    console.input(Input::SaveError(None));
    console.wait(2 * SAVE_ERROR_EVERY_MS);
    assert_eq!(console.notices(), [], "its saves reach the storage again");
    Ok(())
}

#[test]
fn a_save_that_fails_as_the_game_is_suspended_is_told_over_home_once() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(3, UNIT);
    console.input(Input::SaveError(Some(SaveError::NoSpace)));
    assert_eq!(console.notices(), [(NOT_SAVED, 3)]);
    console.wait(FAILURE_MS);
    let shown = console.notices();
    console.wait(SAVE_ERROR_EVERY_MS);
    assert_eq!((shown, console.notices()), (vec![], vec![]));

    console.press(Action::Accept);
    console.input(Input::Foreground(Some(UNIT.into())));
    assert_eq!(console.screen(), &Screen::Playing);
    console.wait(SAVE_ERROR_EVERY_MS - 1);
    assert_eq!(console.notices(), [], "it had no time to save again");
    console.wait(1);
    assert_eq!(console.notices(), [(NOT_SAVED, 3)]);
    Ok(())
}

#[test]
fn a_game_closed_without_its_save_written_says_so() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(3, UNIT);
    console.input(Input::SaveError(Some(SaveError::NoSpace)));
    console.wait(FAILURE_MS);
    console.focus_in_library(7);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert!(console.press(Action::Accept).contains(&Effect::StopGame));
    console.exit(Exit::SaveFailed, UNIT);
    assert_eq!(console.notices(), [(NoticeKind::ClosedUnsaved, 3)]);
    assert_eq!(console.shell.save_error(), None);

    console.play(5, OTHER_UNIT);
    assert_eq!(console.shell.save_error(), None);
    console.input(Input::SaveError(Some(SaveError::NoSpace)));
    assert!(console.notices().contains(&(NOT_SAVED, 5)));
    Ok(())
}

#[test]
fn a_crash_promises_the_last_save_only_if_it_was_written() -> TestResult {
    let crash = Exit::Crashed(Termination::Signal(11));
    for (error, told) in [
        (None, NoticeKind::Crashed),
        (Some(SaveError::Failed), NoticeKind::CrashedUnsaved),
    ] {
        let mut console = Console::new(20)?;
        console.play(3, UNIT);
        console.input(Input::SaveError(error));
        console.exit(crash, UNIT);
        assert_eq!(console.notices(), [(told, 3)]);
    }
    Ok(())
}

#[test]
fn a_save_that_fails_before_a_recovered_game_is_adopted_is_told_then() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, recovered(false));
    shell.handle(0, Input::GameMapped(UNIT.into()));
    shell.handle(0, Input::SaveError(Some(SaveError::NoSpace)));
    assert_eq!(shell.notices(), []);
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    let kinds: Vec<_> = shell.notices().iter().map(|notice| &notice.kind).collect();
    assert_eq!(kinds, [&NOT_SAVED]);
    Ok(())
}

#[test]
fn a_game_that_disconnects_under_the_menu_leaves_the_menu_over_home() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    assert_eq!(console.input(Input::GameGone(UNIT.into())), []);
    assert_eq!(console.input(Input::Foreground(None)), []);
    assert_eq!(console.screen(), &menu_over_home());
    assert!(!console.offers_close());
    console.wait(GONE_GRACE_MS - 1);
    assert_eq!(
        console.end(Exit::Crashed(Termination::Signal(11))),
        [Effect::MapNotices]
    );
    assert_eq!(
        console.notices(),
        [(NoticeKind::Crashed, 0)],
        "the game ended by itself"
    );
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn a_game_that_quits_has_no_notice() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    assert_eq!(console.input(Input::GameGone(UNIT.into())), []);
    assert_eq!(console.input(Input::Foreground(None)), []);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.end(Exit::Normal), []);
    assert_eq!(console.notices(), []);
    assert_eq!(console.wait(GONE_GRACE_MS), []);
    Ok(())
}

#[test]
fn a_game_lost_track_of_during_play_brings_home_to_the_front() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    assert_eq!(
        console.input(Input::GameLost),
        [Effect::ShowHome, Effect::MapNotices]
    );
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.session_game(), None);
    assert_eq!(console.notices(), [(NoticeKind::Crashed, 0)]);
    assert_eq!(console.input(Input::Foreground(None)), []);

    console.input(Input::GameGone(UNIT.into()));
    console.play(1, OTHER_UNIT);
    console.press(Action::Quick);
    assert_eq!(console.input(Input::GameLost), [Effect::ShowHome]);
    assert!(matches!(
        console.screen(),
        Screen::QuickAccess {
            over: MenuOver::Home { .. },
            ..
        }
    ));
    console.input(Input::Foreground(None));
    assert_eq!(console.input(Input::GameLost), [], "no game left");
    Ok(())
}

#[test]
fn a_game_lost_track_of_behind_home_leaves_home_as_it_is() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    assert_eq!(console.input(Input::GameLost), [Effect::MapNotices]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.suspended_game(), None);
    Ok(())
}

#[test]
fn a_game_lost_track_of_before_it_is_resumed_is_not_resumed() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.press(Action::Accept);
    assert_eq!(
        console.input(Input::GameLost),
        [Effect::ShowHome, Effect::MapNotices],
        "the compositor was asked for the game"
    );
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn a_frozen_game_leaves_no_motor_on() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    assert_eq!(console.input(Input::GameFrozen), [Effect::StopVibration]);
    Ok(())
}

#[test]
fn a_failed_pause_shows_home_under_the_menu_and_stops_the_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    assert_eq!(
        console.input(Input::GameEffectFailed),
        [Effect::ShowHome, Effect::StopGame]
    );
    assert_eq!(console.screen(), &menu_over_home(), "the menu stays open");
    assert!(!console.offers_close());
    assert_eq!(
        console.input(Input::GameEffectFailed),
        [],
        "already closing"
    );
    assert_eq!(console.input(Input::Foreground(None)), []);
    assert_eq!(
        console.end(Exit::Crashed(Termination::Signal(9))),
        [Effect::MapNotices]
    );
    assert_eq!(console.notices(), [(NoticeKind::Unresponsive, 0)]);
    Ok(())
}

#[test]
fn a_pause_that_fails_once_home_was_chosen_leaves_home_as_it_is() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.focus_in_library(8);
    assert_eq!(console.input(Input::GameEffectFailed), [Effect::StopGame]);
    assert_eq!(console.screen(), &home());
    assert_eq!(
        (
            console.shell.home().view,
            console.shell.home().library_focus
        ),
        (HomeView::Library, 8)
    );
    assert_eq!(console.shell.suspended_game(), None);
    console.end(Exit::Normal);
    assert_eq!(console.notices(), [(NoticeKind::Unresponsive, 0)]);
    Ok(())
}

#[test]
fn a_game_that_cannot_save_ends_instead_of_pausing() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    assert_eq!(
        console.press(Action::Guide),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_eq!(console.exit(Exit::SaveFailed, UNIT), [Effect::MapNotices]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.suspended_game(), None);
    assert_eq!(console.notices(), [(NoticeKind::SaveFailed, 0)]);
    assert_eq!(console.input(Input::Foreground(None)), []);
    Ok(())
}

#[test]
fn a_failed_resume_from_home_stops_the_game_without_showing_home_again() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.press(Action::Accept);
    console.input(Input::Foreground(Some(UNIT.into())));
    assert_eq!(
        console.input(Input::GameEffectFailed),
        [Effect::ShowHome, Effect::StopGame]
    );
    console.input(Input::Foreground(None));
    assert_eq!(
        console.input(Input::GameEffectFailed),
        [],
        "only one failure per game"
    );
    Ok(())
}

#[test]
fn a_failed_stop_keeps_the_game_suspended() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.focus_in_library(4);
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Accept);
    assert_eq!(
        console.input(Input::GameStopFailed),
        [Effect::PauseGame, Effect::MapNotices],
        "the stop may have thawed it"
    );
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.suspended_game(), Some(0));
    assert_eq!(console.notices(), [(NoticeKind::CloseFailed, 0)]);
    Ok(())
}

#[test]
fn a_failed_stop_moves_nothing_and_gives_the_menu_its_entries_back() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_eq!(
        console.input(Input::Foreground(None)),
        [Effect::StopGame, Effect::UnmapMenu]
    );
    console.press(Action::Quick);
    assert!(!console.offers_close());
    assert_eq!(
        console.input(Input::GameStopFailed),
        [Effect::PauseGame, Effect::MapNotices]
    );
    assert_eq!(console.screen(), &menu_over_home());
    assert_eq!(console.notices(), [(NoticeKind::CloseFailed, 0)]);
    assert!(console.offers_close());
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Volume));
    Ok(())
}

#[test]
fn a_game_with_nothing_to_resume_is_killed_when_its_stop_fails() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::Foreground(None));
    assert_eq!(console.input(Input::GameStopFailed), [Effect::KillGame]);
    assert_eq!(console.shell.suspended_game(), None);
    console.exit(Exit::Crashed(Termination::Signal(9)), UNIT);
    assert_eq!(console.notices(), [(NoticeKind::DisplayFailed, 0)]);

    console.focus_in_library(1);
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: OTHER_UNIT.into(),
    });
    console.wait(SPINNER_AFTER_MS);
    assert_eq!(console.press(Action::Back), [Effect::StopGame]);
    assert_eq!(
        console.input(Input::GameStopFailed),
        [Effect::KillGame],
        "a cancelled launch"
    );
    Ok(())
}

#[test]
fn an_accept_meant_for_the_game_that_ended_does_not_start_it_again() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.exit(Exit::Normal, UNIT);
    console.now += ACCEPT_SWALLOW_MS - 1;
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.screen(), &home());
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }],
        "only the first"
    );
    Ok(())
}

#[test]
fn an_accept_acts_at_once_when_the_end_of_a_game_does_not_change_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.presses(Action::Right, ROW_SLOTS);
    console.exit(Exit::Normal, UNIT);
    console.press(Action::Accept);
    assert_eq!(console.shell.home().view, HomeView::Library);
    Ok(())
}

#[test]
fn a_launch_fails_when_the_game_before_it_does_not_end() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.focus_in_library(4);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::StopGame]);
    assert_eq!(console.wait(CLOSING_WAIT_MS - 1), []);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch { game: 4, .. })
    ));
    assert_eq!(console.wait(1), [Effect::MapNotices]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.notices(), [(NoticeKind::StartFailed, 4)]);
    assert_eq!(console.exit(Exit::Normal, UNIT), [], "nothing starts");
    Ok(())
}

#[test]
fn the_end_of_a_game_while_asleep_waits_for_the_wake() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::GoingToSleep);
    assert_eq!(console.input(Input::GameEffectFailed), []);
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(
        console.input(Input::Woke),
        [
            Effect::TakeInhibitor,
            Effect::ReadConsole,
            Effect::ShowHome,
            Effect::StopGame
        ]
    );
    assert_eq!(console.screen(), &home());

    console.input(Input::Foreground(None));
    console.exit(Exit::Normal, UNIT);
    console.press(Action::Back);
    console.settle();
    console.press(Action::Back);
    console.play(1, OTHER_UNIT);
    console.input(Input::GameGone(OTHER_UNIT.into()));
    console.input(Input::GoingToSleep);
    assert_eq!(console.shell.next_deadline_ms(), None);
    console.now += GONE_GRACE_MS;
    assert_eq!(console.input(Input::Tick), []);
    console.input(Input::Woke);
    assert_eq!(console.wait(0), [Effect::StopGame]);
    Ok(())
}

#[test]
fn a_sleep_over_the_menu_leads_back_to_the_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.choose(MenuEntry::CloseGame);
    assert_eq!(
        console.input(Input::GoingToSleep),
        [
            Effect::PauseGame,
            Effect::ReleaseInhibitor,
            Effect::UnmapMenu
        ]
    );
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(
        console.input(Input::Woke),
        [
            Effect::TakeInhibitor,
            Effect::ReadConsole,
            Effect::ResumeGame
        ]
    );
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn a_game_that_ends_during_the_sleep_does_not_resume() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::GoingToSleep);
    console.input(Input::GameExited(Exit::Crashed(Termination::Unknown)));
    let woke = console.input(Input::Woke);
    assert!(!woke.contains(&Effect::ResumeGame));
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn a_game_on_its_way_to_the_front_at_the_sleep_resumes_once_there() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(5, UNIT);
    console.press(Action::Accept);
    assert_eq!(
        console.input(Input::GoingToSleep),
        [Effect::ReleaseInhibitor],
        "it is still paused"
    );
    assert_eq!(
        console.input(Input::Woke),
        [Effect::TakeInhibitor, Effect::ReadConsole]
    );
    assert_eq!(
        console.input(Input::Foreground(Some(UNIT.into()))),
        [Effect::ResumeGame]
    );
    Ok(())
}

#[test]
fn the_power_key_only_asks_for_sleep() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    assert_eq!(console.input(Input::PowerKey { pressed: true }), []);
    console.now += 300;
    assert_eq!(
        console.input(Input::PowerKey { pressed: false }),
        [Effect::Request(PowerRequest::Sleep)]
    );
    assert_eq!(console.screen(), &Screen::Playing, "sleep has not begun");

    assert_eq!(
        console.input(Input::PowerKey { pressed: false }),
        [],
        "a release without its press"
    );
    Ok(())
}

#[test]
fn sleep_pauses_the_game_until_the_wake() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.exit(Exit::Crashed(Termination::Unknown), UNIT);
    console.play(1, UNIT);
    assert_eq!(console.notices().len(), 1);
    assert_eq!(
        console.input(Input::GoingToSleep),
        [
            Effect::PauseGame,
            Effect::ReleaseInhibitor,
            Effect::UnmapNotices
        ]
    );
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(console.notices(), [], "notices are withdrawn");
    assert_eq!(
        console.input(Input::Woke),
        [
            Effect::TakeInhibitor,
            Effect::ReadConsole,
            Effect::ResumeGame
        ]
    );
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn sleep_cancels_a_launch_and_leaves_home_as_it_is() -> TestResult {
    let mut console = Console::new(20)?;
    assert_eq!(
        console.input(Input::GoingToSleep),
        [Effect::ReleaseInhibitor]
    );
    assert_eq!(console.screen(), &home());
    console.input(Input::Woke);
    console.now += WAKE_SWALLOW_MS;

    console.focus_in_library(3);
    console.press(Action::Accept);
    assert_eq!(
        console.input(Input::GoingToSleep),
        [Effect::StopGame, Effect::ReleaseInhibitor]
    );
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn sleep_closes_the_layers_over_home() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(4, UNIT);
    console.press(Action::Right);
    console.press(Action::Accept);
    assert!(matches!(
        console.screen(),
        Screen::Home {
            dialog: Some(_),
            ..
        }
    ));
    console.press(Action::Quick);
    assert_eq!(
        console.input(Input::GoingToSleep),
        [Effect::ReleaseInhibitor, Effect::UnmapMenu]
    );
    assert_eq!(console.screen(), &home(), "the menu and the dialog closed");
    assert_eq!(console.shell.home().recent_focus, 1, "focus as it was");
    Ok(())
}

#[test]
fn the_menu_over_the_spinner_lets_the_launch_go_on() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(2);
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.wait(SPINNER_AFTER_MS);
    assert_eq!(
        console.press(Action::Quick),
        [Effect::MapMenu, Effect::ReadConsole]
    );
    assert_eq!(
        console.screen(),
        &Screen::QuickAccess {
            over: MenuOver::Launching(Launch {
                game: 2,
                spinner: Spinner::Shown,
                behind_home: false,
            }),
            dialog: None
        }
    );
    assert_eq!(console.shell.spinner_game(), Some(2));
    assert!(!console.offers_close(), "no game is open yet");
    assert_eq!(
        console.input(Input::GameMapped(UNIT.into())),
        [
            Effect::ShowGame {
                instance: UNIT.into()
            },
            Effect::GameShown
        ],
        "the game starts under the menu"
    );
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Volume));
    Ok(())
}

#[test]
fn a_launch_that_fails_under_the_menu_leaves_the_menu_over_its_screen() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(2);
    console.press(Action::Accept);
    console.wait(SPINNER_AFTER_MS);
    console.press(Action::Quick);
    console.input(Input::GameStartFailed(None));
    assert_eq!(
        console.screen(),
        &Screen::QuickAccess {
            over: MenuOver::Home {
                options: None,
                dialog: None
            },
            dialog: None
        }
    );
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    assert_eq!(
        (
            console.shell.home().view,
            console.shell.home().library_focus
        ),
        (HomeView::Library, 2),
        "the library that launched it, the tile focused"
    );
    Ok(())
}

#[test]
fn home_during_a_launch_that_fails_is_dropped() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(2);
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Guide), []);
    assert_eq!(
        console.input(Input::GameStartFailed(None)),
        [Effect::MapNotices]
    );
    assert_eq!(console.screen(), &home());
    assert_eq!(console.notices(), [(NoticeKind::StartFailed, 2)]);
    assert_eq!(
        (
            console.shell.home().view,
            console.shell.home().library_focus
        ),
        (HomeView::Library, 2),
        "the library that launched it, the tile focused"
    );
    assert_eq!(console.wait(SPINNER_AFTER_MS), [], "no spinner follows");
    Ok(())
}

#[test]
fn a_launch_cancelled_from_the_library_returns_to_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(8);
    console.press(Action::Accept);
    console.wait(SPINNER_AFTER_MS);
    assert_eq!(console.press(Action::Back), [Effect::StopGame]);
    assert_eq!(console.screen(), &home());
    assert_eq!(
        (
            console.shell.home().view,
            console.shell.home().library_focus
        ),
        (HomeView::Library, 8)
    );
    Ok(())
}

#[test]
fn a_game_chosen_again_while_it_closes_launches_once_it_has_ended() -> TestResult {
    let mut console = Console::new(20)?;
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.wait(SPINNER_AFTER_MS);
    console.press(Action::Back);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.end(Exit::Normal), [Effect::StartGame { game: 0 }]);
    assert!(
        matches!(console.screen(), Screen::Launching(Launch { game: 0, .. })),
        "the new launch goes on"
    );
    Ok(())
}

#[test]
fn home_wakes_the_console_without_acting() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::GoingToSleep);
    console.press(Action::Back);
    assert_eq!(console.screen(), &Screen::Playing, "asleep, nothing acts");
    console.now += 10_000;
    console.input(Input::Woke);
    console.now += 300;
    assert_eq!(console.input(Input::Pressed(Action::Guide)), []);
    assert_eq!(
        console.wait(2 * HOME_HOLD_MS),
        [],
        "the press that woke, held or not"
    );
    assert_eq!(console.input(Input::Released(Action::Guide)), []);
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(
        console.press(Action::Guide),
        [Effect::PauseGame, Effect::ShowHome]
    );
    Ok(())
}

#[test]
fn the_power_key_wakes_the_console_without_sleeping_again() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::PowerKey { pressed: true });
    console.input(Input::PowerKey { pressed: false });
    console.input(Input::GoingToSleep);
    console.input(Input::Woke);
    assert_eq!(console.input(Input::PowerKey { pressed: true }), []);
    assert_eq!(
        console.input(Input::PowerKey { pressed: false }),
        [],
        "its press was swallowed"
    );
    console.now += WAKE_SWALLOW_MS;
    console.input(Input::PowerKey { pressed: true });
    assert_eq!(
        console.input(Input::PowerKey { pressed: false }),
        [Effect::Request(PowerRequest::Sleep)]
    );
    Ok(())
}

#[test]
fn an_action_late_after_waking_acts() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::GoingToSleep);
    console.input(Input::Woke);
    console.now += WAKE_SWALLOW_MS;
    console.press(Action::Right);
    assert_eq!(console.shell.home().recent_focus, 1);
    Ok(())
}

#[test]
fn a_notice_that_arrives_while_asleep_shows_on_waking() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::GoingToSleep);
    console.exit(Exit::Crashed(Termination::Unknown), UNIT);
    console.wait(FAILURE_MS);
    assert_eq!(console.notices(), [], "it waits for the wake");
    assert_eq!(console.shell.next_deadline_ms(), None);
    assert_eq!(
        console.input(Input::Woke),
        [
            Effect::TakeInhibitor,
            Effect::ReadConsole,
            Effect::TitleChanged { game: 0 },
            Effect::MapNotices
        ]
    );
    assert_eq!(console.notices(), [(NoticeKind::Crashed, 0)]);
    console.wait(FAILURE_MS - 1);
    assert_eq!(
        console.notices(),
        [(NoticeKind::Crashed, 0)],
        "its full time, from the wake"
    );
    assert_eq!(console.wait(1), [Effect::UnmapNotices]);
    Ok(())
}

#[test]
fn a_refused_sleep_shows_its_notice() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::PowerKey { pressed: true });
    console.input(Input::PowerKey { pressed: false });
    assert_eq!(
        console.input(Input::RequestRefused(PowerRequest::Sleep)),
        [Effect::MapNotices]
    );
    let notices: Vec<_> = console
        .shell
        .notices()
        .iter()
        .map(|notice| (&notice.kind, notice.subject))
        .collect();
    assert_eq!(notices, [(&NoticeKind::SleepFailed, Subject::Console)]);
    Ok(())
}

#[test]
fn a_held_direction_stops_when_focus_leaves_the_shell() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.input(Input::Pressed(Action::Down));
    assert!(console.shell.next_deadline_ms().is_some());
    console.input(Input::Pressed(Action::Back));
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(console.shell.next_deadline_ms(), None);
    Ok(())
}

#[test]
fn a_restarted_shell_finds_a_game_still_launching() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    assert_eq!(
        shell.handle(
            100,
            Input::Recovered(Some(RecoveredGame {
                game: 3,
                instance: UNIT.into(),
                paused: false
            }))
        ),
        []
    );
    assert_eq!(
        shell.handle(100, Input::Foreground(None)),
        [Effect::Milestone(Milestone::HomeShown)]
    );
    assert_eq!(
        shell.screen(),
        &Screen::Launching(Launch {
            game: 3,
            spinner: Spinner::Waiting {
                at: 100 + SPINNER_AFTER_MS
            },
            behind_home: false
        }),
        "timers restarted"
    );
    assert_eq!(
        shell.handle(200, Input::GameMapped(UNIT.into())),
        [
            Effect::ShowGame {
                instance: UNIT.into()
            },
            Effect::GameShown,
            Effect::Milestone(Milestone::GameLaunched { game: 3 })
        ]
    );
    Ok(())
}

#[test]
fn a_restarted_shell_watches_a_running_game_in_front() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, Input::GameMapped(UNIT.into()));
    assert_eq!(shell.handle(0, Input::Foreground(Some(UNIT.into()))), []);
    assert_eq!(
        shell.handle(
            0,
            Input::Recovered(Some(RecoveredGame {
                game: 2,
                instance: UNIT.into(),
                paused: false
            }))
        ),
        [Effect::GameShown]
    );
    assert_eq!(shell.screen(), &Screen::Playing);
    assert_eq!(shell.recent().games()[0], 2);
    Ok(())
}

#[test]
fn a_restarted_shell_that_finds_a_game_does_not_repeat_the_first_boot() -> TestResult {
    let mut console = first_boot(Step::Language)?;
    console.input(Input::Foreground(None));
    console.input(Input::GameMapped(UNIT.into()));
    console.input(Input::Recovered(Some(RecoveredGame {
        game: 2,
        instance: UNIT.into(),
        paused: true,
    })));
    assert!(matches!(console.screen(), Screen::Home { .. }));
    assert_eq!(console.first_boot_step(), None);
    Ok(())
}

#[test]
fn a_restarted_shell_resumes_a_paused_game_in_front() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(
        0,
        Input::Recovered(Some(RecoveredGame {
            game: 4,
            instance: UNIT.into(),
            paused: true,
        })),
    );
    shell.handle(0, Input::GameMapped(UNIT.into()));
    assert_eq!(
        shell.handle(0, Input::Foreground(Some(UNIT.into()))),
        [
            Effect::GameShown,
            Effect::ResumeGame,
            Effect::Milestone(Milestone::GameResumed { game: 4 })
        ]
    );
    assert_eq!(shell.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn a_restarted_shell_tells_why_the_game_ended_without_it() -> TestResult {
    for (exit, told) in [
        (Exit::DisplayLost, Some(NoticeKind::DisplayLost)),
        (
            Exit::Crashed(Termination::Signal(11)),
            Some(NoticeKind::CrashedUnwatched),
        ),
        (Exit::Normal, None),
    ] {
        let mut shell = opened(library(10)?, Settings::default());
        shell.handle(0, Input::EndedUnwatched { game: 4, exit });
        let kinds = shell.notices().iter().map(|notice| notice.kind.clone());
        assert_eq!(kinds.collect::<Vec<_>>(), Vec::from_iter(told));
    }
    Ok(())
}

#[test]
fn a_restarted_shell_keeps_a_game_suspended_behind_home() -> TestResult {
    for (paused, effects) in [
        (true, vec![Effect::GameShown]),
        (false, vec![Effect::GameShown, Effect::PauseGame]),
    ] {
        let mut shell = opened(library(10)?, Settings::default());
        shell.handle(0, Input::GameMapped(UNIT.into()));
        shell.handle(0, Input::Foreground(None));
        assert_eq!(
            shell.handle(
                0,
                Input::Recovered(Some(RecoveredGame {
                    game: 1,
                    instance: UNIT.into(),
                    paused
                }))
            ),
            effects
        );
        assert_eq!(shell.screen(), &home());
        assert_eq!(shell.suspended_game(), Some(1));
        assert_eq!(shell.home().recent_focus, 0);
        assert_eq!(shell.recent().games()[0], 1);
    }
    Ok(())
}

#[test]
fn the_grid_follows_the_columns_the_view_lays_out() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::LibraryColumns(5));
    console.open_library();
    console.press(Action::Down);
    assert_eq!(console.shell.home().library_focus, 5);
    Ok(())
}

#[test]
fn no_game_starts_before_the_recovered_one_is_adopted() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(
        0,
        Input::Recovered(Some(RecoveredGame {
            game: 2,
            instance: UNIT.into(),
            paused: true,
        })),
    );
    assert_eq!(shell.handle(0, Input::Pressed(Action::Accept)), []);
    assert_eq!(shell.session_game(), None);
    shell.handle(0, Input::GameMapped(UNIT.into()));
    assert_eq!(
        shell.handle(0, Input::Foreground(None)),
        [Effect::Milestone(Milestone::HomeShown), Effect::GameShown]
    );
    assert_eq!(shell.suspended_game(), Some(2));
    Ok(())
}

#[test]
fn a_recovered_game_that_ends_before_adoption_is_forgotten() -> TestResult {
    for (end, foreground) in [
        (Input::GameExited(Exit::Normal), None),
        (Input::GameLost, Some(UNIT.to_owned())),
    ] {
        let mut shell = opened(library(10)?, Settings::default());
        shell.handle(
            0,
            Input::Recovered(Some(RecoveredGame {
                game: 2,
                instance: UNIT.into(),
                paused: false,
            })),
        );
        shell.handle(0, Input::GameMapped(UNIT.into()));
        shell.handle(0, end);
        shell.handle(0, Input::Foreground(foreground));
        assert_eq!(shell.session_game(), None);
        shell.handle(0, Input::GameGone(UNIT.into()));
        shell.handle(0, Input::Foreground(None));
        assert_eq!(shell.screen(), &home());
        assert_eq!(
            shell.handle(0, Input::Pressed(Action::Accept)),
            [Effect::StartGame { game: 0 }]
        );
    }
    Ok(())
}

#[test]
fn the_menu_over_the_library_leads_home_without_a_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(4);
    console.press(Action::Quick);
    assert_eq!(console.press(Action::Guide), [Effect::UnmapMenu]);
    assert_eq!(console.screen(), &home());
    let home = console.shell.home();
    assert_eq!((home.view, home.recent_focus), (HomeView::Recent, 0));
    Ok(())
}

#[test]
fn an_entry_that_comes_back_does_not_take_the_focus_of_the_menu() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.focus_in_library(4);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StopGame, Effect::UnmapMenu]
    );
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::Sleep);
    console.input(Input::GameStopFailed);
    assert!(console.offers_close());
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Sleep));
    Ok(())
}

#[test]
fn games_start_only_once_recovery_is_done() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, Input::Foreground(None));
    shell.handle(0, Input::Pressed(Action::Right));
    assert_eq!(shell.home().recent_focus, 1, "home answers at once");
    shell.handle(0, Input::Pressed(Action::Left));
    assert_eq!(shell.handle(0, Input::Pressed(Action::Accept)), []);
    assert_eq!(shell.screen(), &home());
    shell.handle(0, Input::Recovered(None));
    assert_eq!(
        shell.handle(0, Input::Pressed(Action::Accept)),
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn home_again_before_home_is_in_front_keeps_the_menu() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(5, UNIT);
    console.press(Action::Quick);
    assert_eq!(
        console.press(Action::Guide),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_eq!(
        console.press(Action::Quick),
        [Effect::ReadConsole],
        "the menu is still mapped"
    );
    assert_eq!(console.input(Input::Foreground(None)), []);
    assert!(matches!(
        console.screen(),
        Screen::QuickAccess {
            over: MenuOver::Home { .. },
            ..
        }
    ));
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    Ok(())
}

#[test]
fn home_again_while_a_closed_game_leaves_keeps_the_menu() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(5, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_eq!(console.press(Action::Quick), [Effect::ReadConsole]);
    assert_eq!(
        console.input(Input::Foreground(None)),
        [Effect::StopGame],
        "the game stops once home is in front; the menu stays"
    );
    assert_eq!(console.end(Exit::Normal), []);
    assert!(matches!(console.screen(), Screen::QuickAccess { .. }));
    assert_eq!(console.press(Action::Quick), [Effect::UnmapMenu]);
    Ok(())
}

#[test]
fn a_game_whose_toplevel_goes_is_stopped_with_a_notice() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(2, UNIT);
    assert_eq!(console.input(Input::GameGone(UNIT.into())), []);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.input(Input::Foreground(None)), []);
    assert_eq!(console.shell.suspended_game(), None);
    assert_eq!(console.recent()[0], 2);
    assert_eq!(console.wait(GONE_GRACE_MS - 1), []);
    assert_eq!(console.wait(1), [Effect::StopGame]);
    assert_eq!(console.end(Exit::Normal), [Effect::MapNotices]);
    assert_eq!(console.notices(), [(NoticeKind::DisplayFailed, 2)]);
    Ok(())
}

#[test]
fn a_game_chosen_again_while_it_stops_without_a_toplevel_launches_anew() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(2, UNIT);
    console.input(Input::GameGone(UNIT.into()));
    console.input(Input::Foreground(None));
    console.settle();
    assert_eq!(console.press(Action::Accept), []);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch { game: 2, .. })
    ));
    assert_eq!(
        console.wait(GONE_GRACE_MS),
        [Effect::StopGame],
        "the launch does not spare the unit"
    );
    assert_eq!(
        console.end(Exit::Normal),
        [Effect::StartGame { game: 2 }, Effect::MapNotices]
    );
    assert_eq!(console.notices(), [(NoticeKind::DisplayFailed, 2)]);
    Ok(())
}

#[test]
fn a_suspended_game_whose_toplevel_goes_is_stopped_where_the_player_is() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(2, UNIT);
    console.focus_in_library(7);
    console.press(Action::Accept);
    assert!(matches!(
        console.screen(),
        Screen::Home {
            dialog: Some(_),
            ..
        }
    ));
    assert_eq!(console.input(Input::GameGone(UNIT.into())), []);
    assert_eq!(console.screen(), &home(), "the switch dialog closes");
    assert_eq!(
        (
            console.shell.home().view,
            console.shell.home().library_focus
        ),
        (HomeView::Library, 7)
    );
    assert_eq!(console.wait(GONE_GRACE_MS), [Effect::StopGame]);
    Ok(())
}

#[test]
fn a_launching_game_that_disconnects_goes_on_until_its_unit_ends() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(2);
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    assert_eq!(console.input(Input::GameGone(UNIT.into())), []);
    assert!(matches!(console.screen(), Screen::Launching(_)));
    console.end(Exit::Normal);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.notices(), [(NoticeKind::StartFailed, 2)]);
    Ok(())
}

#[test]
fn home_shown_by_the_compositor_unasked_stops_the_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(2, UNIT);
    assert_eq!(console.input(Input::Foreground(None)), [Effect::StopGame]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.suspended_game(), None);
    assert_eq!(console.exit(Exit::Normal, UNIT), [Effect::MapNotices]);
    assert_eq!(console.notices(), [(NoticeKind::DisplayFailed, 2)]);

    console.play(3, OTHER_UNIT);
    console.press(Action::Quick);
    assert_eq!(console.input(Input::Foreground(None)), [Effect::StopGame]);
    assert_eq!(console.screen(), &menu_over_home(), "the menu stays open");
    assert!(!console.offers_close());
    Ok(())
}

#[test]
fn home_reported_from_an_earlier_request_does_not_stop_the_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(2, UNIT);
    console.press(Action::Quick);
    assert_eq!(
        console.press(Action::Guide),
        [Effect::PauseGame, Effect::ShowHome]
    );
    console.press(Action::Accept);
    console.press(Action::Quick);
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(
        console.input(Input::Foreground(None)),
        [],
        "the game, asked for since, is still awaited"
    );
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(
        console.input(Input::Foreground(Some(UNIT.into()))),
        [Effect::ResumeGame]
    );
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    Ok(())
}

#[test]
fn a_game_that_goes_before_it_is_resumed_is_stopped_and_not_resumed() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(2, UNIT);
    console.press(Action::Accept);
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(console.input(Input::GameGone(UNIT.into())), []);
    assert_eq!(console.screen(), &home());
    assert_eq!(
        console.input(Input::Foreground(None)),
        [],
        "no resume waits for a game that cannot show"
    );
    assert_eq!(console.wait(GONE_GRACE_MS), [Effect::StopGame]);
    Ok(())
}

#[test]
fn back_on_the_recent_row_answers_in_place() -> TestResult {
    let mut console = Console::new(20)?;
    assert_eq!(console.press(Action::Back), [Effect::Boundary(None)]);
    assert_eq!(console.shell.home().view, HomeView::Recent);
    Ok(())
}

#[test]
fn a_launch_is_cancellable_by_its_own_spinner_only() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(1);
    console.press(Action::Accept);
    console.wait(SPINNER_AFTER_MS);
    assert!(console.shell.launch_cancellable());
    console.press(Action::Back);
    assert!(!console.shell.launch_cancellable());

    console.press(Action::Right);
    console.press(Action::Accept);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch {
            game: 2,
            spinner: Spinner::Waiting { .. },
            ..
        })
    ));
    assert_eq!(console.shell.spinner_game(), Some(1), "still shown");
    assert!(!console.shell.launch_cancellable());
    assert_eq!(console.press(Action::Back), []);
    assert!(matches!(console.screen(), Screen::Launching(_)));

    console.wait(SPINNER_AFTER_MS);
    assert!(console.shell.launch_cancellable());
    console.press(Action::Quick);
    assert!(!console.shell.launch_cancellable(), "under quick access");
    Ok(())
}

#[test]
fn the_spinner_stays_its_minimum_once_shown() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(1);
    console.press(Action::Accept);
    assert_eq!(console.shell.spinner_game(), None);
    console.wait(SPINNER_AFTER_MS);
    assert_eq!(console.shell.spinner_game(), Some(1));
    console.wait(100);
    assert_eq!(console.press(Action::Back), [Effect::StopGame]);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.spinner_game(), Some(1), "still shown");
    assert_eq!(
        console.shell.next_deadline_ms(),
        Some(SPINNER_AFTER_MS + SPINNER_MINIMUM_MS)
    );
    console.wait(SPINNER_MINIMUM_MS - 100);
    assert_eq!(console.shell.spinner_game(), None);
    assert_eq!(console.shell.next_deadline_ms(), None);
    Ok(())
}

#[test]
fn a_direction_held_at_an_edge_schedules_nothing() -> TestResult {
    let mut console = Console::new(20)?;
    console.open_library();
    console.input(Input::Pressed(Action::Left));
    assert_eq!(console.shell.next_deadline_ms(), None);
    console.input(Input::Released(Action::Left));
    console.input(Input::Pressed(Action::Right));
    assert_eq!(
        console.shell.next_deadline_ms(),
        Some(REPEAT_DELAY_MS),
        "a move that can repeat does"
    );
    console.wait(REPEAT_DELAY_MS + 4 * REPEAT_INTERVAL_MS);
    assert_eq!(console.shell.home().library_focus, 5);
    assert_eq!(
        console.shell.next_deadline_ms(),
        None,
        "stopped at the edge"
    );
    Ok(())
}

#[test]
fn home_is_shown_each_time_it_comes_to_the_front() -> TestResult {
    let mut console = Console::new(20)?;
    assert_eq!(console.milestones(), [Milestone::HomeShown], "at startup");
    console.input(Input::Foreground(None));
    assert_eq!(console.milestones(), [], "home was in front already");
    console.suspend(2, UNIT);
    assert_eq!(
        console.milestones(),
        [Milestone::GameLaunched { game: 2 }, Milestone::HomeShown]
    );
    Ok(())
}

#[test]
fn each_launch_and_resume_has_its_milestone_once() -> TestResult {
    let mut console = Console::new(20)?;
    console.milestones();
    console.play(0, UNIT);
    assert_eq!(console.milestones(), [Milestone::GameLaunched { game: 0 }]);

    // The menu leaves the game running.
    console.press(Action::Quick);
    console.press(Action::Back);
    assert_eq!(console.milestones(), []);

    // Home, then A on the suspended game: it resumes once in front.
    console.press(Action::Guide);
    console.input(Input::Foreground(None));
    assert_eq!(console.milestones(), [Milestone::HomeShown]);
    console.press(Action::Accept);
    assert_eq!(console.milestones(), []);
    console.input(Input::Foreground(Some(UNIT.into())));
    assert_eq!(console.milestones(), [Milestone::GameResumed { game: 0 }]);
    Ok(())
}

#[test]
fn a_launch_under_the_menu_still_launches_the_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.focus_in_library(2);
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.press(Action::Quick);
    console.milestones();
    console.input(Input::GameMapped(UNIT.into()));
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(console.milestones(), [Milestone::GameLaunched { game: 2 }]);
    Ok(())
}

#[test]
fn a_resume_cancelled_before_the_game_is_in_front_has_no_milestone() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(2, UNIT);
    console.milestones();
    console.press(Action::Accept);
    console.press(Action::Guide);
    console.input(Input::Foreground(Some(UNIT.into())));
    assert_eq!(console.milestones(), [], "the game stays paused");
    Ok(())
}

#[test]
fn an_adopted_game_is_neither_launched_nor_resumed() -> TestResult {
    let mut console = Console {
        shell: opened(library(10)?, attended()),
        now: 0,
        shown: None,
        sessions: 0,
        milestones: Vec::new(),
        lights: Vec::new(),
    };
    console.input(Input::GameMapped(UNIT.into()));
    console.input(Input::Recovered(Some(RecoveredGame {
        game: 1,
        instance: UNIT.into(),
        paused: false,
    })));
    console.input(Input::Foreground(Some(UNIT.into())));
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(console.milestones(), []);
    Ok(())
}

const PANEL: u32 = 1;
const TELEVISION: u32 = 2;

/// A console with a panel of its own, as at the start of the shell.
fn handheld(len: usize) -> Result<Console, InvalidGameId> {
    Ok(Console::new(len)?.with_panel())
}

impl Console {
    fn with_panel(mut self) -> Self {
        self.input(Input::Display(DisplayEvent::LidClosed(false)));
        self.input(Input::Display(DisplayEvent::Connected(Display {
            id: PANEL,
            connector: "eDP-1".into(),
            built_in: true,
            identity: None,
        })));
        assert_eq!(self.configured(0, &[PANEL], PANEL), []);
        self
    }

    /// `output_configuration`.
    fn configured(&mut self, serial: u32, enabled: &[u32], primary: u32) -> Vec<Effect> {
        self.input(Input::Display(DisplayEvent::Configured {
            serial,
            configuration: Configuration {
                enabled: enabled.to_vec(),
                primary: Some(primary),
            },
        }))
    }

    /// Connects the television, which the compositor leaves off.
    fn connect_television(&mut self) -> Vec<Effect> {
        self.input(Input::Display(DisplayEvent::Connected(Display {
            id: TELEVISION,
            connector: "HDMI-A-1".into(),
            built_in: false,
            identity: Some(Identity {
                make: "Samsung".into(),
                model: "S90".into(),
                serial: String::new(),
            }),
        })));
        self.configured(0, &[PANEL], PANEL)
    }

    /// The television shows the picture alone, and its notice is gone.
    fn dock(&mut self) {
        assert_eq!(
            self.connect_television(),
            [configure(1, &[TELEVISION], TELEVISION)]
        );
        assert_eq!(
            self.configured(1, &[TELEVISION], TELEVISION),
            [Effect::StoreSettings, Effect::MapNotices]
        );
        assert_eq!(self.wait(INFO_MS), [Effect::UnmapNotices]);
    }

    fn display_notices(&self) -> Vec<&NoticeKind> {
        self.shell
            .notices()
            .iter()
            .filter(|notice| notice.subject == Subject::Displays)
            .map(|notice| &notice.kind)
            .collect()
    }
}

fn configure(serial: u32, enabled: &[u32], primary: u32) -> Effect {
    Effect::ConfigureDisplays {
        serial,
        enabled: enabled.to_vec(),
        primary,
    }
}

#[test]
fn a_television_takes_the_picture_during_play_without_a_pause() -> TestResult {
    let mut console = handheld(3)?;
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.input(Input::GameMapped(UNIT.into()));
    console.input(Input::Foreground(Some(UNIT.into())));

    assert_eq!(
        console.connect_television(),
        [configure(1, &[TELEVISION], TELEVISION)]
    );
    assert_eq!(
        console.display_notices(),
        [] as [&NoticeKind; 0],
        "nothing is said before it is done"
    );
    assert_eq!(
        console.configured(1, &[TELEVISION], TELEVISION),
        [Effect::StoreSettings, Effect::MapNotices]
    );
    assert_eq!(
        console.display_notices(),
        [&NoticeKind::NowShowing(DisplayName::Display(
            "Samsung S90".into()
        ))]
    );
    assert_eq!(*console.screen(), Screen::Playing);

    console.input(Input::Display(DisplayEvent::Removed(TELEVISION)));
    assert_eq!(console.configured(0, &[PANEL], PANEL), []);
    assert_eq!(
        console.display_notices(),
        [&NoticeKind::NowShowing(DisplayName::ThisScreen)],
        "the notice changes in place"
    );
    assert_eq!(*console.screen(), Screen::Playing);
    Ok(())
}

#[test]
fn the_screen_row_shows_only_while_there_is_a_choice() -> TestResult {
    let shown = |console: &Console| console.shell.menu_entries().contains(&MenuEntry::Screen);
    let mut console = handheld(3)?;
    console.press(Action::Quick);
    assert!(!shown(&console));
    assert_eq!(console.shell.display_mode(), None);
    console.connect_television();
    assert!(shown(&console));
    console.input(Input::Display(DisplayEvent::LidClosed(true)));
    assert!(!shown(&console));
    console.input(Input::Display(DisplayEvent::LidClosed(false)));
    assert!(shown(&console));
    Ok(())
}

#[test]
fn a_mode_applies_once_the_screen_row_rests() -> TestResult {
    let mut console = handheld(3)?;
    console.dock();
    console.press(Action::Quick);
    console.press(Action::Down);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Screen));

    console.input(Input::Pressed(Action::Right));
    assert_eq!(console.shell.screen_choice(), Some(Mode::ThisScreen));
    assert_eq!(console.wait(displays::REST_MS - 1), []);
    assert_eq!(
        console.shell.screen_choice(),
        Some(Mode::ThisScreen),
        "a held direction does not repeat"
    );
    console.input(Input::Released(Action::Right));
    console.press(Action::Right);
    assert_eq!(console.shell.screen_choice(), Some(Mode::Both));
    assert_eq!(
        console.shell.display_mode(),
        Some(Mode::External),
        "nothing has applied yet"
    );
    assert_eq!(
        console.wait(displays::REST_MS),
        [configure(2, &[PANEL, TELEVISION], TELEVISION)]
    );
    assert_eq!(
        console.configured(2, &[PANEL, TELEVISION], TELEVISION),
        [Effect::StoreSettings]
    );
    assert_eq!(console.shell.display_mode(), Some(Mode::Both));
    assert_eq!(
        console.display_notices(),
        [] as [&NoticeKind; 0],
        "the player chose it"
    );
    Ok(())
}

#[test]
fn a_mode_applies_at_once_when_the_menu_closes() -> TestResult {
    let mut console = handheld(3)?;
    console.dock();
    console.press(Action::Quick);
    console.press(Action::Down);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Back),
        [configure(2, &[PANEL], PANEL), Effect::UnmapMenu]
    );
    Ok(())
}

#[test]
fn sleep_drops_a_mode_that_has_not_applied() -> TestResult {
    let mut console = handheld(3)?;
    console.dock();
    console.press(Action::Quick);
    console.press(Action::Down);
    console.press(Action::Right);
    assert_eq!(
        console.input(Input::GoingToSleep),
        [Effect::ReleaseInhibitor, Effect::UnmapMenu]
    );
    assert_eq!(console.shell.screen_choice(), Some(Mode::External));
    Ok(())
}

#[test]
fn a_refused_mode_says_so_and_the_row_shows_the_one_in_effect() -> TestResult {
    let mut console = handheld(3)?;
    console.dock();
    console.press(Action::Quick);
    console.press(Action::Down);
    console.press(Action::Left);
    console.wait(displays::REST_MS);
    assert_eq!(
        console.configured(2, &[TELEVISION], TELEVISION),
        [Effect::MapNotices]
    );
    assert_eq!(console.display_notices(), [&NoticeKind::SwitchFailed]);
    assert_eq!(console.shell.screen_choice(), Some(Mode::External));
    Ok(())
}

#[test]
fn a_television_that_blinks_on_waking_leaves_no_notice() -> TestResult {
    let mut console = handheld(3)?;
    console.dock();
    console.input(Input::GoingToSleep);
    console.input(Input::Display(DisplayEvent::Removed(TELEVISION)));
    console.configured(0, &[PANEL], PANEL);
    console.input(Input::Woke);
    assert_eq!(
        console.display_notices(),
        [&NoticeKind::NowShowing(DisplayName::ThisScreen)]
    );
    assert_eq!(
        console.connect_television(),
        [
            configure(2, &[TELEVISION], TELEVISION),
            Effect::UnmapNotices
        ]
    );
    assert_eq!(console.configured(2, &[TELEVISION], TELEVISION), []);
    Ok(())
}

#[test]
fn the_menu_focuses_the_row_after_a_screen_row_that_goes() -> TestResult {
    let mut console = handheld(3)?;
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.input(Input::GameMapped(UNIT.into()));
    console.input(Input::Foreground(Some(UNIT.into())));
    console.connect_television();
    console.configured(1, &[TELEVISION], TELEVISION);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::Screen);

    console.input(Input::Display(DisplayEvent::Removed(TELEVISION)));
    console.configured(0, &[PANEL], PANEL);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::CloseGame));
    console.press(Action::Accept);
    assert_eq!(
        *console.screen(),
        Screen::MENU_OVER_GAME,
        "an A meant for the row that went does nothing"
    );
    Ok(())
}

#[test]
fn a_display_that_takes_the_picture_during_sleep_is_told_at_the_wake() -> TestResult {
    let mut console = handheld(1)?;
    console.input(Input::GoingToSleep);
    console.connect_television();
    console.configured(1, &[TELEVISION], TELEVISION);
    assert_eq!(console.display_notices(), [] as [&NoticeKind; 0]);
    console.now += 10 * INFO_MS;
    console.input(Input::Woke);
    assert_eq!(
        console.display_notices(),
        [&NoticeKind::NowShowing(DisplayName::Display(
            "Samsung S90".into()
        ))]
    );
    Ok(())
}

fn short_power_press(console: &mut Console) -> Vec<Effect> {
    console.input(Input::PowerKey { pressed: true });
    console.input(Input::PowerKey { pressed: false })
}

#[test]
fn a_row_of_the_menu_that_goes_and_returns_under_the_power_menu_keeps_its_focus() -> TestResult {
    let mut console = handheld(3)?;
    console.input(Input::SleepAvailable(false));
    console.input(Input::Brightness(Some(50)));
    console.press(Action::Quick);
    console.press(Action::Down);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Brightness));
    short_power_press(&mut console);
    console.connect_television();
    console.configured(1, &[TELEVISION], TELEVISION);
    assert!(
        !console
            .shell
            .menu_entries()
            .contains(&MenuEntry::Brightness)
    );
    console.input(Input::Display(DisplayEvent::Removed(TELEVISION)));
    console.configured(0, &[PANEL], PANEL);
    console.press(Action::Back);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Brightness));
    Ok(())
}

/// Opens the power menu from quick access, over home.
fn power_menu_over_home() -> Result<Console, InvalidGameId> {
    let mut console = Console::new(3)?;
    console.press(Action::Quick);
    console.presses(Action::Down, 2);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Sleep));
    Ok(console)
}

#[test]
fn sleep_goes_from_the_menus_when_the_console_cannot_sleep() -> TestResult {
    let mut console = power_menu_over_home()?;
    assert_eq!(
        console.shell.power_rows(),
        [
            PowerRequest::Sleep,
            PowerRequest::Restart,
            PowerRequest::PowerOff
        ]
    );
    console.input(Input::SleepAvailable(false));
    assert_eq!(
        console.shell.power_rows(),
        [PowerRequest::Restart, PowerRequest::PowerOff]
    );
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    assert_eq!(
        console.press(Action::Accept),
        [],
        "an A meant for the row that went does nothing"
    );
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(
        console.shell.menu_entries(),
        [MenuEntry::Volume, MenuEntry::Power]
    );
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Power));
    Ok(())
}

#[test]
fn home_closes_the_power_menu_and_the_menu_under_it() -> TestResult {
    let mut console = power_menu_over_home()?;
    assert_eq!(console.press(Action::Quick), [Effect::UnmapMenu]);
    assert_eq!(console.shell.power_menu(), None);
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn a_menu_waits_for_logind_and_acts_again_after_a_refusal() -> TestResult {
    let mut console = power_menu_over_home()?;
    console.press(Action::Down);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Request(PowerRequest::Restart)]
    );
    assert!(console.shell.request_pending());
    for action in [Action::Accept, Action::Back, Action::Guide, Action::Quick] {
        assert_eq!(console.press(action), []);
    }
    assert_eq!(console.hold_home(), []);
    assert_eq!(short_power_press(&mut console), []);
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));

    assert_eq!(
        console.input(Input::RequestRefused(PowerRequest::Restart)),
        [Effect::MapNotices]
    );
    assert_eq!(console.shell.notices()[0].kind, NoticeKind::RestartFailed);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Request(PowerRequest::Restart)]
    );
    assert_eq!(
        console.input(Input::RequestDropped(PowerRequest::Restart)),
        []
    );
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(console.shell.power_menu(), None);
    Ok(())
}

#[test]
fn the_volume_changes_while_a_menu_waits_for_logind() -> TestResult {
    let mut console = Console::new(3)?;
    let volume = |percent| Volume {
        percent,
        muted: false,
    };
    console.input(Input::Volume(Some(volume(50))));
    console.press(Action::Quick);
    console.press(Action::Down);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Request(PowerRequest::Sleep)]
    );
    console.press(Action::Up);
    assert_eq!(
        console.press(Action::Right),
        [Effect::SetVolume(volume(55))]
    );
    assert_eq!(
        console.shell.volume(),
        Some(volume(50)),
        "shown once it is in effect"
    );
    console.input(Input::Volume(None));
    assert_eq!(
        console.press(Action::Right),
        [Effect::Boundary(Some(Direction::Right))],
        "no output"
    );
    Ok(())
}

#[test]
fn the_brightness_row_shows_while_the_panel_is_on() -> TestResult {
    let mut console = handheld(3)?;
    console.input(Input::Brightness(Some(50)));
    console.press(Action::Quick);
    console.press(Action::Down);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Brightness));
    assert_eq!(console.press(Action::Left), [Effect::SetBrightness(45)]);

    console.connect_television();
    console.configured(1, &[TELEVISION], TELEVISION);
    assert_eq!(console.shell.brightness(), None);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Sleep));
    Ok(())
}

#[test]
fn the_power_key_opens_the_power_menu_where_the_console_cannot_sleep() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::SleepAvailable(false));
    assert_eq!(short_power_press(&mut console), [Effect::ReadConsole]);
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    assert_eq!(console.screen(), &home());
    assert_eq!(console.press(Action::Quick), [Effect::MapMenu]);
    assert_eq!(console.shell.power_menu(), None);
    console.press(Action::Back);

    console.play(0, UNIT);
    assert_eq!(
        short_power_press(&mut console),
        [Effect::MapMenu, Effect::ReadConsole, Effect::ReadSession]
    );
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    console.press(Action::Back);
    assert_eq!(console.screen(), &menu_over_game());
    Ok(())
}

#[test]
fn a_game_that_starts_under_the_power_menu_shows_under_the_menu() -> TestResult {
    let mut console = Console::new(3)?;
    console.input(Input::SleepAvailable(false));
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    short_power_press(&mut console);
    console.input(Input::GameMapped(UNIT.into()));
    console.input(Input::Foreground(Some(UNIT.into())));
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    Ok(())
}

#[test]
fn a_shutdown_stops_the_game_before_it_lets_the_system_go_on() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    assert_eq!(
        console.input(Input::ShuttingDown),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_eq!(console.screen(), &Screen::ShuttingDown);
    assert_eq!(console.input(Input::Foreground(None)), [Effect::StopGame]);
    assert_eq!(console.input(Input::SceneShown), [Effect::ReleaseInhibitor]);
    console.exit(Exit::Normal, UNIT);
    assert_eq!(console.screen(), &Screen::ShuttingDown);
    assert_eq!(console.press(Action::Quick), []);
    assert_eq!(console.press(Action::Guide), []);
    assert_eq!(console.hold_home(), []);

    assert_eq!(
        console.input(Input::ShutdownCancelled),
        [Effect::TakeInhibitor]
    );
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn the_session_length_is_the_one_last_read() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    let length = Duration::from_secs(120);
    console.input(Input::SessionLength {
        length,
        unrecorded: length,
    });
    assert_eq!(console.shell.session_length(), length);
    console.exit(Exit::Normal, UNIT);
    console.play(1, OTHER_UNIT);
    assert_eq!(console.shell.session_length(), Duration::ZERO);
    Ok(())
}

#[test]
fn the_play_time_counts_the_session_once_the_library_records_it_or_not() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    let before = console.shell.play_time();
    let length = Duration::from_secs(120);
    console.input(Input::SessionLength {
        length,
        unrecorded: length,
    });
    assert_eq!(console.shell.play_time(), before + length);

    console.input(Input::Played {
        game: game(0)?.id,
        play: Play {
            play_time: before + length,
            ..played(1)
        },
    });
    assert_eq!(console.shell.play_time(), before + length);
    assert_eq!(console.shell.session_length(), length);
    Ok(())
}

/// Goes on with a shutdown until the shell lets the system go, home being
/// reported whenever it is asked for; returns the effects of all of it.
fn shut_down(console: &mut Console) -> Vec<Effect> {
    let mut effects = console.input(Input::ShuttingDown);
    if effects.contains(&Effect::ShowHome) {
        assert!(!effects.contains(&Effect::ReleaseInhibitor));
        effects.extend(console.input(Input::Foreground(None)));
    }
    effects.extend(console.input(Input::SceneShown));
    effects
}

#[test]
fn a_shutdown_cancels_a_launch() -> TestResult {
    let mut console = Console::new(3)?;
    console.press(Action::Accept);
    assert_eq!(
        shut_down(&mut console),
        [Effect::StopGame, Effect::ReleaseInhibitor]
    );
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    assert_eq!(console.input(Input::GameMapped(UNIT.into())), []);
    assert_eq!(console.screen(), &Screen::ShuttingDown);
    Ok(())
}

#[test]
fn a_shutdown_stops_a_suspended_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    assert_eq!(
        shut_down(&mut console),
        [Effect::StopGame, Effect::ReleaseInhibitor]
    );
    Ok(())
}

#[test]
fn a_shutdown_does_not_stop_a_closing_game_twice() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_eq!(
        console.input(Input::ShuttingDown),
        [],
        "home is on its way, and the stop after it"
    );
    assert_eq!(
        console.input(Input::Foreground(None)),
        [Effect::StopGame, Effect::UnmapMenu]
    );
    Ok(())
}

#[test]
fn a_shutdown_stops_the_game_under_the_menu() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    assert_eq!(
        shut_down(&mut console),
        [
            Effect::PauseGame,
            Effect::ShowHome,
            Effect::StopGame,
            Effect::UnmapMenu,
            Effect::ReleaseInhibitor
        ]
    );
    Ok(())
}

#[test]
fn a_shutdown_stops_a_game_whose_picture_went() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::GameGone(UNIT.into()));
    console.input(Input::Foreground(None));
    assert_eq!(
        shut_down(&mut console),
        [Effect::StopGame, Effect::ReleaseInhibitor]
    );
    assert_eq!(console.wait(GONE_GRACE_MS), [], "it is not stopped again");

    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::ShuttingDown);
    console.input(Input::GameGone(UNIT.into()));
    assert_eq!(
        console.input(Input::Foreground(None)),
        [Effect::StopGame],
        "it went before home showed"
    );
    Ok(())
}

#[test]
fn a_shutdown_given_up_before_home_shows_leaves_the_game_suspended() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::ShuttingDown);
    assert_eq!(
        console.input(Input::ShutdownCancelled),
        [Effect::TakeInhibitor]
    );
    assert_eq!(console.input(Input::Foreground(None)), []);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.suspended_game(), Some(0));
    Ok(())
}

#[test]
fn a_shutdown_from_sleep_wakes_first_and_a_late_wake_does_nothing() -> TestResult {
    let mut console = Console::new(3)?;
    console.input(Input::GoingToSleep);
    let effects = console.input(Input::ShuttingDown);
    assert_eq!(effects, [Effect::TakeInhibitor, Effect::ReadConsole]);
    assert_eq!(console.input(Input::SceneShown), [Effect::ReleaseInhibitor]);
    assert_eq!(console.input(Input::Woke), []);
    assert_eq!(console.screen(), &Screen::ShuttingDown);
    Ok(())
}

#[test]
fn a_shutdown_from_sleep_leaves_the_game_paused() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::GoingToSleep);
    assert_eq!(
        console.input(Input::ShuttingDown),
        [Effect::TakeInhibitor, Effect::ReadConsole, Effect::ShowHome]
    );
    assert_eq!(console.input(Input::Foreground(None)), [Effect::StopGame]);
    assert_eq!(console.input(Input::SceneShown), [Effect::ReleaseInhibitor]);
    Ok(())
}

#[test]
fn a_game_found_in_front_under_the_power_menu_shows_under_the_menu() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, Input::SleepAvailable(false));
    shell.handle(0, Input::GameMapped(UNIT.into()));
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    shell.handle(0, Input::PowerKey { pressed: true });
    shell.handle(0, Input::PowerKey { pressed: false });
    assert_eq!(shell.power_menu(), Some(PowerRequest::Restart));
    assert!(
        shell
            .handle(0, recovered(true))
            .contains(&Effect::ResumeGame)
    );
    assert_eq!(shell.screen(), &menu_over_game());
    Ok(())
}

fn recovered(paused: bool) -> Input {
    Input::Recovered(Some(RecoveredGame {
        game: 1,
        instance: UNIT.into(),
        paused,
    }))
}

#[test]
fn a_shutdown_waits_to_know_the_game_a_previous_shell_left() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, Input::GameMapped(UNIT.into()));
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    assert_eq!(shell.handle(0, Input::ShuttingDown), [Effect::ShowHome]);
    assert_eq!(shell.handle(0, Input::SceneShown), []);
    assert_eq!(
        shell.handle(0, Input::Foreground(None)),
        [Effect::Milestone(Milestone::HomeShown)]
    );
    assert_eq!(
        shell.handle(0, recovered(false)),
        [
            Effect::GameShown,
            Effect::PauseGame,
            Effect::StopGame,
            Effect::ReleaseInhibitor
        ]
    );
    assert_eq!(shell.screen(), &Screen::ShuttingDown);

    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, Input::Foreground(None));
    assert_eq!(shell.handle(0, Input::ShuttingDown), []);
    assert_eq!(shell.handle(0, Input::SceneShown), []);
    assert_eq!(
        shell.handle(0, recovered(false)),
        [Effect::StopGame, Effect::ReleaseInhibitor],
        "it never showed"
    );
    assert_eq!(shell.screen(), &Screen::ShuttingDown);
    Ok(())
}

#[test]
fn a_game_found_while_asleep_pauses_first_and_resumes_on_waking() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, Input::GameMapped(UNIT.into()));
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    assert_eq!(shell.handle(0, Input::GoingToSleep), []);
    assert_eq!(
        shell.handle(0, recovered(false)),
        [Effect::PauseGame, Effect::ReleaseInhibitor]
    );
    assert!(shell.handle(0, Input::Woke).contains(&Effect::ResumeGame));
    assert_eq!(shell.screen(), &Screen::Playing);
    assert_eq!(shell.suspended_game(), Some(1));
    Ok(())
}

#[test]
fn an_answer_to_the_power_key_leaves_another_choice_waiting() -> TestResult {
    let mut console = power_menu_over_home()?;
    console.press(Action::Back);
    assert_eq!(
        short_power_press(&mut console),
        [Effect::Request(PowerRequest::Sleep)]
    );
    console.press(Action::Accept);
    console.press(Action::Down);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Request(PowerRequest::Restart)]
    );
    console.input(Input::RequestRefused(PowerRequest::Sleep));
    assert!(console.shell.request_pending());
    console.input(Input::RequestDropped(PowerRequest::Sleep));
    assert!(console.shell.request_pending());
    console.input(Input::RequestDropped(PowerRequest::Restart));
    assert!(!console.shell.request_pending());
    Ok(())
}

#[test]
fn a_menu_stops_waiting_for_a_logind_that_does_not_answer() -> TestResult {
    let mut console = power_menu_over_home()?;
    console.press(Action::Down);
    console.press(Action::Accept);
    console.wait(REQUEST_TIMEOUT_MS - 1);
    assert!(console.shell.request_pending());
    assert_eq!(console.wait(1), [Effect::MapNotices]);
    assert!(!console.shell.request_pending());
    assert_eq!(console.shell.notices()[0].kind, NoticeKind::RestartFailed);
    Ok(())
}

#[test]
fn a_menu_that_loses_its_focused_entry_with_the_game_shows_afresh() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::CloseGame);
    console.exit(Exit::Normal, UNIT);
    assert_eq!(console.screen(), &menu_over_home());
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Volume));

    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    console.focus_entry(MenuEntry::Sleep);
    console.exit(Exit::Normal, UNIT);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Sleep));
    Ok(())
}

#[test]
fn a_shutdown_waits_for_the_boot_scene_a_bounded_time() -> TestResult {
    let mut console = Console::new(3)?;
    assert_eq!(console.input(Input::ShuttingDown), []);
    assert_eq!(console.wait(SCENE_WAIT_MS - 1), []);
    assert_eq!(console.wait(1), [Effect::ReleaseInhibitor]);
    assert_eq!(console.input(Input::SceneShown), []);
    assert_eq!(console.shell.next_deadline_ms(), None);

    let mut console = Console::new(3)?;
    console.input(Input::ShuttingDown);
    console.input(Input::ShutdownCancelled);
    assert_eq!(console.wait(SCENE_WAIT_MS), [], "it was given up");
    Ok(())
}

#[test]
fn nothing_acts_on_the_boot_scene_nor_after_it() -> TestResult {
    let mut shell = Shell::new(Settings::default());
    let every = [
        Action::Accept,
        Action::Back,
        Action::Guide,
        Action::Quick,
        Action::Down,
    ];
    for action in every {
        assert_eq!(shell.handle(0, Input::Pressed(action)), []);
        assert_eq!(shell.sound(), None);
    }
    for pressed in [true, false] {
        assert_eq!(shell.handle(0, Input::PowerKey { pressed }), []);
    }
    let volume = Volume {
        percent: 50,
        muted: false,
    };
    shell.handle(0, Input::Volume(Some(volume)));
    let key = LevelKey::Mute;
    assert_eq!(shell.handle(0, Input::LevelKey { key, pressed: true }), []);
    let now = HOME_HOLD_MS;
    assert_eq!(shell.handle(now, Input::Tick), []);
    assert_eq!(shell.next_deadline_ms(), None, "nothing repeats");
    assert_eq!(shell.screen(), &Screen::Starting);

    assert_eq!(
        shell.handle(now, opening(library(3)?)),
        [Effect::LoadScreens]
    );
    for action in every {
        assert_eq!(shell.handle(now, Input::Pressed(action)), []);
    }
    assert_eq!(shell.handle(now, Input::ScreenReady), []);
    for action in every {
        assert_eq!(shell.handle(now, Input::Released(action)), []);
    }
    assert_eq!(shell.screen(), &home());
    assert_eq!(shell.home().recent_focus, 0);
    Ok(())
}

#[test]
fn home_counts_as_shown_once_it_is_ready() -> TestResult {
    let shown = [Effect::Milestone(Milestone::HomeShown)];
    let mut shell = Shell::new(Settings::default());
    assert_eq!(shell.handle(0, Input::Foreground(None)), []);
    shell.handle(0, opening(library(3)?));
    assert_eq!(shell.handle(0, Input::ScreenReady), shown);

    let mut shell = Shell::new(Settings::default());
    shell.handle(0, opening(library(3)?));
    assert_eq!(shell.handle(0, Input::ScreenReady), []);
    assert_eq!(shell.handle(0, Input::Foreground(None)), shown);
    Ok(())
}

#[test]
fn a_notice_waits_for_the_first_screen() -> TestResult {
    let mut shell = Shell::new(Settings::default());
    let refused = Input::RequestRefused(PowerRequest::Restart);
    assert_eq!(shell.handle(0, refused), []);
    shell.handle(0, opening(library(3)?));
    assert_eq!(shell.notices(), []);
    assert_eq!(shell.handle(0, Input::ScreenReady), [Effect::MapNotices]);
    Ok(())
}

#[test]
fn a_game_a_previous_shell_left_is_adopted_with_the_first_screen() -> TestResult {
    let mut shell = Shell::new(Settings::default());
    shell.handle(0, Input::GameMapped(UNIT.into()));
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    shell.handle(0, opening(library(10)?));
    assert_eq!(shell.handle(0, recovered(false)), []);
    assert_eq!(shell.screen(), &Screen::Starting);
    assert_eq!(shell.handle(0, Input::ScreenReady), [Effect::GameShown]);
    assert_eq!(shell.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn a_game_a_previous_shell_left_is_let_go_before_the_first_screen() -> TestResult {
    let starting = |paused: bool| -> Result<Shell, InvalidGameId> {
        let mut shell = Shell::new(Settings::default());
        shell.handle(0, Input::Keyboard(KEYBOARD));
        shell.handle(0, Input::GameMapped(UNIT.into()));
        let front = (!paused).then(|| UNIT.into());
        shell.handle(0, Input::Foreground(front));
        shell.handle(0, opening(library(10)?));
        assert_eq!(shell.handle(0, recovered(paused)), []);
        Ok(shell)
    };

    let mut shell = starting(true)?;
    assert_eq!(
        shell.handle(0, Input::ShuttingDown),
        [Effect::GameShown, Effect::StopGame]
    );
    assert_eq!(
        shell.handle(0, Input::SceneShown),
        [Effect::ReleaseInhibitor]
    );

    let mut shell = starting(false)?;
    let effects = shell.handle(0, Input::GoingToSleep);
    assert!(effects.contains(&Effect::PauseGame));
    assert!(effects.contains(&Effect::ReleaseInhibitor));
    shell.handle(0, Input::ScreenReady);
    let effects = shell.handle(0, Input::Woke);
    assert!(effects.contains(&Effect::ResumeGame));
    assert_eq!(shell.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn the_first_boot_follows_the_boot_scene_in_the_language_of_the_system() -> TestResult {
    let mut shell = Shell::new(Settings::default());
    shell.handle(0, Input::Language(french()));
    shell.handle(0, Input::FirstBoot(Step::Language));
    shell.handle(0, opening(library(0)?));
    shell.handle(0, Input::ShuttingDown);
    shell.handle(0, Input::ScreenReady);
    assert_eq!(shell.screen(), &Screen::ShuttingDown);
    shell.handle(0, Input::ShutdownCancelled);
    assert_eq!(shell.screen(), &Screen::FirstBoot);
    let language = shell.first_boot().map(FirstBoot::language);
    assert_eq!(language, Some(french()));

    shell.handle(0, Input::ShuttingDown);
    shell.handle(0, Input::ShutdownCancelled);
    assert_eq!(shell.screen(), &Screen::FirstBoot);
    Ok(())
}

#[test]
fn a_shutdown_given_up_before_the_first_screen_goes_back_to_starting() -> TestResult {
    let mut shell = Shell::new(Settings::default());
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    shell.handle(0, opening(library(3)?));
    shell.handle(0, Input::Recovered(None));
    shell.handle(0, Input::ShuttingDown);
    assert_eq!(shell.handle(0, Input::Foreground(None)), []);
    assert_eq!(
        shell.handle(0, Input::ShutdownCancelled),
        [Effect::TakeInhibitor]
    );
    assert_eq!(shell.screen(), &Screen::Starting);

    shell.handle(0, Input::ShuttingDown);
    shell.handle(0, Input::ScreenReady);
    assert_eq!(
        shell.handle(0, Input::ShutdownCancelled),
        [
            Effect::TakeInhibitor,
            Effect::Milestone(Milestone::HomeShown)
        ]
    );
    assert_eq!(shell.screen(), &Screen::HOME);
    Ok(())
}

#[test]
fn a_shutdown_before_the_first_screen_goes_on_and_nothing_replaces_it() -> TestResult {
    let mut shell = Shell::new(Settings::default());
    shell.handle(0, Input::Foreground(None));
    shell.handle(0, opening(library(3)?));
    shell.handle(0, Input::Recovered(None));
    assert_eq!(shell.handle(0, Input::ShuttingDown), []);
    assert_eq!(shell.handle(0, Input::ScreenReady), []);
    assert_eq!(shell.screen(), &Screen::ShuttingDown);
    assert_eq!(
        shell.handle(0, Input::SceneShown),
        [Effect::ReleaseInhibitor]
    );
    Ok(())
}

#[test]
fn an_a_meant_for_the_shutdown_does_not_act_once_it_is_given_up() -> TestResult {
    let mut console = Console::new(3)?;
    console.input(Input::ShuttingDown);
    console.input(Input::ShutdownCancelled);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn a_press_begun_during_a_shutdown_does_not_act_once_it_is_given_up() -> TestResult {
    let mut console = Console::new(3)?;
    console.input(Input::ShuttingDown);
    console.input(Input::Pressed(Action::Guide));
    console.input(Input::PowerKey { pressed: true });
    console.input(Input::ShutdownCancelled);
    assert_eq!(console.wait(HOME_HOLD_MS), []);
    assert_eq!(console.input(Input::Released(Action::Guide)), []);
    assert_eq!(console.input(Input::PowerKey { pressed: false }), []);
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn a_shutdown_right_after_a_resume_waits_for_home() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.settle();
    assert_eq!(
        console.press(Action::Accept),
        [Effect::ShowGame {
            instance: UNIT.into()
        }]
    );
    assert_eq!(console.input(Input::ShuttingDown), [Effect::ShowHome]);
    assert_eq!(console.input(Input::SceneShown), []);
    assert_eq!(
        console.input(Input::Foreground(None)),
        [Effect::StopGame, Effect::ReleaseInhibitor]
    );
    Ok(())
}

/// A shell restarted before a sleep, which finds a game running in front.
fn asleep_with_a_recovered_game() -> Result<Shell, InvalidGameId> {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, Input::GameMapped(UNIT.into()));
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    shell.handle(0, Input::GoingToSleep);
    shell.handle(0, recovered(false));
    Ok(shell)
}

#[test]
fn a_recovered_game_whose_pause_failed_while_asleep_is_stopped_on_waking() -> TestResult {
    let mut shell = asleep_with_a_recovered_game()?;
    shell.handle(0, Input::GameEffectFailed);
    let woke = shell.handle(0, Input::Woke);
    assert!(woke.contains(&Effect::StopGame));
    assert!(!woke.contains(&Effect::ResumeGame));
    assert_eq!(shell.suspended_game(), None);
    Ok(())
}

#[test]
fn a_recovered_game_whose_picture_went_while_asleep_is_stopped_in_time() -> TestResult {
    let mut shell = asleep_with_a_recovered_game()?;
    shell.handle(0, Input::GameGone(UNIT.into()));
    let woke = shell.handle(0, Input::Woke);
    assert!(!woke.contains(&Effect::ResumeGame));
    assert_eq!(shell.suspended_game(), None);
    assert!(
        shell
            .handle(GONE_GRACE_MS, Input::Tick)
            .contains(&Effect::StopGame)
    );
    Ok(())
}

/// A shell restarted before a sleep, which finds a game running in front and
/// wakes before its first screen is ready. `report` arrives while asleep.
fn woken_before_the_first_screen(report: Input) -> Result<Shell, InvalidGameId> {
    let mut shell = Shell::new(Settings::default());
    shell.handle(0, Input::GameMapped(UNIT.into()));
    shell.handle(0, Input::Foreground(Some(UNIT.into())));
    shell.handle(0, opening(library(10)?));
    shell.handle(0, recovered(false));
    shell.handle(0, Input::GoingToSleep);
    shell.handle(0, report);
    shell.handle(0, Input::Woke);
    assert_eq!(shell.screen(), &Screen::Starting);
    Ok(shell)
}

#[test]
fn what_became_of_a_recovered_game_waits_for_the_first_screen() -> TestResult {
    let mut shell = woken_before_the_first_screen(Input::GameEffectFailed)?;
    assert!(
        shell
            .handle(0, Input::ScreenReady)
            .contains(&Effect::StopGame)
    );

    let mut shell = woken_before_the_first_screen(Input::GameGone(UNIT.into()))?;
    let effects = shell.handle(0, Input::ScreenReady);
    assert!(!effects.contains(&Effect::ResumeGame));
    assert_eq!(shell.suspended_game(), None);
    assert!(
        shell
            .handle(GONE_GRACE_MS, Input::Tick)
            .contains(&Effect::StopGame)
    );
    Ok(())
}

#[test]
fn a_recovered_game_that_maps_while_asleep_stays_paused_on_waking() -> TestResult {
    let mut shell = opened(library(10)?, Settings::default());
    shell.handle(0, Input::Foreground(None));
    shell.handle(0, Input::GoingToSleep);
    shell.handle(0, recovered(false));
    shell.handle(0, Input::GameMapped(UNIT.into()));
    assert!(!shell.handle(0, Input::Woke).contains(&Effect::ResumeGame));
    assert_eq!(shell.screen(), &home());
    assert_eq!(shell.suspended_game(), Some(1));
    Ok(())
}

impl Console {
    /// Opens Settings from home's system row.
    fn open_settings(&mut self) {
        self.press(Action::Down);
        self.press(Action::Right);
        self.settle();
        assert_eq!(self.press(Action::Accept), []);
        assert_eq!(*self.screen(), Screen::SETTINGS);
        assert_eq!(self.place(), (Section::Display, Place::Sections));
    }

    fn place(&self) -> (Section, Place) {
        let screen = self.shell.settings_screen();
        (screen.section(), screen.place())
    }

    /// Moves down the sections to `section`, then to its rows.
    fn open_section(&mut self, section: Section) {
        while self.place().0 != section {
            let effects = self.press(Action::Down);
            if self.place().0 == Section::Storage {
                assert_eq!(effects, [Effect::Storage(storage::Command::Measure)]);
            } else {
                assert_eq!(effects, []);
            }
        }
        self.press(Action::Right);
        assert_eq!(self.place(), (section, Place::Rows));
    }

    /// Moves down the rows to `row`.
    fn focus_setting(&mut self, row: SettingsRow) {
        while self.shell.settings_row() != Some(row) {
            assert_eq!(self.press(Action::Down), []);
        }
    }
}

#[test]
fn settings_open_from_the_system_row_and_b_goes_back_one_place_at_a_time() -> TestResult {
    let mut console = Console::new(3)?;
    console.press(Action::Right);
    console.press(Action::Down);
    assert_eq!(console.shell.home().system_focus, Some(SystemButton::Add));
    console.press(Action::Back);
    assert_eq!(console.shell.home().system_focus, None);
    assert_eq!(console.shell.home().recent_focus, 1, "the row keeps it");

    console.open_settings();
    console.open_section(Section::System);
    console.focus_setting(SettingsRow::About);
    console.press(Action::Accept);
    let about = (Section::System, Place::About);
    assert_eq!(console.place(), about);
    assert_eq!(
        console.press(Action::Left),
        [Effect::Boundary(Some(Direction::Left))],
        "only B leaves a page"
    );
    console.press(Action::Back);
    assert_eq!(console.place(), (Section::System, Place::Rows));
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::About));
    console.press(Action::Left);
    assert_eq!(console.place(), (Section::System, Place::Sections));
    console.press(Action::Back);
    assert_eq!(*console.screen(), home());
    assert_eq!(
        console.shell.home().system_focus,
        Some(SystemButton::Settings)
    );
    Ok(())
}

#[test]
fn a_setting_changes_once_a_press_and_is_stored() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_settings();
    console.press(Action::Accept);
    let mut effects = console.input(Input::Pressed(Action::Right));
    effects.extend(console.wait(5_000));
    effects.extend(console.input(Input::Released(Action::Right)));
    assert_eq!(effects, [Effect::StoreSettings]);
    assert_eq!(
        console.shell.settings().preferences.ui_scale,
        UiScale::Large
    );
    assert_eq!(
        console.press(Action::Accept),
        [],
        "A does not change a value"
    );

    console.focus_setting(SettingsRow::FillScreen);
    for on in [true, false] {
        assert_eq!(console.press(Action::Accept), [Effect::StoreSettings]);
        assert_eq!(console.shell.preferences().picture.fill_screen, on);
    }
    Ok(())
}

#[test]
fn quick_access_over_settings_gives_them_back_or_leads_home() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(1, UNIT);
    console.open_settings();
    console.press(Action::Accept);
    console.press(Action::Down);
    let place = console.place();
    console.press(Action::Quick);
    assert!(console.shell.settings_open(), "they show under the menu");
    assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    assert_eq!(*console.screen(), Screen::SETTINGS);
    assert_eq!(console.place(), place);
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::ReducedMotion)
    );

    console.press(Action::Quick);
    console.press(Action::Guide);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.home().system_focus, None);
    Ok(())
}

#[test]
fn settings_stay_when_the_game_closes_over_them_and_through_sleep() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(1, UNIT);
    console.open_settings();
    console.press(Action::Accept);
    console.exit(Exit::Normal, UNIT);
    assert_eq!(console.place(), (Section::Display, Place::Rows));
    console.input(Input::GoingToSleep);
    console.input(Input::Woke);
    assert_eq!(*console.screen(), Screen::SETTINGS);
    assert_eq!(console.place(), (Section::Display, Place::Rows));
    Ok(())
}

#[test]
fn the_screen_setting_applies_once_it_rests() -> TestResult {
    let mut console = handheld(3)?;
    console.dock();
    console.open_settings();
    console.press(Action::Accept);
    console.focus_setting(SettingsRow::Screen);
    assert_eq!(console.press(Action::Right), []);
    assert_eq!(console.shell.screen_choice(), Some(Mode::ThisScreen));
    assert_eq!(
        console.wait(displays::REST_MS),
        [configure(2, &[PANEL], PANEL)]
    );
    Ok(())
}

#[test]
fn the_option_button_opens_the_options_of_a_focused_game_alone() -> TestResult {
    let mut console = Console::new(20)?;
    assert_eq!(console.press(Action::Option), []);
    assert_eq!(console.shell.options(), Some(panel(0)));
    assert_eq!(
        console.shell.option_entries(),
        [GameOption::Play, GameOption::Details, GameOption::Remove]
    );
    console.press(Action::Option);
    assert_eq!(console.screen(), &home(), "the button closes the panel too");

    console.press(Action::Down);
    console.press(Action::Option);
    assert_eq!(console.screen(), &home(), "in the system row");
    console.press(Action::Up);
    console.presses(Action::Right, ROW_SLOTS);
    console.press(Action::Option);
    assert_eq!(console.screen(), &home(), "on the Library tile");
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Option);
    assert_eq!(console.shell.options(), Some(panel(1)));

    let mut empty = Console::new(0)?;
    empty.press(Action::Option);
    assert_eq!(empty.screen(), &home(), "on an empty slot");
    Ok(())
}

#[test]
fn the_details_of_a_game_lead_back_to_its_options() -> TestResult {
    let mut console = Console::new(20)?;
    console.press(Action::Option);
    console.press(Action::Down);
    assert_eq!(console.press(Action::Accept), []);
    let details = Some(Options {
        game: 0,
        focus: GameOption::Details,
        page: Some(GamePage::Details(None)),
    });
    assert_eq!(console.shell.options(), details);
    console.press(Action::Option);
    assert_eq!(console.shell.options(), details);

    console.press(Action::Quick);
    assert_eq!(console.shell.options(), details, "under quick access");
    console.press(Action::Quick);
    console.press(Action::Back);
    assert_eq!(
        console.screen(),
        &Screen::home(Some(Options {
            game: 0,
            focus: GameOption::Details,
            page: None
        }))
    );
    console.press(Action::Back);
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn the_options_play_a_game_as_its_tile_does() -> TestResult {
    let mut console = Console::new(20)?;
    console.press(Action::Option);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }]
    );
    assert_eq!(console.shell.options(), None, "the panel closes first");

    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.focus_in_library(4);
    console.press(Action::Option);
    assert_eq!(console.press(Action::Accept), []);
    let asks = Screen::Home {
        options: Some(panel(4)),
        dialog: Some(Dialog::new(Confirm::Switch { to: 4 })),
    };
    assert_eq!(console.screen(), &asks);
    console.press(Action::Back);
    assert_eq!(console.screen(), &Screen::home(Some(panel(4))));
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::StopGame]);
    assert_eq!(console.shell.options(), None);
    Ok(())
}

#[test]
fn the_options_close_the_suspended_game_once_confirmed() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.press(Action::Option);
    assert_eq!(
        console.shell.option_entries(),
        [GameOption::Play, GameOption::Details, GameOption::Close]
    );
    console.presses(Action::Down, 2);
    console.press(Action::Accept);
    let on_close = Options {
        focus: GameOption::Close,
        ..panel(0)
    };
    assert_eq!(
        console.screen(),
        &Screen::Home {
            options: Some(on_close),
            dialog: Some(Dialog::new(Confirm::Close)),
        }
    );
    console.press(Action::Quick);
    assert_eq!(
        console.screen(),
        &Screen::QuickAccess {
            over: MenuOver::Home {
                options: Some(on_close),
                dialog: None
            },
            dialog: None
        },
        "the menu closes the game in its own way"
    );
    console.press(Action::Quick);
    assert_eq!(console.screen(), &Screen::home(Some(on_close)));

    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::StopGame]);
    assert_eq!(console.screen(), &home());
    Ok(())
}

#[test]
fn the_options_stay_when_their_game_ends_by_itself() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.press(Action::Option);
    console.presses(Action::Down, 2);
    console.end(Exit::Normal);
    assert_eq!(
        console.shell.option_entries(),
        [GameOption::Play, GameOption::Details, GameOption::Remove]
    );
    assert_eq!(
        console.shell.options().map(|options| options.focus),
        Some(GameOption::Details)
    );
    console.press(Action::Accept);
    assert_eq!(
        console.shell.options().map(|options| options.page),
        Some(None),
        "a press meant for Close game does nothing"
    );
    Ok(())
}

/// The dialog over home.
fn home_dialog(console: &Console) -> Option<Dialog> {
    match console.screen() {
        Screen::Home { dialog, .. } => *dialog,
        _ => None,
    }
}

/// Asks to remove the focused game, and confirms.
fn remove_focused(console: &mut Console) -> Vec<Effect> {
    console.press(Action::Option);
    console.presses(Action::Down, 2);
    assert_eq!(
        console.shell.options().map(|options| options.focus),
        Some(GameOption::Remove)
    );
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Accept)
}

#[test]
fn a_game_leaves_the_console_only_once_confirmed() -> TestResult {
    let mut console = Console::new(20)?;
    console.press(Action::Option);
    console.press(Action::Down);
    console.press(Action::Accept);
    let details = *console.screen();
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        home_dialog(&console),
        Some(Dialog::new(Confirm::RemoveGame { game: 0 })),
        "on Cancel"
    );
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(*console.screen(), details);
    assert_eq!(console.shell.library().len(), 20);

    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::RemoveGame(game(0)?.id)]
    );
    assert_eq!(console.screen(), &home(), "its details close with it");
    assert_eq!(console.shell.library().position(&game(0)?.id), None);
    assert!(!console.recent().contains(&0));
    Ok(())
}

#[test]
fn a_removed_game_leaves_the_focus_to_the_next_one_or_the_one_before() -> TestResult {
    let mut console = Console::new(3)?;
    let recent = console.recent();
    console.press(Action::Right);
    remove_focused(&mut console);
    assert_eq!(console.recent(), [recent[0], recent[2]]);
    assert_eq!(console.shell.home().recent_focus, 1);
    remove_focused(&mut console);
    assert_eq!(console.recent(), [recent[0]]);
    assert_eq!(console.shell.home().recent_focus, 0);
    remove_focused(&mut console);
    assert!(console.shell.library().is_empty());
    assert_eq!(console.shell.home().recent_focus, 0);

    let mut console = Console::new(20)?;
    console.focus_in_library(7);
    remove_focused(&mut console);
    assert_eq!(console.shell.home().view, HomeView::Library);
    assert_eq!(console.shell.home().library_focus, 7);
    assert_eq!(console.shell.library().rows()[7], 8);
    console.focus_in_library(18);
    remove_focused(&mut console);
    assert_eq!(console.shell.home().library_focus, 17);
    Ok(())
}

#[test]
fn the_library_closes_once_the_recent_row_holds_every_game() -> TestResult {
    let mut console = Console::new(ROW_SLOTS + 1)?;
    console.focus_in_library(3);
    remove_focused(&mut console);
    assert_eq!(console.shell.home().view, HomeView::Recent);
    assert!(!console.shell.recent().library_tile());
    let slot = console
        .shell
        .recent()
        .slot(console.shell.home().recent_focus);
    assert!(matches!(slot, Some(Slot::Game(_))), "{slot:?}");
    Ok(())
}

#[test]
fn a_game_that_has_a_unit_cannot_be_removed() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    assert!(!console.shell.is_removable(0));
    console.press(Action::Option);
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Accept);
    assert_eq!(home_dialog(&console), None, "its details offer nothing");
    console.press(Action::Guide);

    console.press(Action::Right);
    console.press(Action::Option);
    console.presses(Action::Down, 2);
    console.press(Action::Accept);
    let asks = home_dialog(&console);
    assert!(asks.is_some(), "another game can go");
    console.end(Exit::Normal);
    assert_eq!(
        home_dialog(&console),
        asks,
        "it is not about the one that ended"
    );
    assert!(console.shell.is_removable(0));
    Ok(())
}

#[test]
fn a_held_direction_stops_when_a_layer_opens_or_closes() -> TestResult {
    let mut console = Console::new(40)?;
    console.open_library();
    console.input(Input::Pressed(Action::Down));
    console.press(Action::Option);
    assert_eq!(console.wait(2 * REPEAT_DELAY_MS), []);
    assert_eq!(console.shell.options(), Some(panel(COLUMNS)));

    console.input(Input::Pressed(Action::Down));
    console.press(Action::Back);
    assert_eq!(console.wait(2 * REPEAT_DELAY_MS), []);
    assert_eq!(console.shell.home().library_focus, COLUMNS);
    Ok(())
}

/// A drive as it is reported, plugged in while the shell runs.
fn usb(id: u32) -> Drive {
    Drive {
        id: DriveId(id),
        label: None,
        size: 0,
        mounts: vec![format!("/run/media/{id}").into()],
        plugged_in: true,
    }
}

/// Two new games, and one on the console already.
fn three_games() -> Result<Arc<Found>, Box<dyn std::error::Error>> {
    found(&[
        Finding::new("New"),
        Finding::new("Newer"),
        Finding::on_console("Known"),
    ])
}

fn report_of(end: ImportEnd, imported: usize) -> Result<ImportReport, InvalidGameId> {
    Ok(ImportReport {
        end,
        imported: (0..imported)
            .map(|index| Ok(game(index)?.id))
            .collect::<Result<_, InvalidGameId>>()?,
        updated: Vec::new(),
        already_on_console: 0,
        not_imported: Vec::new(),
    })
}

impl Console {
    fn drives(&mut self, drives: &[u32]) -> Vec<Effect> {
        self.input(Input::Drives(drives.iter().copied().map(usb).collect()))
    }

    fn import(&mut self, report: Report) -> Vec<Effect> {
        self.input(Input::Import(report))
    }

    /// The scan of `drive` under way.
    fn scan_of(&self, drive: u32) -> ScanId {
        let scan = self.shell.import().running_scan(DriveId(drive));
        scan.unwrap_or_else(|| panic!("no scan of drive {drive} runs"))
    }

    /// The scan of `drive` ends; A acts again on what it shows.
    fn scanned(&mut self, drive: u32, found: Option<&Arc<Found>>) {
        self.import(Report::Scanned {
            drive: DriveId(drive),
            scan: self.scan_of(drive),
            found: found.cloned(),
        });
        self.settle();
    }

    /// Opens Import from the page "Add".
    fn open_import(&mut self) {
        self.press(Action::Down);
        self.settle();
        assert_eq!(self.press(Action::Accept), []);
        assert_eq!(*self.screen(), Screen::Add { dialog: None });
        while self.shell.add_focus() != Some(AddRow::UsbDrive) {
            self.press(Action::Down);
        }
        assert_eq!(self.press(Action::Accept), [Effect::ReadFreeSpace]);
        assert_eq!(*self.screen(), Screen::Import { dialog: None });
    }

    /// Opens Import and copies the new games of drive 1.
    fn copy(&mut self, found: &Arc<Found>) {
        self.open_import();
        self.drives(&[1]);
        self.scanned(1, Some(found));
        let effects = self.press(Action::Accept);
        assert_eq!(effects.first(), Some(&Effect::StartImport));
        assert_eq!(self.step(), Some(ImportStep::Copy));
    }

    /// From Import back home, past the page "Add".
    fn leave_import(&mut self) {
        self.press(Action::Back);
        assert_eq!(*self.screen(), Screen::Add { dialog: None });
        self.press(Action::Back);
        assert_eq!(*self.screen(), home());
    }

    fn step(&self) -> Option<ImportStep> {
        self.shell.import().step()
    }

    fn kinds(&self) -> Vec<NoticeKind> {
        let notices = self.shell.notices();
        notices.iter().map(|notice| notice.kind.clone()).collect()
    }
}

type ImportResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_drive_leads_from_its_scan_to_the_choice_of_its_new_games() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    assert_eq!(console.step(), Some(ImportStep::NoDrive));
    assert_eq!(
        console.drives(&[1]),
        [
            Effect::LookForUpdate {
                drive: DriveId(1),
                mounts: usb(1).mounts,
            },
            Effect::ScanDrive {
                drive: DriveId(1),
                scan: ScanId(1),
                mounts: usb(1).mounts,
            }
        ]
    );
    console.import(Report::Checked {
        drive: DriveId(1),
        scan: ScanId(1),
        files: 7,
    });
    assert_eq!(console.step(), Some(ImportStep::Reading));
    assert_eq!(console.shell.import().files_checked(), 7);
    let games = three_games()?;
    console.scanned(1, Some(&games));
    assert_eq!(console.step(), Some(ImportStep::Choose));
    let included = |console: &Console| -> Vec<_> {
        let import = console.shell.import();
        (0..3).filter(|&game| import.is_included(game)).collect()
    };
    assert_eq!(included(&console), [0, 1], "those not on the console");
    assert_eq!(console.shell.import().focused_game(), None, "the button");
    assert_eq!(console.kinds(), [], "the screen shows it all");

    console.presses(Action::Down, 2);
    console.press(Action::Accept);
    assert_eq!(included(&console), [0]);
    console.press(Action::Down);
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    console.presses(Action::Up, 3);
    assert_eq!(console.press(Action::Accept), [Effect::StartImport]);
    let copying = console.shell.import().copying().ok_or("no copy")?;
    assert_eq!(copying.games(), [0]);
    Ok(())
}

#[test]
fn a_button_with_nothing_to_copy_or_no_room_says_so() -> ImportResult {
    let mut console = Console::new(3)?;
    let games = three_games()?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&games));
    let first = games.contents.games[0].size();
    console.import(Report::FreeSpace(vec![(
        GamesPlace::Console,
        STORAGE_RESERVE + first,
    )]));
    assert!(!console.shell.selection_fits());
    console.settle();
    console.input(Input::Pressed(Action::Accept));
    assert!(!console.shell.element_pressed());
    console.input(Input::Released(Action::Accept));
    assert_eq!(console.kinds(), [NoticeKind::NotEnoughSpace]);
    console.presses(Action::Down, 2);
    console.press(Action::Accept);
    assert!(console.shell.selection_fits());
    console.press(Action::Up);
    console.press(Action::Accept);
    console.press(Action::Up);
    assert_eq!(console.sound(Action::Accept), None, "the notice changes");
    assert_eq!(
        console.kinds(),
        [NoticeKind::NothingSelected],
        "in place of the other"
    );
    assert_eq!(console.step(), Some(ImportStep::Choose));
    Ok(())
}

#[test]
fn a_drive_plugged_in_elsewhere_only_shows_a_notice() -> ImportResult {
    let mut console = Console::new(3)?;
    let games = three_games()?;
    console.drives(&[1]);
    assert_eq!(console.kinds(), [], "until its games are known");
    console.scanned(1, Some(&games));
    assert_eq!(console.kinds(), [NoticeKind::GamesToImport(2)]);
    assert_eq!(*console.screen(), home());
    assert_eq!(
        console.drives(&[]),
        [Effect::ForgetDrive(DriveId(1)), Effect::UnmapNotices]
    );
    assert_eq!(console.kinds(), [], "it holds no more");

    console.drives(&[2]);
    console.scanned(2, None);
    assert_eq!(console.kinds(), [NoticeKind::DriveUnreadable]);

    let mut console = Console::new(3)?;
    console.input(Input::Drives(vec![Drive {
        plugged_in: false,
        ..usb(1)
    }]));
    console.scanned(1, Some(&games));
    assert_eq!(console.kinds(), [], "it was there before the shell");
    console.open_import();
    assert_eq!(console.step(), Some(ImportStep::Choose));
    Ok(())
}

#[test]
fn a_drive_that_goes_closes_the_screen_that_reads_it() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.drives(&[]);
    assert_eq!(*console.screen(), Screen::Add { dialog: None });
    assert_eq!(console.kinds(), [NoticeKind::DriveRemoved]);
    console.press(Action::Back);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.home().system_focus, Some(SystemButton::Add));
    Ok(())
}

#[test]
fn the_transfers_show_while_games_are_copied() -> ImportResult {
    let games = found(&[Finding::new("One"), Finding::new("Two")])?;
    let mut console = Console::new(3)?;
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(console.shell.add_rows(), [AddRow::UsbDrive]);
    console.press(Action::Back);
    console.press(Action::Back);
    console.copy(&games);

    console.press(Action::Back);
    assert_eq!(*console.screen(), Screen::Add { dialog: None });
    assert_eq!(console.shell.add_focus(), Some(AddRow::UsbDrive));
    console.press(Action::Up);
    assert_eq!(console.shell.add_focus(), Some(AddRow::Transfers));
    console.press(Action::Accept);
    assert!(console.shell.transfers_open());
    console.press(Action::Accept);
    assert_eq!(console.step(), Some(ImportStep::Copy));
    console.press(Action::Back);
    assert!(console.shell.transfers_open(), "back to the list");

    console.import(Report::Finished(report_of(ImportEnd::Completed, 2)?));
    assert_eq!(*console.screen(), Screen::Add { dialog: None });
    assert!(!console.shell.transfers_open(), "nothing is left to list");
    assert_eq!(console.shell.add_rows(), [AddRow::UsbDrive]);
    assert_eq!(console.shell.add_focus(), Some(AddRow::UsbDrive));
    assert_eq!(
        console.kinds(),
        [NoticeKind::ImportFinished {
            imported: 2,
            not_imported: 0,
        }]
    );
    Ok(())
}

#[test]
fn the_new_games_are_counted_once_no_drive_is_being_read() -> ImportResult {
    let games = found(&[Finding::new("One"), Finding::new("Two")])?;
    let mut console = Console::new(0)?;
    let counted = |console: &Console| console.shell.import().counted_new_games();
    assert_eq!(counted(&console), None);
    console.drives(&[1, 2]);
    console.scanned(2, None);
    assert_eq!(counted(&console), None, "one is still being read");
    console.scanned(1, Some(&games));
    assert_eq!(counted(&console), Some(2), "the other cannot be read");
    console.drives(&[2]);
    assert_eq!(counted(&console), None);
    Ok(())
}

impl Console {
    /// The last run of a transfer tells `event`.
    fn transfer(&mut self, id: hearth_library::TransferId, event: Event) -> Vec<Effect> {
        let run = self.shell.transfer_run(id).unwrap_or(RunId::FIRST);
        self.input(Input::Transfer(id, run, event))
    }
}

/// The list of transfers of a console that downloads, with `count` in it.
fn downloads(
    count: usize,
) -> Result<(Console, Vec<hearth_library::TransferId>), Box<dyn std::error::Error>> {
    let transfers = transfers::tests::asked(&vec![hearth_library::Carrier::Network; count])?;
    let ids = transfers.iter().map(|transfer| transfer.id).collect();
    let mut console = Console::new(3)?;
    console.input(Input::Transfers(transfers));
    for action in [Action::Down, Action::Accept, Action::Accept] {
        console.press(action);
    }
    assert!(console.shell.transfers_open());
    Ok((console, ids))
}

#[test]
fn a_transfer_is_paused_and_resumed_from_its_options() -> ImportResult {
    let (mut console, ids) = downloads(1)?;
    let options = |console: &Console| console.shell.transfer_options().map(|(_, focus)| focus);
    console.press(Action::Accept);
    assert_eq!(options(&console), Some(TransferAction::Pause));
    assert_eq!(
        console.press(Action::Accept),
        [Order::Interrupt(ids[0]), Order::Record(ids[0])].map(Effect::Transfer)
    );
    assert_eq!(options(&console), None);
    console.press(Action::Accept);
    assert_eq!(options(&console), Some(TransferAction::GoOn));
    assert_eq!(
        console.press(Action::Accept),
        [Order::Record(ids[0]), Order::Start(ids[0])].map(Effect::Transfer)
    );
    Ok(())
}

#[test]
fn a_transfer_with_something_received_is_removed_once_confirmed() -> ImportResult {
    let (mut console, ids) = downloads(2)?;
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Transfer(Order::Remove(ids[1]))],
        "nothing of the second was received"
    );
    assert_eq!(console.shell.listed_focus(), Some(Listed::Transfer(ids[0])));

    console.transfer(
        ids[0],
        Event::Step(TransferStep::Progress(hearth_library::TransferProgress {
            received: 1,
            to_write: 9,
        })),
    );
    for action in [Action::Accept, Action::Down, Action::Accept] {
        assert_eq!(console.press(action), []);
    }
    let asks = Some(Dialog::new(Confirm::RemoveTransfer));
    assert_eq!(*console.screen(), Screen::Add { dialog: asks });
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Transfer(Order::Remove(ids[0]))]
    );
    assert_eq!(*console.screen(), Screen::Add { dialog: None });
    assert_eq!(console.shell.add_focus(), Some(AddRow::UsbDrive));
    Ok(())
}

#[test]
fn what_crossed_an_interruption_does_not_count() -> ImportResult {
    let (mut console, ids) = downloads(1)?;
    let before = console.shell.transfer_run(ids[0]).ok_or("it runs")?;
    let failed = Event::Stopped(TransferStopped::Failed(
        hearth_library::TransferFailure::DamagedFile,
    ));
    // Paused, then resumed.
    for _ in 0..4 {
        console.press(Action::Accept);
    }
    assert_ne!(console.shell.transfer_run(ids[0]), Some(before));
    console.input(Input::Transfer(ids[0], before, failed));
    let hold = |console: &Console| {
        let entry = console.shell.transfers().get(ids[0]);
        entry.and_then(|entry| entry.transfer.hold)
    };
    assert_eq!(hold(&console), None);
    console.transfer(ids[0], failed);
    assert!(hold(&console).is_some());
    Ok(())
}

#[test]
fn a_transfer_from_a_drive_waits_for_the_import() -> ImportResult {
    let games = found(&[Finding::new("One")])?;
    let transfers = transfers::tests::asked(&[hearth_library::Carrier::Drive])?;
    let id = transfers[0].id;
    let mut console = Console::new(3)?;
    console.copy(&games);
    assert_eq!(console.input(Input::Transfers(transfers)), []);
    let report = report_of(ImportEnd::Completed, 1)?;
    let ended = console.import(Report::Finished(report));
    assert!(ended.contains(&Effect::Transfer(Order::Start(id))));
    Ok(())
}

#[test]
fn the_page_add_starts_on_a_drive_with_new_games() -> ImportResult {
    let games = found(&[Finding::new("One")])?;
    let mut console = Console::new(3)?;
    let transfers = transfers::tests::asked(&[hearth_library::Carrier::Network])?;
    console.input(Input::Transfers(transfers));
    let open = |console: &mut Console| {
        console.press(Action::Down);
        console.press(Action::Accept);
        let focus = console.shell.add_focus();
        console.press(Action::Back);
        focus
    };
    assert_eq!(open(&mut console), Some(AddRow::Transfers));
    console.drives(&[1]);
    console.scanned(1, Some(&games));
    assert_eq!(open(&mut console), Some(AddRow::UsbDrive));
    Ok(())
}

/// Leaves the list and the page "Add" for home.
fn leave_transfers(console: &mut Console) {
    console.press(Action::Back);
    console.press(Action::Back);
    assert!(!console.shell.add_open());
}

#[test]
fn a_notice_tells_what_becomes_of_a_transfer_while_the_list_is_closed() -> ImportResult {
    let (mut console, ids) = downloads(3)?;
    console.transfer(ids[0], Event::Done);
    assert!(kinds(&console).is_empty());

    leave_transfers(&mut console);
    console.transfer(ids[1], Event::Step(TransferStep::Installing));
    assert!(kinds(&console).is_empty());
    console.transfer(ids[1], Event::Done);
    let failed = Event::Stopped(TransferStopped::Failed(
        hearth_library::TransferFailure::DamagedFile,
    ));
    console.transfer(ids[2], failed);
    let title = "A game".to_owned();
    let told = [
        NoticeKind::TransferFailed(title.clone()),
        NoticeKind::TransferAdded(title),
    ];
    assert_eq!(kinds(&console), told.each_ref());
    console.transfer(ids[2], failed);
    assert_eq!(
        kinds(&console),
        told.each_ref(),
        "it no longer has its turn"
    );
    Ok(())
}

#[test]
fn the_options_of_a_transfer_close_when_the_console_sleeps() -> ImportResult {
    let (mut console, _) = downloads(1)?;
    console.press(Action::Accept);
    assert!(console.shell.transfer_options().is_some());
    console.input(Input::GoingToSleep);
    assert_eq!(console.shell.transfer_options(), None);
    assert!(console.shell.transfers_open());
    Ok(())
}

#[test]
fn the_time_left_of_a_transfer_counts_from_its_last_start() -> ImportResult {
    let (mut console, ids) = downloads(1)?;
    let received = |received| {
        Event::Step(TransferStep::Progress(hearth_library::TransferProgress {
            received,
            to_write: 10 - received,
        }))
    };
    console.now += REMAINING_AFTER_MS;
    console.transfer(ids[0], received(5));
    assert_eq!(console.shell.transfer_remaining(ids[0]), Some(5));
    console.press(Action::Accept);
    console.press(Action::Accept);
    assert_eq!(console.shell.transfer_remaining(ids[0]), None);
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.now += 2 * REMAINING_AFTER_MS;
    console.transfer(ids[0], received(6));
    assert_eq!(console.shell.transfer_remaining(ids[0]), Some(40));
    Ok(())
}

#[test]
fn the_sleep_timer_waits_for_a_download_but_on_the_battery() -> ImportResult {
    let (mut console, ids) = downloads(1)?;
    assert_eq!(console.shell.idle_delays().sleep_minutes, None);
    let battery = |charge| Battery {
        percent: 60,
        charge,
        warning: Warning::None,
    };
    console.shell.preferences.sleep_after = SleepAfter::TenMinutes;
    console.shell.preferences.sleep_after_on_tv = SleepAfterOnTv::OneHour;
    let delay = |console: &Console| console.shell.idle_delays().sleep_minutes.is_some();
    assert!(!delay(&console));
    console.input(Input::Battery(Some(battery(Charge::Discharging))));
    assert!(delay(&console));
    console.input(Input::Battery(Some(battery(Charge::Charging))));
    assert!(!delay(&console));
    console.transfer(ids[0], Event::Done);
    assert!(delay(&console));
    Ok(())
}

#[test]
fn what_is_open_over_a_transfer_closes_when_it_ends() -> ImportResult {
    let (mut console, ids) = downloads(2)?;
    console.press(Action::Accept);
    console.transfer(ids[0], Event::Step(TransferStep::Installing));
    let options = console.shell.transfer_options().map(|(_, focus)| focus);
    assert_eq!(options, Some(TransferAction::Remove), "it cannot pause");
    console.transfer(ids[0], Event::Done);
    assert_eq!(console.shell.transfer_options(), None);
    assert_eq!(console.shell.listed_focus(), Some(Listed::Transfer(ids[1])));
    Ok(())
}

#[test]
fn an_import_opened_from_the_transfers_shows_its_end_over_the_page() -> ImportResult {
    let games = found(&[Finding::new("One")])?;
    let mut console = Console::new(3)?;
    console.copy(&games);
    console.press(Action::Back);
    console.press(Action::Back);
    console.press(Action::Accept);
    assert_eq!(console.shell.add_focus(), Some(AddRow::Transfers));
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.import(Report::Finished(report_of(ImportEnd::Completed, 1)?));
    assert_eq!(console.step(), Some(ImportStep::Done));
    console.settle();
    console.press(Action::Accept);
    assert_eq!(*console.screen(), Screen::Add { dialog: None });
    assert_eq!(console.shell.add_focus(), Some(AddRow::UsbDrive));
    Ok(())
}

/// A drive with a game to import and the recipes of a game and of an app.
fn drive_with_recipes() -> Result<Arc<Found>, Box<dyn std::error::Error>> {
    recipes::tests::with_recipes(&*found(&[Finding::new("One")])?)
}

/// What the console has for the program of a recipe.
fn on_console(revision: u64, installed: bool) -> Prospect {
    Prospect {
        known: Some(KnownProgram {
            kind: hearth_recipe::Kind::App,
            revision,
            installed,
            files: BTreeMap::new(),
        }),
        ..Prospect::default()
    }
}

/// The transfer that installs the program of a recipe, the `count`th asked for.
fn program_transfer(
    count: usize,
    find: &Find,
) -> Result<hearth_library::Transfer, Box<dyn std::error::Error>> {
    let found = find.recipe().ok_or("no recipe")?;
    let recipe = &found.recipe;
    let mut transfers = transfers::tests::asked(&vec![hearth_library::Carrier::Drive; count])?;
    let mut transfer = transfers.pop().ok_or("no transfer")?;
    transfer.subject = serde_json::to_string(&recipes::Subject {
        id: recipe.id.clone(),
        revision: recipe.revision,
        digest: found.digest,
        files: BTreeMap::new(),
        replaces: None,
    })?;
    Ok(transfer)
}

impl Console {
    fn recipe_page(&self) -> &RecipePage {
        let page = self.shell.import().recipe();
        page.unwrap_or_else(|| panic!("no page of a recipe is open"))
    }

    /// Opens the page of the recipe at `position`, of which the console has
    /// `prospect`.
    fn open_recipe(&mut self, position: usize, prospect: Prospect) -> Find {
        while self.shell.import().focused_recipe() != Some(position) {
            self.press(Action::Down);
            assert_ne!(self.shell.sound(), Some(Sound::Boundary));
        }
        let effects = self.press(Action::Accept);
        let find = self.recipe_page().find().clone();
        let look = Effect::Recipe(recipes::Command::Look(find.clone(), GamesPlace::Console));
        assert_eq!(effects, [look, Effect::ReadFreeSpace]);
        self.import(Report::FreeSpace(vec![(GamesPlace::Console, u64::MAX)]));
        let report = recipes::Report::Prospect(find.clone(), Some(prospect));
        self.input(Input::Recipe(report));
        self.settle();
        find
    }

    /// The run of a transfer stops.
    fn stop_transfer(
        &mut self,
        id: hearth_library::TransferId,
        why: transfers::Stopped,
    ) -> ImportResult {
        let run = self.shell.transfer_run(id).ok_or("it does not run")?;
        self.input(Input::Transfer(id, run, transfers::Event::Stopped(why)));
        Ok(())
    }

    /// Whether the last press asked for the program.
    fn asks(effects: &[Effect]) -> bool {
        matches!(effects, [Effect::Recipe(recipes::Command::Ask { .. })])
    }
}

#[test]
fn a_program_is_installed_with_the_file_that_the_player_chooses() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    let find = console.open_recipe(0, Prospect::default());
    assert_eq!(console.step(), Some(ImportStep::Recipe));

    let lacks = RecipeRefusal::LacksFile("Your copy".to_owned());
    assert_eq!(console.shell.recipe_refusal(), Some(lacks.clone()));
    assert_eq!(console.press(Action::Accept), [Effect::MapNotices]);
    assert_eq!(console.kinds(), [NoticeKind::CannotInstall(lacks)]);

    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(console.step(), Some(ImportStep::RecipeFile));
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(console.step(), Some(ImportStep::Recipe));
    let supplied = console.recipe_page().supplied(0);
    assert_eq!(
        supplied.map(|supply| supply.name),
        Some("Quest 2.exa".to_owned())
    );
    assert_eq!(console.shell.recipe_refusal(), None);

    console.press(Action::Up);
    let effects = console.press(Action::Accept);
    let [Effect::Recipe(recipes::Command::Ask { files, title, .. })] = effects.as_slice() else {
        panic!("{effects:?}");
    };
    assert_eq!(files.keys().collect::<Vec<_>>(), ["original"]);
    assert_eq!(title, "Example Quest");
    assert_eq!(console.press(Action::Accept), [], "it is asked for once");

    let transfer = program_transfer(1, &find)?;
    let id = transfer.id;
    let effects = console.input(Input::TransferAdded(transfer));
    assert_eq!(effects, [Effect::Transfer(transfers::Order::Start(id))]);
    assert_eq!(console.step(), Some(ImportStep::Choose));
    Ok(())
}

#[test]
fn a_file_that_nothing_supplies_opens_no_list() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    console.open_recipe(0, Prospect::default());
    console.presses(Action::Down, 2);
    console.press(Action::Accept);
    assert_eq!(console.step(), Some(ImportStep::Recipe));
    assert_eq!(console.kinds(), [NoticeKind::NothingToSupply]);
    Ok(())
}

#[test]
fn a_program_that_the_console_knows_is_replaced_after_a_question() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    console.open_recipe(1, on_console(1, true));
    assert!(console.recipe_page().is_update());
    assert_eq!(console.press(Action::Accept), []);
    let question = Some(Dialog::new(Confirm::ReplaceProgram));
    assert_eq!(*console.screen(), Screen::Import { dialog: question });
    console.press(Action::Back);
    assert_eq!(*console.screen(), Screen::Import { dialog: None });
    assert_eq!(console.step(), Some(ImportStep::Recipe));

    console.press(Action::Accept);
    console.press(Action::Right);
    assert!(Console::asks(&console.press(Action::Accept)));

    console.press(Action::Back);
    let find = console.open_recipe(1, on_console(2, true));
    let installed = Some(RecipeRefusal::Installed);
    assert_eq!(console.shell.recipe_refusal(), installed);
    assert_eq!(console.recipe_page().find(), &find);
    Ok(())
}

#[test]
fn a_program_that_could_not_be_asked_for_can_be_again() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    let find = console.open_recipe(1, Prospect::default());
    assert!(Console::asks(&console.press(Action::Accept)));
    let refused = recipes::Report::NotAsked(find, recipes::NotAsked::NoRoom);
    console.input(Input::Recipe(refused));
    assert_eq!(
        console.kinds(),
        [NoticeKind::CannotInstall(RecipeRefusal::NoRoom)]
    );
    console.settle();
    assert!(Console::asks(&console.press(Action::Accept)));
    Ok(())
}

#[test]
fn the_page_of_a_recipe_goes_with_its_drive() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    console.open_recipe(1, Prospect::default());
    console.drives(&[]);
    assert_eq!(*console.screen(), Screen::Add { dialog: None });
    assert_eq!(console.kinds(), [NoticeKind::DriveRemoved]);
    Ok(())
}

#[test]
fn a_program_refused_for_its_files_takes_the_place_of_its_first_transfer() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    let find = console.open_recipe(1, Prospect::default());
    console.press(Action::Accept);
    let first = program_transfer(1, &find)?;
    let id = first.id;
    console.input(Input::TransferAdded(first));
    let refused = recipes::Report::Refused(id, "Not this copy".to_owned());
    console.input(Input::Recipe(refused));
    let needs = transfers::Stopped::Needs(hearth_library::Need::OtherFiles);
    console.stop_transfer(id, needs)?;
    console.settle();

    console.press(Action::Back);
    console.press(Action::Up);
    assert_eq!(console.shell.add_focus(), Some(AddRow::Transfers));
    console.press(Action::Accept);
    console.press(Action::Accept);
    let options = console.shell.transfer_options().map(|(_, focus)| focus);
    assert_eq!(options, Some(TransferAction::GoOn));
    console.press(Action::Accept);
    assert_eq!(console.step(), Some(ImportStep::Recipe));
    assert_eq!(console.shell.recipe_said(), Some("Not this copy"));
    let report = recipes::Report::Prospect(find.clone(), Some(Prospect::default()));
    console.input(Input::Recipe(report));
    console.settle();
    assert!(Console::asks(&console.press(Action::Accept)));

    let second = program_transfer(2, &find)?;
    let again = second.id;
    assert_ne!(id, again);
    console.input(Input::TransferAdded(second));
    let listed = console.shell.transfers().entries().iter();
    assert_eq!(
        listed.map(|entry| entry.transfer.id).collect::<Vec<_>>(),
        [again]
    );
    assert!(console.shell.transfers_open(), "it opened the page");
    assert_eq!(console.shell.listed_focus(), Some(Listed::Transfer(again)));
    Ok(())
}

#[test]
fn a_program_goes_on_when_its_drive_comes_back() -> ImportResult {
    let recipes = drive_with_recipes()?;
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&recipes));
    let find = console.open_recipe(1, Prospect::default());
    console.press(Action::Accept);
    let transfer = program_transfer(1, &find)?;
    let id = transfer.id;
    console.input(Input::TransferAdded(transfer));
    console.drives(&[]);
    console.stop_transfer(id, transfers::Stopped::OriginGone)?;
    assert!(!console.shell.writing());

    console.drives(&[2]);
    let effects = console.import(Report::Scanned {
        drive: DriveId(2),
        scan: console.scan_of(2),
        found: Some(recipes),
    });
    let starts = Effect::Transfer(transfers::Order::Start(id));
    assert!(effects.contains(&starts), "{effects:?}");
    Ok(())
}

/// A console whose first game is the app of [`drive_with_recipes`], and the
/// transfer of a new version of it.
fn with_an_update() -> Result<(Console, hearth_library::Transfer), Box<dyn std::error::Error>> {
    let mut games = (0..20).map(game).collect::<Result<Vec<_>, _>>()?;
    games[0].id = GameId::of_recipe("example-films");
    games[0].program = Some(hearth_recipe::Kind::App);
    let library = Library::new(games, HashMap::new());
    let console = Console::with(ready(Shell::new(attended()), library, players(1)));
    let find = Find {
        found: drive_with_recipes()?,
        position: 1,
    };
    Ok((console, program_transfer(1, &find)?))
}

#[test]
fn an_app_opens_unless_its_files_are_being_replaced() -> ImportResult {
    let (mut console, update) = with_an_update()?;
    let id = update.id;
    console.input(Input::TransferAdded(update));
    console.focus_in_library(0);
    assert_eq!(console.press(Action::Accept), [Effect::MapNotices]);
    assert_eq!(console.notices(), [(NoticeKind::BeingInstalled, 0)]);

    // Its drive may never come back.
    console.stop_transfer(id, transfers::Stopped::OriginGone)?;
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn an_update_waits_until_its_app_is_closed() -> ImportResult {
    let (mut console, update) = with_an_update()?;
    let start = Effect::Transfer(transfers::Order::Start(update.id));
    console.focus_in_library(0);
    console.press(Action::Accept);
    assert_eq!(console.input(Input::TransferAdded(update)), []);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.input(Input::GameMapped(UNIT.into()));
    assert!(console.kinds().is_empty(), "nothing failed");
    let effects = console.end(Exit::Normal);
    assert!(effects.contains(&start), "{effects:?}");
    Ok(())
}

#[test]
fn an_update_waits_until_it_is_known_what_the_last_shell_left() -> ImportResult {
    let (console, update) = with_an_update()?;
    let id = update.id;
    let library = console.shell.library().clone();
    let mut shell = ready(Shell::new(attended()), library, players(1));
    let effects = shell.handle(GRACE_MS, Input::Transfers(vec![update]));
    assert_eq!(effects, []);
    let effects = shell.handle(GRACE_MS, Input::Recovered(None));
    let start = Effect::Transfer(transfers::Order::Start(id));
    assert!(effects.contains(&start), "{effects:?}");
    Ok(())
}

#[test]
fn an_update_waits_for_the_app_that_a_sleep_keeps_from_being_adopted() -> ImportResult {
    for sleeps_first in [true, false] {
        let (console, update) = with_an_update()?;
        let id = update.id;
        let library = console.shell.library().clone();
        let mut shell = ready(Shell::new(attended()), library, players(1));
        shell.handle(GRACE_MS, Input::Transfers(vec![update]));
        let recovered = Input::Recovered(Some(RecoveredGame {
            game: 0,
            instance: UNIT.into(),
            paused: false,
        }));
        let mut inputs = vec![Input::GoingToSleep, recovered];
        if !sleeps_first {
            inputs.reverse();
        }
        inputs.extend([
            Input::Woke,
            Input::GameMapped(UNIT.into()),
            Input::Foreground(Some(UNIT.into())),
        ]);
        for input in inputs {
            let effects = shell.handle(GRACE_MS, input);
            let start = Effect::Transfer(transfers::Order::Start(id));
            assert!(!effects.contains(&start), "{effects:?}");
        }
        assert_eq!(shell.session_game(), Some(0));
    }
    Ok(())
}

#[test]
fn an_update_waits_for_the_launch_that_follows_another_game() -> ImportResult {
    let (mut console, update) = with_an_update()?;
    console.suspend(1, UNIT);
    console.focus_in_library(0);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::StopGame]);
    assert_eq!(console.input(Input::TransferAdded(update)), []);
    let effects = console.exit(Exit::Normal, UNIT);
    assert_eq!(effects, [Effect::StartGame { game: 0 }]);
    Ok(())
}

#[test]
fn an_app_whose_update_started_since_the_question_does_not_take_over() -> ImportResult {
    let (mut console, update) = with_an_update()?;
    console.suspend(1, UNIT);
    console.focus_in_library(0);
    console.press(Action::Accept);
    let question = Some(Dialog::new(Confirm::Switch { to: 0 }));
    assert!(matches!(console.screen(), Screen::Home { dialog, .. } if *dialog == question));
    console.input(Input::TransferAdded(update));
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::MapNotices]);
    assert_eq!(console.notices(), [(NoticeKind::BeingInstalled, 0)]);
    assert_eq!(console.shell.session_game(), Some(1), "it stays open");
    assert!(matches!(
        console.screen(),
        Screen::Home { dialog: None, .. }
    ));
    Ok(())
}

#[test]
fn a_transfer_leaves_its_room_to_the_one_that_takes_its_place() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    let prospect = Prospect {
        sizes: hearth_library::InstallSizes {
            copied: 10,
            room: 10,
        },
        ..Prospect::default()
    };
    let find = console.open_recipe(1, prospect);
    console.import(Report::FreeSpace(vec![(
        GamesPlace::Console,
        STORAGE_RESERVE + 5,
    )]));
    assert_eq!(console.shell.recipe_refusal(), Some(RecipeRefusal::NoRoom));
    let mut held = program_transfer(1, &find)?;
    held.hold = Some(hearth_library::Hold::Needs(
        hearth_library::Need::OtherFiles,
    ));
    assert_eq!(held.progress.to_write, 10);
    console.input(Input::Transfers(vec![held]));
    assert_eq!(console.shell.recipe_refusal(), None);
    Ok(())
}

#[test]
fn only_the_recipe_that_was_agreed_to_goes_on() -> ImportResult {
    let recipes = drive_with_recipes()?;
    let mut contents = recipes.contents.clone();
    contents.recipes[1].digest = [9; 32];
    let another = Arc::new(Found {
        scan: recipes.scan,
        contents,
    });
    let (mut console, update) = with_an_update()?;
    let id = update.id;
    console.input(Input::TransferAdded(update));
    console.stop_transfer(id, transfers::Stopped::OriginGone)?;
    console.drives(&[1]);
    let came = |console: &mut Console, drive, found: &Arc<Found>| {
        let scan = console.scan_of(drive);
        let effects = console.import(Report::Scanned {
            drive: DriveId(drive),
            scan,
            found: Some(Arc::clone(found)),
        });
        effects.contains(&Effect::Transfer(transfers::Order::Start(id)))
    };
    assert!(!came(&mut console, 1, &another));
    console.drives(&[1, 2]);
    assert!(came(&mut console, 2, &recipes));
    Ok(())
}

#[test]
fn a_program_does_not_change_its_kind() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    // The recipe is that of a game.
    console.open_recipe(0, on_console(1, true));
    let refusal = console.shell.recipe_refusal();
    assert_eq!(refusal, Some(RecipeRefusal::OtherKind));
    Ok(())
}

#[test]
fn a_refusal_shows_once_its_page_is_closed() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    let find = console.open_recipe(1, Prospect::default());
    console.press(Action::Accept);
    console.press(Action::Back);
    assert_eq!(console.step(), Some(ImportStep::Choose));
    let refused = recipes::Report::NotAsked(find, recipes::NotAsked::Unreadable);
    console.input(Input::Recipe(refused));
    let unreadable = NoticeKind::CannotInstall(RecipeRefusal::Unreadable);
    assert_eq!(console.kinds(), [unreadable]);
    Ok(())
}

#[test]
fn the_programs_of_a_drive_are_told_at_home() -> ImportResult {
    let recipes = drive_with_recipes()?;
    let without_games = |recipes: &Found| {
        let mut contents = recipes.contents.clone();
        contents.games.clear();
        Arc::new(Found {
            scan: recipes.scan,
            contents,
        })
    };
    let (mut console, _) = with_an_update()?;
    console.drives(&[1]);
    console.scanned(1, Some(&without_games(&recipes)));
    let only = NoticeKind::ProgramFound("Example Quest".to_owned());
    assert_eq!(console.kinds(), [only]);

    let mut console = Console::new(3)?;
    console.drives(&[1]);
    console.scanned(1, Some(&without_games(&recipes)));
    assert_eq!(console.kinds(), [NoticeKind::ProgramsToInstall(2)]);
    console.drives(&[1, 2]);
    console.scanned(2, Some(&without_games(&recipes)));
    assert_eq!(console.shell.programs_on_drives(), 2, "they bring the same");
    Ok(())
}

#[test]
fn a_copy_that_starts_under_the_power_menu_closes_it() -> ImportResult {
    let mut console = Console::new(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    let find = console.open_recipe(1, Prospect::default());
    console.press(Action::Accept);
    console.shell.power_key_menu();
    assert!(console.shell.power_menu().is_some());
    console.input(Input::TransferAdded(program_transfer(1, &find)?));
    assert_eq!(console.shell.power_menu(), None);
    assert!(console.kinds().contains(&NoticeKind::WaitForImport));
    Ok(())
}

#[test]
fn several_drives_are_offered_until_one_is_left() -> ImportResult {
    let mut console = Console::new(3)?;
    console.drives(&[1, 2, 3]);
    console.open_import();
    assert_eq!(console.step(), Some(ImportStep::SeveralDrives));
    console.press(Action::Down);
    console.drives(&[1, 3]);
    assert_eq!(console.shell.import().focused_drive(), Some(1));
    console.drives(&[3]);
    assert_eq!(console.step(), Some(ImportStep::Reading));
    assert_eq!(console.shell.import().drive(), Some(&usb(3)));
    Ok(())
}

#[test]
fn games_come_to_home_one_by_one_while_the_copy_goes_on_behind_it() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.leave_import();
    let new = hearth_library::Game {
        added: std::time::SystemTime::now(),
        ..game(3)?
    };
    console.import(Report::Imported(new));
    assert_eq!(console.recent()[0], 3, "in front");
    let completed = hearth_library::Game {
        size: 2,
        ..console.shell.library().get(3).ok_or("not listed")?.clone()
    };
    assert_eq!(
        console.import(Report::Imported(completed.clone())),
        [Effect::TitleChanged { game: 3 }]
    );
    assert_eq!(console.shell.library().get(3), Some(&completed));
    assert_eq!(console.shell.library().len(), 4);

    console.press(Action::Quick);
    assert_eq!(
        console.shell.menu_entries(),
        [MenuEntry::Volume],
        "neither sleep nor power off during a write"
    );
    console.press(Action::Back);
    assert_eq!(short_power_press(&mut console), [Effect::MapNotices]);
    assert_eq!(console.kinds(), [NoticeKind::WaitForImport]);

    console.press(Action::Accept);
    console.press(Action::Accept);
    console.press(Action::Accept);
    assert_eq!(console.step(), Some(ImportStep::Copy), "it shows again");
    console.press(Action::Guide);
    assert_eq!(*console.screen(), home());
    let effects = console.import(Report::Finished(report_of(ImportEnd::Completed, 2)?));
    assert_eq!(
        effects,
        [Effect::ScanDrive {
            drive: DriveId(1),
            scan: ScanId(2),
            mounts: usb(1).mounts,
        }],
        "what it holds is on the console now"
    );
    assert_eq!(
        console.kinds(),
        [NoticeKind::ImportFinished {
            imported: 2,
            not_imported: 0,
        }]
    );
    console.press(Action::Quick);
    assert_eq!(
        console.shell.menu_entries(),
        [MenuEntry::Volume, MenuEntry::Sleep, MenuEntry::Power]
    );
    Ok(())
}

/// The save that `player` has of game `index`, on the console or not.
fn save(player: usize, index: usize, title: Option<&str>) -> Result<Save, InvalidGameId> {
    Ok(Save {
        profile: profile(player).id,
        game: game(index)?.id,
        title: title.map(Into::into),
        installed: false,
        size: 1000,
        written: SystemTime::UNIX_EPOCH,
    })
}

impl Console {
    /// The answer to the last thing asked about the storage.
    fn measured(&mut self, saves: &[Save], free: u64) -> Vec<Effect> {
        self.input(Input::Storage(storage::Report::Measured(Some(Usage {
            saves: saves.to_vec(),
            free,
            total: 100_000_000_000,
        }))))
    }

    /// Opens the section of what fills the storage.
    fn open_storage(&mut self, saves: &[Save]) {
        self.open_settings();
        while self.place().0 != Section::Storage {
            self.press(Action::Down);
        }
        self.measured(saves, STORAGE_RESERVE);
    }

    fn kept_titles(&self) -> Vec<Option<&str>> {
        let saves = self.shell.kept_saves().iter();
        saves.map(|save| save.title.as_deref()).collect()
    }
}

/// A library of games of these sizes, in bytes.
fn sized(sizes: &[u64]) -> Result<Library, InvalidGameId> {
    let games = sizes.iter().enumerate().map(|(index, &size)| {
        Ok(Game {
            size,
            ..game(index)?
        })
    });
    Ok(Library::new(
        games.collect::<Result<_, _>>()?,
        HashMap::new(),
    ))
}

#[test]
fn the_games_that_fill_the_storage_are_removed_from_their_list() -> TestResult {
    let shell = ready(Shell::new(attended()), sized(&[5, 30, 20])?, players(1));
    let mut console = Console::with(shell);
    console.open_storage(&[]);
    let other = 100_000_000_000 - STORAGE_RESERVE - 55;
    assert_eq!(console.shell.storage_other(), other);
    console.press(Action::Right);
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::GamesOnConsole)
    );
    console.press(Action::Down);
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::GamesOnConsole),
        "the sizes only tell something"
    );
    console.press(Action::Accept);
    assert_eq!(console.shell.storage_games(), [1, 2, 0]);
    assert_eq!(console.place().1, Place::StorageGames(1));
    console.press(Action::Down);

    let list = *console.screen();
    let remove = |console: &mut Console| {
        console.press(Action::Accept);
        console.press(Action::Right);
        console.press(Action::Accept)
    };
    assert_eq!(remove(&mut console), [Effect::RemoveGame(game(2)?.id)]);
    assert_eq!(*console.screen(), list, "only the dialog closes");
    assert_eq!(console.place().1, Place::StorageGames(0), "the next one");
    assert_eq!(console.shell.storage_other(), other, "until it is measured");
    assert_eq!(
        console.input(Input::Import(Report::Removed {
            id: game(2)?.id,
            kept: None,
        })),
        [Effect::Storage(storage::Command::Measure)]
    );
    remove(&mut console);
    console.measured(&[], STORAGE_RESERVE);
    assert_eq!(console.shell.storage_other(), other, "it still goes");
    assert_eq!(console.place().1, Place::StorageGames(1), "the one before");
    remove(&mut console);
    assert_eq!(console.place().1, Place::Sections, "nothing is left");
    assert_eq!(console.press(Action::Accept), [Effect::Boundary(None)]);
    Ok(())
}

#[test]
fn a_game_with_a_unit_stays_in_the_list_of_the_storage() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.open_storage(&[]);
    console.press(Action::Right);
    console.press(Action::Accept);
    let list = *console.screen();
    assert_eq!(console.place().1, Place::StorageGames(0));
    console.press(Action::Accept);
    assert_eq!(*console.screen(), list);
    assert_eq!(console.notices(), [(NoticeKind::CloseFirst, 0)]);
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(
        *console.screen(),
        Screen::Settings {
            dialog: Some(Dialog::new(Confirm::RemoveGame { game: 1 }))
        }
    );
    Ok(())
}

#[test]
fn a_save_without_a_game_is_deleted_once_confirmed() -> TestResult {
    let mut console = Console::new(1)?;
    let mut playable = save(0, 0, Some("On the console"))?;
    playable.installed = true;
    let saves = [
        save(0, 7, None)?,
        playable.clone(),
        save(0, 8, Some("zelda"))?,
        save(0, 9, Some("Advance"))?,
    ];
    console.open_storage(&saves);
    assert_eq!(
        console.kept_titles(),
        [Some("Advance"), Some("zelda"), None],
        "by title, whatever the case, the lost ones last"
    );
    console.press(Action::Right);
    console.press(Action::Down);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::KeptSaves));
    console.press(Action::Accept);
    console.press(Action::Down);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.press(Action::Accept), [], "on Cancel");
    assert_eq!(console.kept_titles().len(), 3);

    console.press(Action::Accept);
    console.press(Action::Right);
    let delete = |index| {
        Ok::<_, InvalidGameId>(Effect::Storage(storage::Command::DeleteSave {
            profile: profile(0).id,
            game: game(index)?.id,
        }))
    };
    assert_eq!(console.press(Action::Accept), [delete(8)?]);
    assert_eq!(*console.screen(), Screen::SETTINGS);
    assert_eq!(console.kept_titles(), [Some("Advance"), None]);
    assert_eq!(console.place().1, Place::KeptSaves(1), "the next one");

    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [delete(7)?]);
    assert_eq!(console.place().1, Place::KeptSaves(0), "the one before");
    console.measured(&[saves[0].clone(), saves[3].clone()], STORAGE_RESERVE);
    assert_eq!(
        console.kept_titles(),
        [Some("Advance")],
        "an answer from before the last deletion does not count"
    );
    console.input(Input::Storage(storage::Report::SaveNotDeleted));
    assert!(
        console
            .shell
            .notices()
            .iter()
            .any(|notice| notice.kind == NoticeKind::SaveNotDeleted)
    );
    console.measured(&[saves[0].clone(), saves[3].clone()], STORAGE_RESERVE);
    assert_eq!(console.kept_titles(), [Some("Advance"), None]);

    console.press(Action::Accept);
    assert!(console.shell.save_asked().is_some());
    let effects = console.press(Action::Guide);
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Storage(_)))
    );
    assert_eq!(*console.screen(), home());
    Ok(())
}

#[test]
fn a_save_whose_game_comes_back_leaves_the_list_with_its_dialog() -> TestResult {
    let mut console = Console::new(1)?;
    let saves = [save(0, 8, Some("First"))?, save(0, 9, Some("Second"))?];
    console.open_storage(&saves);
    console.press(Action::Right);
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(console.shell.save_asked(), Some(&saves[1]));

    let imported = |index| Ok::<_, InvalidGameId>(Input::Import(Report::Imported(game(index)?)));
    assert_eq!(
        console.input(imported(8)?),
        [Effect::Storage(storage::Command::Measure)]
    );
    console.measured(&saves[1..], STORAGE_RESERVE);
    assert_eq!(
        console.shell.save_asked(),
        Some(&saves[1]),
        "the dialog follows its save"
    );
    console.input(imported(9)?);
    assert_eq!(*console.screen(), Screen::SETTINGS);
    assert_eq!(console.place().1, Place::Rows, "its page closes too");
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::GamesOnConsole)
    );
    Ok(())
}

#[test]
fn the_storage_keeps_its_focused_row_and_its_sizes_within_a_visit() -> TestResult {
    let mut console = Console::new(1)?;
    console.open_storage(&[save(0, 8, Some("Kept"))?]);
    console.press(Action::Right);
    console.press(Action::Down);
    console.press(Action::Back);
    console.press(Action::Down);
    assert_eq!(
        console.press(Action::Up),
        [Effect::Storage(storage::Command::Measure)]
    );
    assert!(console.shell.storage_usage().is_some());
    console.press(Action::Right);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::KeptSaves));

    console.press(Action::Back);
    console.press(Action::Back);
    assert_eq!(*console.screen(), home());
    console.settle();
    console.press(Action::Accept);
    assert_eq!(*console.screen(), Screen::SETTINGS);
    assert_eq!(console.shell.storage_usage(), None);
    Ok(())
}

#[test]
fn the_storage_warns_before_games_cannot_save() -> TestResult {
    let mut console = Console::new(1)?;
    assert_eq!(console.shell.storage_room(), Room::Enough);
    console.open_storage(&[]);
    for (free, room) in [
        (2_000_000_000, Room::Enough),
        (1_999_999_999, Room::AlmostFull),
        (STORAGE_RESERVE, Room::AlmostFull),
        (STORAGE_RESERVE - 1, Room::Full),
    ] {
        console.measured(&[], free);
        assert_eq!(console.shell.storage_room(), room, "{free} bytes free");
    }
    Ok(())
}

#[test]
fn a_drive_still_plugged_in_offers_a_removed_game_again() -> ImportResult {
    let mut console = Console::new(3)?;
    console.drives(&[1]);
    console.scanned(1, Some(&three_games()?));
    let removed = console.recent()[0];
    let id = game(removed)?.id;
    assert_eq!(remove_focused(&mut console), [Effect::RemoveGame(id)]);
    assert_eq!(
        console.import(Report::Removed { id, kept: None }),
        [Effect::ScanDrive {
            drive: DriveId(1),
            scan: ScanId(3),
            mounts: usb(1).mounts,
        }]
    );
    console.import(Report::Imported(game(removed)?));
    assert_eq!(
        console.shell.library().position(&id),
        Some(removed),
        "the game keeps its index"
    );
    Ok(())
}

#[test]
fn a_game_that_could_not_be_removed_shows_again() -> ImportResult {
    let mut console = Console::new(3)?;
    let kept = console.recent()[0];
    let id = game(kept)?.id;
    remove_focused(&mut console);
    console.import(Report::Removed {
        id,
        kept: Some(game(kept)?),
    });
    assert_eq!(console.shell.library().position(&id), Some(kept));
    assert_eq!(console.notices(), [(NoticeKind::NotRemoved, kept)]);
    Ok(())
}

#[test]
fn the_drives_are_read_once_every_removal_ended() -> ImportResult {
    let mut console = Console::new(3)?;
    let games = three_games()?;
    console.drives(&[1]);
    console.scanned(1, Some(&games));
    let ids =
        [console.recent()[0], console.recent()[1]].map(|index| game(index).map(|game| game.id));
    let [first, second] = ids;
    remove_focused(&mut console);
    remove_focused(&mut console);
    console.open_import();
    assert_eq!(
        console.step(),
        Some(ImportStep::Reading),
        "no choice to lose"
    );
    let gone = |id| Report::Removed { id, kept: None };
    assert_eq!(console.import(gone(first?)), []);
    let effects = console.import(gone(second?));
    assert!(matches!(effects[..], [Effect::ScanDrive { .. }]));
    console.scanned(1, Some(&games));
    assert_eq!(console.step(), Some(ImportStep::Choose));
    Ok(())
}

#[test]
fn a_set_that_completes_a_game_before_its_removal_goes_with_it() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.press(Action::Guide);
    console.settle();
    let removed = game(console.recent()[0])?;
    let id = removed.id;
    remove_focused(&mut console);
    console.import(Report::Imported(removed.clone()));
    assert_eq!(console.shell.library().position(&id), None);
    console.import(Report::Removed { id, kept: None });
    assert_eq!(console.shell.library().position(&id), None);
    console.import(Report::Imported(removed));
    assert!(
        console.shell.library().position(&id).is_some(),
        "copied after it"
    );
    Ok(())
}

#[test]
fn a_game_removed_during_a_copy_leaves_the_drives_to_its_end() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.press(Action::Guide);
    console.settle();
    let id = game(console.recent()[0])?.id;
    assert_eq!(remove_focused(&mut console), [Effect::RemoveGame(id)]);
    let removed = Report::Removed { id, kept: None };
    assert_eq!(console.import(removed), []);
    let effects = console.import(Report::Finished(report_of(ImportEnd::Completed, 0)?));
    let scans = |effect: &&Effect| matches!(effect, Effect::ScanDrive { .. });
    assert_eq!(effects.iter().filter(scans).count(), 1);
    Ok(())
}

#[test]
fn a_copy_stops_only_once_confirmed() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.press(Action::Accept);
    let asked = Screen::Import {
        dialog: Some(Dialog::new(Confirm::StopImport)),
    };
    assert_eq!(*console.screen(), asked);
    assert_eq!(console.press(Action::Accept), [], "on Cancel");
    assert_eq!(*console.screen(), Screen::Import { dialog: None });
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::StopImport]);
    assert_eq!(console.press(Action::Accept), [], "it is stopping");
    let stopped = ImportEnd::Interrupted(Interruption::Stopped);
    console.import(Report::Finished(report_of(stopped, 1)?));
    assert_eq!(console.step(), Some(ImportStep::Done));
    console.settle();
    console.leave_import();
    assert_eq!(console.shell.home().system_focus, None, "on the new games");
    Ok(())
}

#[test]
fn an_import_leads_to_its_games_beside_a_paused_one() -> ImportResult {
    let mut console = Console::new(20)?;
    console.suspend(0, UNIT);
    console.copy(&three_games()?);
    let imported = console.recent()[3];
    let mut report = report_of(ImportEnd::Completed, 0)?;
    report.imported = vec![game(imported)?.id];
    console.import(Report::Finished(report));
    console.settle();
    console.leave_import();
    assert_eq!(console.shell.home().system_focus, None);
    assert_eq!(console.shell.home().recent_focus, 3);
    Ok(())
}

#[test]
fn a_drive_removed_during_the_copy_leads_back_to_the_choice_once_it_returns() -> ImportResult {
    let mut console = Console::new(3)?;
    let games = three_games()?;
    let removed = ImportEnd::Interrupted(Interruption::DriveRemoved);
    console.copy(&games);
    console.drives(&[]);
    console.import(Report::Finished(report_of(removed, 1)?));
    assert_eq!(console.step(), Some(ImportStep::DriveRemoved));
    console.drives(&[2]);
    console.update(updates::Report::NotFound(DriveId(2)));
    console.scanned(2, Some(&found(&[])?));
    assert_eq!(console.step(), Some(ImportStep::DriveRemoved));
    assert_eq!(console.kinds(), [NoticeKind::NoGamesFound], "another drive");
    console.drives(&[2, 3]);
    console.scanned(3, Some(&games));
    assert_eq!(console.step(), Some(ImportStep::Choose));

    let mut console = Console::new(3)?;
    console.copy(&games);
    console.press(Action::Back);
    console.drives(&[]);
    console.import(Report::Finished(report_of(removed, 1)?));
    assert_eq!(
        console.kinds(),
        [NoticeKind::RemovedDuringImport {
            imported: 1,
            games: 2,
        }]
    );
    Ok(())
}

#[test]
fn a_full_storage_ends_the_copy() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.import(Report::Finished(report_of(ImportEnd::StorageFull, 1)?));
    assert_eq!(console.step(), Some(ImportStep::StorageFull));
    console.drives(&[]);
    assert_eq!(console.step(), Some(ImportStep::DriveRemoved));
    Ok(())
}

#[test]
fn the_time_left_shows_once_the_rate_is_steady() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    let progress = Report::Progress {
        copied: 100,
        kept: 0,
        total: 400,
    };
    console.wait(4_000);
    console.import(progress.clone());
    assert_eq!(console.shell.import_remaining(), None);
    console.wait(6_000);
    console.import(progress);
    assert_eq!(console.shell.import_remaining(), Some(30));
    console.import(Report::Progress {
        copied: 300,
        kept: 200,
        total: 400,
    });
    assert_eq!(
        console.shell.import_remaining(),
        Some(10),
        "what was there before does not count in the rate"
    );
    Ok(())
}

#[test]
fn the_files_not_imported_scroll_line_by_line() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    let not_imported = |file: &str| NotImported {
        file: hearth_library::FileName {
            file: file.into(),
            entry: None,
        },
        game: None,
        reason: hearth_library::Reason::Damaged,
    };
    console.import(Report::Finished(ImportReport {
        not_imported: ["a", "b", "c"].map(not_imported).into(),
        ..report_of(ImportEnd::Completed, 0)?
    }));
    console.input(Input::ImportLines(2));
    let first_line = |console: &Console| {
        let outcome = console.shell.import().outcome();
        outcome.map(crate::state::Outcome::first_line)
    };
    assert_eq!(console.press(Action::Down), []);
    assert_eq!(first_line(&console), Some(1));
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    console.input(Input::ImportLines(3));
    assert_eq!(first_line(&console), Some(0));
    Ok(())
}

impl Console {
    /// A console with `len` Windows games.
    fn for_windows(len: usize) -> Result<Self, InvalidGameId> {
        let library = library_for_windows(len)?;
        Ok(Self::with(ready(
            Shell::new(attended()),
            library,
            players(1),
        )))
    }

    /// Opens the details of the focused game, whose additions are `additions`.
    fn open_details(&mut self, id: GameId, additions: Additions) {
        self.press(Action::Option);
        self.press(Action::Down);
        assert_eq!(
            self.press(Action::Accept),
            [Effect::Version(VersionCommand::Read(id))]
        );
        self.import(Report::Additions {
            id,
            additions: Some(additions),
        });
        self.settle();
    }

    fn page(&self) -> Option<GamePage> {
        self.shell.options()?.page
    }
}

/// `count` updates of a game, which has a previous version.
fn updates_of_a_game(count: usize) -> Additions {
    let update = |index| Addition {
        name: format!("Update {index}"),
        version: None,
        added: SystemTime::UNIX_EPOCH,
    };
    Additions {
        version: Some("1.1".into()),
        added: (0..count).map(update).collect(),
        previous: Some(PreviousVersion {
            version: Some("1.0".into()),
            size: 1,
        }),
    }
}

#[test]
fn the_player_corrects_which_game_a_find_is_for() -> ImportResult {
    let mut console = Console::for_windows(3)?;
    let ids = [game(0)?.id, game(1)?.id, game(2)?.id];
    let found = found_folders(&[("New", None), ("Update", Some(ids[1]))])?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&found));
    console.press(Action::Option);
    assert_eq!(console.step(), Some(ImportStep::Choose), "on the button");
    console.presses(Action::Down, 2);
    assert_eq!(console.shell.import().goes_into(1), Some(ids[1]));

    console.press(Action::Option);
    assert_eq!(console.step(), Some(ImportStep::Destination));
    let page = console.shell.import().destination().ok_or("no list")?;
    let all = [None, Some(ids[0]), Some(ids[1]), Some(ids[2])];
    assert_eq!((page.games(), page.focus()), (&all[..], 2));
    console.press(Action::Up);
    console.press(Action::Option);
    assert_eq!(console.step(), Some(ImportStep::Destination));
    console.press(Action::Back);
    assert_eq!(console.step(), Some(ImportStep::Choose));
    assert_eq!(
        console.shell.import().goes_into(1),
        Some(ids[1]),
        "unchanged"
    );

    console.press(Action::Option);
    console.press(Action::Up);
    console.press(Action::Accept);
    assert_eq!(console.step(), Some(ImportStep::Choose));
    assert_eq!(console.shell.import().focused_game(), Some(1));
    assert_eq!(console.shell.import().goes_into(1), Some(ids[0]));

    console.presses(Action::Up, 2);
    console.press(Action::Accept);
    let copying = console.shell.import().copying().ok_or("no copy")?;
    let candidates = copying.candidates().iter();
    let into: Vec<_> = candidates.map(|it| it.goes_into().copied()).collect();
    assert_eq!(into, [None, Some(ids[0])]);
    Ok(())
}

#[test]
fn an_emulated_game_goes_into_no_other() -> ImportResult {
    let mut console = Console::for_windows(3)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&three_games()?));
    console.press(Action::Down);
    assert!(!console.shell.offers_destinations());
    console.press(Action::Option);
    assert_eq!(console.step(), Some(ImportStep::Choose));
    Ok(())
}

#[test]
fn a_game_that_changes_cannot_start_and_keeps_its_tile() -> ImportResult {
    let mut console = Console::for_windows(3)?;
    let id = game(0)?.id;
    console.copy(&found_folders(&[("Update", Some(id))])?);
    console.leave_import();
    console.import(Report::Updating(id));
    console.press(Action::Up);
    console.settle();
    console.press(Action::Accept);
    assert_eq!(console.shell.session_game(), None);
    assert_eq!(console.notices(), [(NoticeKind::BeingInstalled, 0)]);

    console.import(Report::Updated(Game {
        size: 7,
        ..windows_game(0)?
    }));
    assert_eq!(console.shell.library().rows().len(), 3);
    assert_eq!(
        console.shell.library().get(0).map(|game| game.size),
        Some(7)
    );
    console.wait(FAILURE_MS);
    console.import(Report::Finished(ImportReport {
        updated: vec![id],
        ..report_of(ImportEnd::Completed, 0)?
    }));
    let updated = NoticeKind::GamesUpdated {
        updated: 1,
        not_imported: 0,
    };
    assert_eq!(console.kinds(), [updated]);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn a_game_left_as_it_was_can_start_again() -> ImportResult {
    let mut console = Console::for_windows(3)?;
    let id = game(0)?.id;
    console.import(Report::Updating(id));
    console.import(Report::Left(id));
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn an_import_of_games_and_updates_counts_them_together() -> ImportResult {
    let mut console = Console::for_windows(3)?;
    let id = game(0)?.id;
    console.copy(&found_folders(&[("New", None), ("Update", Some(id))])?);
    console.import(Report::Imported(windows_game(7)?));
    console.import(Report::Updated(windows_game(0)?));
    console.import(Report::Finished(ImportReport {
        imported: vec![game(7)?.id],
        updated: vec![id],
        ..report_of(ImportEnd::Completed, 0)?
    }));
    let outcome = console.shell.import().outcome().ok_or("no outcome")?;
    assert_eq!((outcome.imported(), outcome.updated()), (2, 0));
    Ok(())
}

#[test]
fn the_details_lead_to_what_was_added_to_a_game() -> TestResult {
    let mut console = Console::for_windows(3)?;
    console.input(Input::AdditionLines(2));
    let id = game(0)?.id;
    console.open_details(id, updates_of_a_game(4));
    assert_eq!(
        console.shell.details_rows(0),
        [DetailsRow::Additions, DetailsRow::Remove]
    );
    console.press(Action::Accept);
    let page = |focus, first_line| Some(GamePage::Additions(AdditionsPage { focus, first_line }));
    assert_eq!(console.page(), page(PreviousRow::GoBack, 0));
    console.presses(Action::Down, 2);
    assert_eq!(console.page(), page(PreviousRow::Delete, 1));
    console.press(Action::Down);
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    assert_eq!(console.page(), page(PreviousRow::Delete, 2));
    console.presses(Action::Up, 3);
    assert_eq!(console.page(), page(PreviousRow::GoBack, 0));
    console.press(Action::Back);
    assert_eq!(
        console.page(),
        Some(GamePage::Details(Some(DetailsRow::Additions)))
    );
    Ok(())
}

#[test]
fn a_game_without_additions_has_no_row_for_them() -> TestResult {
    let mut console = Console::for_windows(3)?;
    console.open_details(game(0)?.id, Additions::default());
    assert_eq!(console.shell.details_rows(0), [DetailsRow::Remove]);
    console.press(Action::Back);
    console.press(Action::Back);
    console.press(Action::Right);
    console.press(Action::Option);
    console.press(Action::Down);
    console.press(Action::Accept);
    console.import(Report::Additions {
        id: game(0)?.id,
        additions: Some(updates_of_a_game(1)),
    });
    assert_eq!(
        console.shell.details_rows(1),
        [DetailsRow::Remove],
        "they are of another game"
    );
    Ok(())
}

#[test]
fn a_game_goes_back_to_its_previous_version() -> TestResult {
    let mut console = Console::for_windows(3)?;
    let id = game(0)?.id;
    console.open_details(id, updates_of_a_game(1));
    console.presses(Action::Accept, 2);
    let dialog = home_dialog(&console).map(|dialog| (dialog.confirm, dialog.focus));
    assert_eq!(
        dialog,
        Some((Confirm::GoBack { game: 0 }, DialogButton::Cancel))
    );
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Version(VersionCommand::GoBack(id))]
    );
    assert_eq!(home_dialog(&console), None);
    assert_eq!(console.page(), Some(GamePage::Details(None)));

    let effects = console.import(Report::WentBack {
        id,
        game: Some(Game {
            size: 3,
            ..windows_game(0)?
        }),
    });
    assert!(effects.contains(&Effect::Version(VersionCommand::Read(id))));
    assert_eq!(
        console.shell.library().get(0).map(|game| game.size),
        Some(3)
    );
    assert_eq!(console.notices(), []);
    Ok(())
}

#[test]
fn a_game_that_could_not_go_back_says_so_and_plays() -> TestResult {
    let mut console = Console::for_windows(3)?;
    let id = game(0)?.id;
    console.open_details(id, updates_of_a_game(1));
    console.presses(Action::Accept, 2);
    console.press(Action::Right);
    console.press(Action::Accept);
    console.import(Report::WentBack { id, game: None });
    assert_eq!(console.notices(), [(NoticeKind::NotWentBack, 0)]);
    console.presses(Action::Back, 2);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn the_previous_version_of_a_game_is_deleted() -> TestResult {
    let mut console = Console::for_windows(3)?;
    let id = game(0)?.id;
    console.open_details(id, updates_of_a_game(1));
    console.press(Action::Accept);
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Version(VersionCommand::DeletePrevious(id))]
    );
    assert_eq!(console.shell.previous_rows(0), []);
    assert!(matches!(console.page(), Some(GamePage::Additions(_))));
    console.import(Report::PreviousDeleted { id, deleted: false });
    assert_eq!(console.notices(), [(NoticeKind::PreviousNotDeleted, 0)]);
    Ok(())
}

#[test]
fn the_page_closes_once_nothing_is_left_on_it() -> TestResult {
    let mut console = Console::for_windows(3)?;
    let newer = Additions {
        added: Vec::new(),
        ..updates_of_a_game(0)
    };
    console.open_details(game(0)?.id, newer);
    console.press(Action::Accept);
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Accept);
    assert_eq!(console.page(), Some(GamePage::Details(None)));
    assert_eq!(console.shell.details_rows(0), [DetailsRow::Remove]);
    Ok(())
}

#[test]
fn a_game_that_is_open_offers_no_way_back() -> TestResult {
    let mut console = Console::for_windows(20)?;
    console.suspend(0, UNIT);
    console.open_details(game(0)?.id, updates_of_a_game(1));
    assert_eq!(console.shell.details_rows(0), [DetailsRow::Additions]);
    console.press(Action::Accept);
    assert_eq!(console.shell.previous_rows(0), []);
    console.press(Action::Accept);
    assert_eq!(home_dialog(&console), None);
    console.end(Exit::Normal);
    assert_eq!(
        console.shell.previous_rows(0),
        [PreviousRow::GoBack, PreviousRow::Delete]
    );
    Ok(())
}

#[test]
fn the_scan_before_the_last_no_longer_counts() -> ImportResult {
    let mut console = Console::new(3)?;
    let games = three_games()?;
    console.copy(&games);
    console.drives(&[1, 2]);
    let before = console.scan_of(2);
    console.import(Report::Finished(report_of(ImportEnd::Completed, 2)?));
    assert_ne!(console.scan_of(2), before, "it is read again");
    console.press(Action::Back);
    console.settle();
    console.import(Report::Scanned {
        drive: DriveId(2),
        scan: before,
        found: Some(Arc::clone(&games)),
    });
    assert!(
        console.shell.import().running_scan(DriveId(2)).is_some(),
        "what it held may be on the console now"
    );
    Ok(())
}

#[test]
fn a_drive_back_before_the_import_ended_leads_to_its_games() -> ImportResult {
    let mut console = Console::new(3)?;
    let games = three_games()?;
    console.copy(&games);
    console.drives(&[]);
    console.drives(&[2]);
    console.scanned(2, Some(&games));
    let removed = ImportEnd::Interrupted(Interruption::DriveRemoved);
    console.import(Report::Finished(report_of(removed, 1)?));
    assert_eq!(console.step(), Some(ImportStep::DriveRemoved));
    console.scanned(2, Some(&games));
    assert_eq!(console.step(), Some(ImportStep::Choose));
    Ok(())
}

#[test]
fn a_drive_there_before_the_removal_leaves_what_it_says() -> ImportResult {
    let mut console = Console::new(3)?;
    let games = three_games()?;
    console.copy(&games);
    console.drives(&[1, 2]);
    console.drives(&[2]);
    let removed = ImportEnd::Interrupted(Interruption::DriveRemoved);
    console.import(Report::Finished(report_of(removed, 1)?));
    console.scanned(2, Some(&games));
    assert_eq!(console.step(), Some(ImportStep::DriveRemoved));
    Ok(())
}

const NOON: Input = Input::Clock {
    date: Date {
        year: 2027,
        month: 1,
        day: 31,
    },
    time: Time {
        hour: 12,
        minute: 0,
    },
};

/// The language the default is not.
fn french() -> Language {
    Language::all()
        .find(|language| language.locale() == "fr_FR")
        .unwrap_or_default()
}

/// A console whose first boot shows `step`, with the controllers 1 and 2.
fn first_boot(step: Step) -> Result<Console, InvalidGameId> {
    let mut shell = Shell::new(attended());
    shell.handle(0, Input::FirstBoot(step));
    for id in [1, 2] {
        for event in [
            ControllerEvent::Connected { id },
            ControllerEvent::Player { id, number: id },
            ControllerEvent::Done,
        ] {
            shell.handle(0, Input::Controller(event));
        }
    }
    Ok(Console::with(ready(shell, library(3)?, players(1))))
}

impl Console {
    fn controller(&mut self, event: ControllerEvent) {
        assert_eq!(self.input(Input::Controller(event)), []);
    }

    /// A of the controller `id`.
    fn accept_of(&mut self, id: u32) -> Vec<Effect> {
        self.controller(ControllerEvent::Active { id });
        self.press(Action::Accept)
    }

    fn first_boot_step(&self) -> Option<Step> {
        self.shell.first_boot().map(FirstBoot::step)
    }

    /// The controller that has the focus, and whether it responds.
    fn focused_controller(&self) -> Option<(u32, bool)> {
        let first_boot = self.shell.first_boot()?;
        let id = first_boot.controller(self.shell.controllers())?;
        Some((id, first_boot.responds(id)))
    }

    fn clock_row(&self) -> Option<ClockRow> {
        self.shell.first_boot().map(FirstBoot::clock_row)
    }

    /// Moves down the date and time step to `row`.
    fn focus_clock_row(&mut self, row: ClockRow) {
        while self.clock_row() != Some(row) {
            assert_eq!(self.press(Action::Down), []);
        }
    }

    /// Edits the date: its day is one more than the clock's.
    fn edit_date(&mut self) {
        self.focus_clock_row(ClockRow::Date);
        assert_eq!(self.press(Action::Accept), [Effect::ReadClock]);
        assert_eq!(self.input(NOON), []);
        assert_eq!(self.press(Action::Up), []);
        assert_eq!(self.shell.editor().map(|editor| editor.date.day), Some(1));
    }
}

#[test]
fn the_first_boot_goes_through_its_steps_to_home_and_records_each() -> TestResult {
    let mut console = first_boot(Step::Language)?;
    assert_eq!(*console.screen(), Screen::FirstBoot);
    assert_eq!(console.first_boot_step(), Some(Step::Language));
    assert_eq!(
        console.accept_of(1),
        [
            Effect::SetLanguage(Language::default()),
            Effect::RecordFirstBoot(Step::Language)
        ]
    );
    assert_eq!(console.first_boot_step(), Some(Step::Controller));
    assert_eq!(console.accept_of(1), [], "the first press only checks it");
    assert_eq!(
        console.accept_of(1),
        [Effect::RecordFirstBoot(Step::Controller)]
    );
    assert_eq!(console.first_boot_step(), Some(Step::DateAndTime));
    assert_eq!(console.clock_row(), Some(ClockRow::TimeZone));
    console.focus_clock_row(ClockRow::Next);
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    assert_eq!(
        console.accept_of(1),
        [Effect::RecordFirstBoot(Step::DateAndTime)]
    );
    assert_eq!(console.first_boot_step(), Some(Step::InterfaceSize));
    assert_eq!(
        console.accept_of(1),
        [
            Effect::StoreSettings,
            Effect::RecordFirstBoot(Step::InterfaceSize)
        ]
    );
    assert_eq!(console.first_boot_step(), Some(Step::Profile));
    assert_eq!(
        console.accept_of(1),
        [Effect::RecordFirstBoot(Step::Profile)],
        "the first profile has a name and a picture already"
    );
    assert_eq!(console.first_boot_step(), Some(Step::Games));
    assert_eq!(console.accept_of(1), [Effect::RecordFirstBoot(Step::Games)]);
    assert_eq!(console.shell.first_boot(), None);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.home().recent_focus, 0);
    Ok(())
}

#[test]
fn the_first_boot_names_the_first_profile_and_gives_it_a_picture() -> TestResult {
    let mut console = first_boot(Step::Profile)?;
    console.input(Input::DefaultName("Profile %1".into()));
    let element = |console: &Console| {
        let first_boot = console.shell.first_boot();
        first_boot.map(FirstBoot::profile_element)
    };
    assert_eq!(element(&console), Some(ProfileElement::Next));

    console.press(Action::Up);
    assert_eq!(console.press(Action::Accept), []);
    assert!(console.shell.first_boot_pictures());
    console.press(Action::Back);
    assert!(!console.shell.first_boot_pictures());
    assert_eq!(element(&console), Some(ProfileElement::Picture));
    console.press(Action::Accept);
    console.press(Action::R1);
    let set = ProfileRequest::SetAvatar {
        profile: profile(0).id,
        avatar: COLLECTIONS[1].pictures[0],
    };
    assert_eq!(console.press(Action::Accept), [Effect::Profile(set)]);
    assert!(!console.shell.first_boot_pictures());

    console.press(Action::Up);
    assert_eq!(console.press(Action::Accept), []);
    assert!(console.shell.is_typing());
    console.typing(text_entry::Input::Typed('a'));
    console.press(Action::Quick);
    assert!(!console.shell.is_typing());
    console.press(Action::Quick);
    assert!(console.shell.is_typing(), "the menu keeps the text");
    let rename = ProfileRequest::Rename {
        profile: profile(0).id,
        name: "Profile 1a".into(),
    };
    assert_eq!(
        console.press(Action::Option),
        [Effect::Profile(rename.clone())]
    );
    assert_eq!(element(&console), Some(ProfileElement::Name));
    console.profiles(ProfileReport::Failed(rename));
    assert_eq!(console.profile_notices(), [NoticeKind::ProfileNotChanged]);
    assert_eq!(console.first_boot_step(), Some(Step::Profile));
    Ok(())
}

#[test]
fn the_first_boot_offers_to_import_the_games_of_a_drive() -> ImportResult {
    let found = three_games()?;
    let mut console = first_boot(Step::Games)?;
    let button = |console: &Console| {
        let games = console.shell.import().new_games();
        let first_boot = console.shell.first_boot();
        first_boot.map(|first_boot| (first_boot.games_button(games), games))
    };
    assert_eq!(button(&console), Some((GamesButton::Home, 0)));
    console.drives(&[1]);
    assert_eq!(button(&console), Some((GamesButton::Home, 0)));
    console.scanned(1, Some(&found));
    assert_eq!(button(&console), Some((GamesButton::Import, 2)));
    assert_eq!(console.kinds(), [], "the button shows the games");
    console.drives(&[]);
    assert_eq!(button(&console), Some((GamesButton::Home, 0)));

    console.press(Action::Up);
    console.drives(&[2]);
    console.scanned(2, Some(&found));
    assert_eq!(
        button(&console),
        Some((GamesButton::PrepareDrive, 2)),
        "the player had moved there"
    );
    console.presses(Action::Down, 2);
    console.press(Action::Quick);
    console.press(Action::Back);
    assert_eq!(button(&console), Some((GamesButton::Home, 2)));
    console.press(Action::Up);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::RecordFirstBoot(Step::Games), Effect::ReadFreeSpace]
    );
    assert_eq!(console.shell.first_boot(), None);
    assert_eq!(console.step(), Some(ImportStep::Choose));
    console.press(Action::Back);
    assert_eq!(*console.screen(), home());
    Ok(())
}

#[test]
fn the_games_of_a_drive_are_announced_on_the_other_steps() -> ImportResult {
    let mut console = first_boot(Step::InterfaceSize)?;
    console.drives(&[1]);
    console.scanned(1, Some(&three_games()?));
    assert_eq!(console.kinds(), [NoticeKind::GamesToImport(2)]);
    Ok(())
}

#[test]
fn the_help_on_drives_leads_back_to_the_last_step() -> TestResult {
    let mut console = first_boot(Step::Games)?;
    console.press(Action::Up);
    assert_eq!(console.press(Action::Accept), []);
    let help = |console: &Console| console.shell.first_boot().map(FirstBoot::help);
    assert_eq!(help(&console), Some(true));
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(help(&console), Some(false));
    assert_eq!(console.first_boot_step(), Some(Step::Games));
    assert_eq!(
        console
            .shell
            .first_boot()
            .map(|first_boot| first_boot.games_button(0)),
        Some(GamesButton::PrepareDrive)
    );
    Ok(())
}

#[test]
fn a_held_direction_does_not_go_on_into_the_next_step() -> TestResult {
    let mut console = first_boot(Step::InterfaceSize)?;
    console.input(Input::Pressed(Action::Down));
    console.press(Action::Accept);
    console.press(Action::Back);
    let scale = |console: &Console| console.shell.first_boot().map(FirstBoot::ui_scale);
    assert_eq!(scale(&console), Some(UiScale::Large));
    console.wait(5_000);
    assert_eq!(scale(&console), Some(UiScale::Large));
    Ok(())
}

#[test]
fn a_language_and_a_size_apply_only_once_chosen() -> TestResult {
    let mut console = first_boot(Step::Language)?;
    assert_eq!(console.press(Action::Down), []);
    assert_eq!(
        console.shell.first_boot().map(FirstBoot::language),
        Some(french())
    );
    assert_eq!(console.shell.language(), Language::default());
    assert_eq!(
        console.press(Action::Accept),
        [
            Effect::SetLanguage(french()),
            Effect::RecordFirstBoot(Step::Language)
        ]
    );
    assert_eq!(console.shell.language(), french());

    let mut console = first_boot(Step::InterfaceSize)?;
    assert_eq!(console.press(Action::Down), []);
    assert_eq!(console.shell.preferences().ui_scale, UiScale::Standard);
    assert_eq!(
        console.press(Action::Accept),
        [
            Effect::StoreSettings,
            Effect::RecordFirstBoot(Step::InterfaceSize)
        ]
    );
    assert_eq!(console.shell.preferences().ui_scale, UiScale::Large);
    Ok(())
}

#[test]
fn back_returns_to_what_led_on_or_to_the_current_value() -> TestResult {
    let mut console = first_boot(Step::Language)?;
    console.press(Action::Down);
    console.press(Action::Accept);
    console.accept_of(2);
    console.accept_of(2);
    console.focus_clock_row(ClockRow::Next);
    console.press(Action::Accept);
    console.press(Action::Down);
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Accept);
    assert_eq!(console.first_boot_step(), Some(Step::Games));

    assert_eq!(console.press(Action::Back), []);
    let element = |console: &Console| {
        let first_boot = console.shell.first_boot();
        first_boot.map(FirstBoot::profile_element)
    };
    assert_eq!(element(&console), Some(ProfileElement::Next));
    assert_eq!(console.press(Action::Back), []);
    let scale = |console: &Console| console.shell.first_boot().map(FirstBoot::ui_scale);
    assert_eq!(scale(&console), Some(UiScale::Larger));
    console.press(Action::Up);
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(console.first_boot_step(), Some(Step::DateAndTime));
    assert_eq!(console.clock_row(), Some(ClockRow::Next));
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(console.first_boot_step(), Some(Step::Controller));
    assert_eq!(console.focused_controller(), Some((2, true)));
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(
        console.shell.first_boot().map(FirstBoot::language),
        Some(french())
    );
    assert_eq!(console.press(Action::Back), [Effect::Boundary(None)]);
    assert_eq!(console.first_boot_step(), Some(Step::Language));

    console.press(Action::Accept);
    assert_eq!(
        console.focused_controller(),
        Some((1, false)),
        "a step left by B starts afresh"
    );
    Ok(())
}

#[test]
fn a_first_boot_resumes_at_a_step_and_back_shows_those_before() -> TestResult {
    let mut console = first_boot(Step::InterfaceSize)?;
    assert_eq!(console.first_boot_step(), Some(Step::InterfaceSize));
    console.press(Action::Back);
    assert_eq!(console.first_boot_step(), Some(Step::DateAndTime));
    assert_eq!(
        console.clock_row(),
        Some(ClockRow::TimeZone),
        "nothing led on from it in this boot"
    );
    console.press(Action::Back);
    assert_eq!(console.focused_controller(), Some((1, false)));
    console.press(Action::Back);
    assert_eq!(console.first_boot_step(), Some(Step::Language));
    Ok(())
}

#[test]
fn a_controller_goes_on_once_it_is_focused_and_responds() -> TestResult {
    let mut console = first_boot(Step::Controller)?;
    assert_eq!(console.focused_controller(), Some((1, false)));
    assert_eq!(console.accept_of(2), []);
    assert_eq!(console.focused_controller(), Some((2, true)));
    assert_eq!(console.accept_of(1), [], "the other one is focused");
    assert_eq!(console.focused_controller(), Some((1, true)));
    assert_eq!(
        console.accept_of(2),
        [],
        "it has answered but lost the focus"
    );
    assert_eq!(console.focused_controller(), Some((2, true)));
    assert_eq!(console.first_boot_step(), Some(Step::Controller));
    console.press(Action::Up);
    assert_eq!(console.focused_controller(), Some((1, true)));
    assert_eq!(
        console.accept_of(1),
        [Effect::RecordFirstBoot(Step::Controller)]
    );
    Ok(())
}

#[test]
fn the_focus_leaves_a_controller_that_is_removed() -> TestResult {
    let mut console = first_boot(Step::Controller)?;
    console.accept_of(2);
    console.disconnect(2);
    assert_eq!(console.focused_controller(), Some((1, false)));
    assert_eq!(console.accept_of(1), []);
    assert_eq!(
        console.accept_of(1),
        [Effect::RecordFirstBoot(Step::Controller)]
    );
    Ok(())
}

#[test]
fn a_keyboard_alone_goes_on_without_a_controller() -> TestResult {
    let mut console = Console::with(opened_at(Step::Controller, library(0)?, attended()));
    assert_eq!(console.focused_controller(), None);
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    assert_eq!(
        console.press(Action::Accept),
        [Effect::RecordFirstBoot(Step::Controller)]
    );
    Ok(())
}

#[test]
fn a_date_and_a_time_are_kept_with_a_and_dropped_with_b() -> TestResult {
    let mut console = first_boot(Step::DateAndTime)?;
    console.edit_date();
    assert_eq!(
        console.press(Action::Left),
        [Effect::Boundary(Some(Direction::Left))]
    );
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(console.shell.editor(), None);
    assert_eq!(console.clock_row(), Some(ClockRow::Date));

    console.edit_date();
    let kept = Date {
        year: 2027,
        month: 1,
        day: 1,
    };
    assert_eq!(
        console.press(Action::Accept),
        [Effect::SetClock(ClockCommand::SetDate(kept))]
    );
    assert_eq!(console.shell.editor(), None);
    assert_eq!(console.clock_row(), Some(ClockRow::Date));

    console.press(Action::Down);
    assert_eq!(console.press(Action::Accept), [Effect::ReadClock]);
    console.input(NOON);
    console.press(Action::Right);
    console.press(Action::Down);
    let kept = Time {
        hour: 12,
        minute: 59,
    };
    assert_eq!(
        console.press(Action::Accept),
        [Effect::SetClock(ClockCommand::SetTime(kept))]
    );
    Ok(())
}

#[test]
fn whatever_opens_over_an_edited_field_drops_its_value() -> TestResult {
    let dropped = |end: fn(&mut Console)| -> TestResult {
        let mut console = first_boot(Step::DateAndTime)?;
        console.edit_date();
        end(&mut console);
        assert_eq!(console.shell.editor(), None);
        assert_eq!(*console.screen(), Screen::FirstBoot);
        assert_eq!(console.shell.power_menu(), None);
        assert_eq!(console.clock_row(), Some(ClockRow::Date));
        Ok(())
    };
    dropped(|console| {
        console.press(Action::Quick);
        assert!(matches!(console.screen(), Screen::QuickAccess { .. }));
        assert_eq!(console.press(Action::Back), [Effect::UnmapMenu]);
    })?;
    dropped(|console| {
        short_power_press(console);
        assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
        console.press(Action::Back);
    })?;
    dropped(|console| {
        console.input(Input::GoingToSleep);
        console.input(Input::Woke);
    })?;
    dropped(|console| {
        console.input(Input::ShuttingDown);
        assert_eq!(*console.screen(), Screen::ShuttingDown);
        assert_eq!(
            console.input(Input::ShutdownCancelled),
            [Effect::TakeInhibitor]
        );
    })
}

#[test]
fn an_answer_that_comes_once_the_focus_has_left_its_row_opens_nothing() -> TestResult {
    let mut console = first_boot(Step::DateAndTime)?;
    console.focus_clock_row(ClockRow::Date);
    assert_eq!(console.press(Action::Accept), [Effect::ReadClock]);
    console.press(Action::Quick);
    console.input(NOON);
    assert_eq!(console.shell.editor(), None);
    console.press(Action::Back);
    console.focus_clock_row(ClockRow::Next);
    console.input(NOON);
    assert_eq!(console.shell.editor(), None);
    Ok(())
}

#[test]
fn left_and_right_change_the_time_format_once_a_press() -> TestResult {
    let mut console = first_boot(Step::DateAndTime)?;
    let of_language = Language::default().hour_cycle();
    assert_eq!(console.shell.hour_cycle(), of_language);
    console.focus_clock_row(ClockRow::TimeFormat);
    assert_eq!(console.press(Action::Accept), []);
    let mut effects = console.input(Input::Pressed(Action::Right));
    effects.extend(console.wait(5_000));
    effects.extend(console.input(Input::Released(Action::Right)));
    assert_eq!(effects, [Effect::StoreSettings]);
    assert_ne!(console.shell.hour_cycle(), of_language);
    assert_eq!(console.press(Action::Left), [Effect::StoreSettings]);
    assert_eq!(console.shell.hour_cycle(), of_language);
    assert_eq!(
        console.shell.settings().preferences.hour_cycle,
        Some(of_language),
        "a choice stays when the language changes"
    );
    Ok(())
}

#[test]
fn a_time_zone_applies_from_its_city_and_b_changes_nothing()
-> Result<(), Box<dyn std::error::Error>> {
    let zones = crate::clock::time_zones(Language::default())?;
    let mut console = first_boot(Step::DateAndTime)?;
    console.input(Input::TimeZone("Europe/Paris".into()));
    let city = |console: &Console| {
        let lists = console.shell.zone_lists()?;
        Some(lists.cities().get(lists.city()?)?.id.clone())
    };

    assert_eq!(console.press(Action::Accept), [Effect::ReadTimeZones]);
    console.input(Input::TimeZones(zones.clone()));
    assert!(console.shell.zone_lists().is_some());
    console.press(Action::Accept);
    assert_eq!(city(&console).as_deref(), Some("Europe/Paris"));
    console.press(Action::Back);
    assert_eq!(city(&console), None);
    assert!(console.shell.zone_lists().is_some(), "back to the regions");
    assert_eq!(console.press(Action::Back), []);
    assert!(console.shell.zone_lists().is_none());
    assert_eq!(console.first_boot_step(), Some(Step::DateAndTime));
    assert_eq!(console.clock_row(), Some(ClockRow::TimeZone));

    console.press(Action::Accept);
    console.input(Input::TimeZones(zones));
    console.press(Action::Accept);
    console.press(Action::Up);
    let chosen = city(&console).ok_or("no city has the focus")?;
    assert_ne!(chosen, "Europe/Paris");
    assert_eq!(
        console.press(Action::Accept),
        [Effect::SetClock(ClockCommand::SetTimeZone(chosen.clone()))]
    );
    assert!(console.shell.zone_lists().is_none());
    assert_eq!(console.clock_row(), Some(ClockRow::TimeZone));
    assert_eq!(
        console.shell.time_zone(),
        chosen,
        "the clock follows at once"
    );
    console.input(clock_answer(&chosen, false));
    assert_eq!(console.shell.time_zone(), "Europe/Paris");
    assert_eq!(kinds(&console), [&NoticeKind::ClockFailed]);
    Ok(())
}

#[test]
fn a_new_console_offers_the_city_of_its_language() -> Result<(), Box<dyn std::error::Error>> {
    let mut console = first_boot(Step::DateAndTime)?;
    console.input(Input::Language(french()));
    console.input(Input::TimeZone("UTC".into()));
    console.press(Action::Accept);
    console.input(Input::TimeZones(crate::clock::time_zones(french())?));
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.shell.time_zone(),
        "UTC",
        "the focus applies nothing"
    );
    assert_eq!(
        console.press(Action::Accept),
        [Effect::SetClock(ClockCommand::SetTimeZone(
            "Europe/Paris".into()
        ))]
    );
    Ok(())
}

fn clock_answer(zone: &str, taken: bool) -> Input {
    Input::ClockAnswered {
        command: ClockCommand::SetTimeZone(zone.into()),
        taken,
    }
}

#[test]
fn a_chosen_time_zone_waits_for_its_own_answer() -> ImportResult {
    let zones = crate::clock::time_zones(Language::default())?;
    let mut console = first_boot(Step::DateAndTime)?;
    let mut choose = |down: usize| {
        console.focus_clock_row(ClockRow::TimeZone);
        console.press(Action::Accept);
        console.input(Input::TimeZones(zones.clone()));
        console.press(Action::Accept);
        for _ in 0..down {
            console.press(Action::Down);
        }
        console.press(Action::Accept);
        console.shell.time_zone().to_owned()
    };
    let first = choose(0);
    let second = choose(1);
    assert_ne!(first, second);
    console.input(Input::TimeZone("Europe/Paris".into()));
    assert_eq!(console.shell.time_zone(), second, "not its answer");
    console.input(clock_answer(&first, true));
    assert_eq!(console.shell.time_zone(), second, "not its answer");
    console.input(Input::ClockAnswered {
        command: ClockCommand::SetTime(Time {
            hour: 12,
            minute: 0,
        }),
        taken: false,
    });
    assert_eq!(console.shell.time_zone(), second, "not its answer");
    console.input(clock_answer(&second, false));
    assert_eq!(console.shell.time_zone(), first, "the last one taken");
    Ok(())
}

fn kinds(console: &Console) -> Vec<&NoticeKind> {
    let notices = console.shell.notices();
    notices.iter().map(|notice| &notice.kind).collect()
}

#[test]
fn a_language_the_system_refuses_goes_back_to_its_own() -> TestResult {
    let mut console = first_boot(Step::Language)?;
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(console.shell.language(), french());
    console.input(Input::LanguageAnswered {
        language: french(),
        taken: false,
    });
    assert_eq!(console.shell.language(), Language::default());
    assert_eq!(kinds(&console), [&NoticeKind::LanguageFailed]);
    assert_eq!(console.first_boot_step(), Some(Step::Controller));
    Ok(())
}

#[test]
fn a_step_done_again_does_not_undo_those_after_it() -> TestResult {
    let mut console = first_boot(Step::InterfaceSize)?;
    console.press(Action::Back);
    assert_eq!(console.first_boot_step(), Some(Step::DateAndTime));
    console.focus_clock_row(ClockRow::Next);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.press(Action::Accept),
        [
            Effect::StoreSettings,
            Effect::RecordFirstBoot(Step::InterfaceSize)
        ]
    );
    Ok(())
}

#[test]
fn a_held_direction_stays_in_the_editor_it_changes() -> TestResult {
    for close in [Action::Accept, Action::Back, Action::Quick] {
        let mut console = first_boot(Step::DateAndTime)?;
        console.focus_clock_row(ClockRow::Time);
        console.press(Action::Accept);
        console.input(NOON);
        assert!(console.shell.editor().is_some());
        console.input(Input::Pressed(Action::Down));
        console.press(close);
        console.wait(5_000);
        assert_eq!(console.clock_row(), Some(ClockRow::Time), "{close:?}");
        if close == Action::Quick {
            assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Volume));
        }
    }
    Ok(())
}

#[test]
fn a_held_direction_does_not_enter_the_editor() -> TestResult {
    let mut console = first_boot(Step::DateAndTime)?;
    console.focus_clock_row(ClockRow::TimeZone);
    console.input(Input::Pressed(Action::Down));
    assert_eq!(console.clock_row(), Some(ClockRow::Date));
    console.press(Action::Accept);
    console.input(NOON);
    let opened = console.shell.editor().cloned();
    assert!(opened.is_some());
    console.wait(5_000);
    assert_eq!(console.shell.editor(), opened.as_ref());
    Ok(())
}

#[test]
fn the_menus_over_the_first_boot_lead_neither_home_nor_to_sleep() -> TestResult {
    let mut console = first_boot(Step::Controller)?;
    console.accept_of(2);
    assert_eq!(console.press(Action::Guide), [], "no home to go to");
    assert_eq!(*console.screen(), Screen::FirstBoot);
    console.press(Action::Quick);
    assert_eq!(console.press(Action::Guide), []);
    assert_eq!(
        console.shell.menu_entries(),
        [MenuEntry::Volume, MenuEntry::Power]
    );
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Volume));
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(
        console.shell.power_rows(),
        [PowerRequest::Restart, PowerRequest::PowerOff]
    );
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    assert_eq!(console.press(Action::Quick), [Effect::UnmapMenu]);
    assert_eq!(*console.screen(), Screen::FirstBoot);
    assert_eq!(console.focused_controller(), Some((2, true)));

    assert_eq!(
        short_power_press(&mut console),
        [Effect::ReadConsole],
        "the power key asks for no sleep"
    );
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Request(PowerRequest::Restart)]
    );
    Ok(())
}

#[test]
fn a_menu_that_closes_over_a_list_of_choices_focuses_the_current_one() -> TestResult {
    let mut console = first_boot(Step::Language)?;
    let focused = |console: &Console| console.shell.first_boot().map(FirstBoot::language);
    console.press(Action::Down);
    console.press(Action::Quick);
    assert_eq!(focused(&console), Some(french()), "it shows under the menu");
    console.press(Action::Back);
    assert_eq!(focused(&console), Some(Language::default()));
    console.press(Action::Down);
    short_power_press(&mut console);
    console.press(Action::Back);
    assert_eq!(focused(&console), Some(Language::default()));
    Ok(())
}

#[test]
fn the_console_sleeps_again_once_the_first_boot_is_done() -> TestResult {
    let mut console = first_boot(Step::Games)?;
    console.press(Action::Accept);
    assert_eq!(
        short_power_press(&mut console),
        [Effect::Request(PowerRequest::Sleep)]
    );
    Ok(())
}

const VOLUME_UP: LevelKey = LevelKey::Step {
    level: Level::Volume,
    up: true,
};
const VOLUME_DOWN: LevelKey = LevelKey::Step {
    level: Level::Volume,
    up: false,
};
const BRIGHTNESS_UP: LevelKey = LevelKey::Step {
    level: Level::Brightness,
    up: true,
};

fn heard(percent: u8) -> Volume {
    Volume {
        percent,
        muted: false,
    }
}

fn muted(percent: u8) -> Volume {
    Volume {
        percent,
        muted: true,
    }
}

impl Console {
    /// What the sound server and the backlight answer to `effects`.
    fn answer(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::SetVolume(volume) => self.input(Input::Volume(Some(*volume))),
                Effect::SetBrightness(percent) => self.input(Input::Brightness(Some(*percent))),
                _ => continue,
            };
        }
    }

    fn hold_level_key(&mut self, key: LevelKey) -> Vec<Effect> {
        let effects = self.input(Input::LevelKey { key, pressed: true });
        self.answer(&effects);
        effects
    }

    fn release_level_key(&mut self, key: LevelKey) {
        let released = self.input(Input::LevelKey {
            key,
            pressed: false,
        });
        assert_eq!(released, []);
    }

    /// A press of a level key and its release, answered.
    fn press_level_key(&mut self, key: LevelKey) -> Vec<Effect> {
        let effects = self.hold_level_key(key);
        self.release_level_key(key);
        effects
    }

    /// Lets `ms` pass with a level key held, every change answered; returns
    /// the effects.
    fn wait_answered(&mut self, ms: u64) -> Vec<Effect> {
        let end = self.now + ms;
        let mut effects = Vec::new();
        while let Some(deadline) = self.shell.next_deadline_ms().filter(|&at| at <= end) {
            let ticked = self.wait(deadline - self.now);
            self.answer(&ticked);
            effects.extend(ticked);
        }
        self.now = end;
        effects
    }
}

fn console_at(volume: Volume) -> Result<Console, InvalidGameId> {
    let mut console = handheld(20)?;
    console.input(Input::Volume(Some(volume)));
    console.input(Input::Brightness(Some(50)));
    Ok(console)
}

#[test]
fn a_volume_key_shows_the_indicator_until_a_while_after_the_last_change() -> TestResult {
    let mut console = console_at(heard(50))?;
    assert_eq!(
        console.press_level_key(VOLUME_UP),
        [Effect::SetVolume(heard(55)), Effect::MapNotices]
    );
    assert_eq!(console.shell.level_indicator(), Some(Level::Volume));
    assert_eq!(console.wait(INDICATOR_MS - 1), []);
    assert_eq!(
        console.press_level_key(VOLUME_DOWN),
        [Effect::SetVolume(heard(50))]
    );
    assert_eq!(console.wait(INDICATOR_MS - 1), []);
    assert_eq!(console.shell.level_indicator(), Some(Level::Volume));
    assert_eq!(console.wait(1), [Effect::UnmapNotices]);
    assert_eq!(console.shell.level_indicator(), None);
    assert_eq!(console.shell.next_deadline_ms(), None);
    Ok(())
}

#[test]
fn a_change_the_keys_did_not_make_shows_no_indicator() -> TestResult {
    let mut console = console_at(heard(50))?;
    assert_eq!(console.input(Input::Volume(Some(heard(20)))), []);
    assert_eq!(console.input(Input::Brightness(Some(20))), []);
    assert_eq!(console.shell.level_indicator(), None);
    Ok(())
}

#[test]
fn a_held_volume_key_repeats_like_a_direction() -> TestResult {
    let mut console = console_at(heard(0))?;
    console.hold_level_key(VOLUME_UP);
    assert_eq!(console.wait_answered(REPEAT_DELAY_MS - 1), []);
    console.wait_answered(1080 - (REPEAT_DELAY_MS - 1));
    // 400 to 960 every 80 ms (8 repeats), then 1040 and 1080.
    assert_eq!(console.shell.volume(), Some(heard(5 * (1 + 8 + 2))));
    console.release_level_key(VOLUME_UP);
    assert_eq!(
        console.wait_answered(INDICATOR_MS),
        [Effect::UnmapNotices],
        "the release stops it"
    );
    Ok(())
}

#[test]
fn another_level_key_takes_over_the_repeat() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.hold_level_key(VOLUME_UP);
    console.wait_answered(300);
    console.hold_level_key(VOLUME_DOWN);
    console.release_level_key(VOLUME_UP);
    console.wait_answered(REPEAT_DELAY_MS);
    assert_eq!(console.shell.volume(), Some(heard(45)));
    console.hold_level_key(LevelKey::Mute);
    assert_eq!(console.shell.volume(), Some(muted(45)));
    assert_eq!(
        console.wait_answered(INDICATOR_MS),
        [Effect::UnmapNotices],
        "mute does not repeat"
    );
    Ok(())
}

#[test]
fn a_held_direction_and_a_held_volume_key_repeat_together() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.input(Input::Pressed(Action::Right));
    console.hold_level_key(VOLUME_UP);
    console.wait_answered(REPEAT_DELAY_MS);
    assert_eq!(console.shell.home().recent_focus, 2);
    assert_eq!(console.shell.volume(), Some(heard(60)));
    Ok(())
}

#[test]
fn a_press_at_the_limit_nudges_the_indicator_and_a_held_key_stops_there() -> TestResult {
    let mut console = console_at(heard(95))?;
    console.hold_level_key(VOLUME_UP);
    assert_eq!(console.shell.volume(), Some(heard(100)));
    assert_eq!(
        console.wait_answered(INDICATOR_MS),
        [Effect::UnmapNotices],
        "reaching the limit is silent, and does not keep the indicator"
    );
    console.release_level_key(VOLUME_UP);
    assert_eq!(
        console.hold_level_key(VOLUME_UP),
        [Effect::LevelBoundary(Direction::Right), Effect::MapNotices]
    );
    assert_eq!(console.wait_answered(INDICATOR_MS), [Effect::UnmapNotices]);
    console.input(Input::Volume(Some(heard(0))));
    assert_eq!(
        console.press_level_key(VOLUME_DOWN)[0],
        Effect::LevelBoundary(Direction::Left)
    );
    Ok(())
}

#[test]
fn mute_keeps_the_level() -> TestResult {
    let mut console = console_at(heard(40))?;
    console.press_level_key(LevelKey::Mute);
    assert_eq!(console.shell.volume(), Some(muted(40)));
    assert_eq!(console.shell.level_indicator(), Some(Level::Volume));
    console.press_level_key(VOLUME_DOWN);
    assert_eq!(console.shell.volume(), Some(muted(35)));
    console.press_level_key(LevelKey::Mute);
    assert_eq!(console.shell.volume(), Some(heard(35)));
    console.press_level_key(LevelKey::Mute);
    console.press_level_key(VOLUME_UP);
    assert_eq!(console.shell.volume(), Some(heard(40)));
    Ok(())
}

#[test]
fn a_change_of_the_other_level_takes_the_indicator() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.press_level_key(VOLUME_UP);
    console.wait(1000);
    assert_eq!(
        console.press_level_key(BRIGHTNESS_UP),
        [Effect::SetBrightness(55)]
    );
    assert_eq!(console.shell.level_indicator(), Some(Level::Brightness));
    assert_eq!(console.wait(INDICATOR_MS - 1), []);
    assert_eq!(console.wait(1), [Effect::UnmapNotices]);
    Ok(())
}

#[test]
fn a_level_key_does_nothing_without_its_level() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.press_level_key(VOLUME_UP);
    assert_eq!(
        console.input(Input::Volume(None)),
        [Effect::UnmapNotices],
        "the output went"
    );
    assert_eq!(console.hold_level_key(VOLUME_UP), []);
    assert_eq!(console.press_level_key(LevelKey::Mute), []);
    console.dock();
    assert_eq!(
        console.hold_level_key(BRIGHTNESS_UP),
        [],
        "the panel is off"
    );
    assert_eq!(console.shell.next_deadline_ms(), None);
    Ok(())
}

#[test]
fn a_volume_key_acts_during_play_without_a_pause() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.play(0, UNIT);
    console.hold_level_key(VOLUME_UP);
    assert_eq!(console.shell.level_indicator(), Some(Level::Volume));
    assert_eq!(
        console.wait_answered(REPEAT_DELAY_MS),
        [Effect::SetVolume(heard(60))]
    );
    assert_eq!(*console.screen(), Screen::Playing);
    Ok(())
}

#[test]
fn a_volume_key_acts_during_a_launch() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.press(Action::Accept);
    console.press_level_key(VOLUME_UP);
    assert_eq!(console.shell.level_indicator(), Some(Level::Volume));
    assert!(matches!(console.screen(), Screen::Launching { .. }));
    Ok(())
}

#[test]
fn the_rows_of_quick_access_stand_for_the_indicator() -> TestResult {
    let mut console = console_at(heard(90))?;
    console.press_level_key(VOLUME_UP);
    assert_eq!(
        console.press(Action::Quick),
        [Effect::MapMenu, Effect::ReadConsole, Effect::UnmapNotices],
        "the indicator goes as the menu opens"
    );
    assert_eq!(
        console.press_level_key(VOLUME_UP),
        [Effect::SetVolume(heard(100))]
    );
    assert_eq!(
        console.press_level_key(VOLUME_UP),
        [Effect::LevelBoundary(Direction::Right)]
    );
    assert_eq!(console.shell.level_indicator(), None);
    console.press(Action::Back);
    assert_eq!(console.shell.level_indicator(), None);
    Ok(())
}

#[test]
fn a_held_volume_key_goes_on_as_quick_access_opens() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.hold_level_key(VOLUME_UP);
    console.press(Action::Quick);
    console.wait_answered(REPEAT_DELAY_MS);
    assert_eq!(console.shell.volume(), Some(heard(60)));
    Ok(())
}

#[test]
fn a_notice_keeps_its_time_under_the_indicator() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.play(0, UNIT);
    console.end(Exit::GpuFailed);
    console.wait(FAILURE_MS - 1000);
    assert_eq!(
        console.press_level_key(VOLUME_UP),
        [Effect::SetVolume(heard(55))],
        "the layer is mapped already"
    );
    assert_eq!(console.wait(INDICATOR_MS), []);
    assert_eq!(console.notices(), [(NoticeKind::DisplayFailed, 0)]);
    assert_eq!(console.shell.next_deadline_ms(), Some(console.now + 1000));
    assert_eq!(console.wait(1000), [Effect::UnmapNotices]);
    Ok(())
}

#[test]
fn a_notice_that_arrives_under_the_indicator_shows_after_it_for_its_full_time() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.play(0, UNIT);
    console.press_level_key(VOLUME_UP);
    console.end(Exit::GpuFailed);
    assert_eq!(console.notices(), []);
    assert_eq!(console.wait(INDICATOR_MS), []);
    assert_eq!(console.notices(), [(NoticeKind::DisplayFailed, 0)]);
    assert_eq!(
        console.shell.next_deadline_ms(),
        Some(console.now + FAILURE_MS)
    );
    Ok(())
}

#[test]
fn a_notice_replaced_under_the_indicator_shows_after_it_for_its_full_time() -> TestResult {
    let mut console = console_at(heard(50))?;
    let refused = Input::RequestRefused(PowerRequest::Sleep);
    console.input(refused.clone());
    console.wait(1000);
    console.press_level_key(VOLUME_UP);
    console.input(refused);
    assert_eq!(console.notices(), []);
    console.wait(INDICATOR_MS);
    assert_eq!(console.shell.notices().len(), 1);
    assert_eq!(
        console.shell.next_deadline_ms(),
        Some(console.now + FAILURE_MS)
    );
    Ok(())
}

#[test]
fn an_info_notice_outlasts_a_long_indicator_and_shows_for_its_full_time() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.press_level_key(VOLUME_UP);
    console.connect_television();
    console.configured(1, &[TELEVISION], TELEVISION);
    while console.now < 2 * INFO_MS {
        console.press_level_key(LevelKey::Mute);
        console.wait(INDICATOR_MS - 1);
    }
    assert_eq!(console.shell.notices(), []);
    console.wait(1);
    let kinds: Vec<_> = console.shell.notices().iter().map(|n| &n.kind).collect();
    assert!(matches!(kinds[..], [NoticeKind::NowShowing(_)]));
    assert_eq!(
        console.shell.next_deadline_ms(),
        Some(console.now + INFO_MS)
    );
    Ok(())
}

#[test]
fn sleep_withdraws_the_indicator_and_the_level_keys_wait_for_the_wake() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.hold_level_key(VOLUME_UP);
    let asleep = console.input(Input::GoingToSleep);
    assert!(asleep.contains(&Effect::UnmapNotices));
    assert_eq!(console.shell.level_indicator(), None);
    assert_eq!(console.shell.next_deadline_ms(), None, "nothing repeats");
    assert_eq!(console.press_level_key(VOLUME_UP), []);
    console.now += 10_000;
    console.input(Input::Woke);
    console.now += 300;
    assert_eq!(
        console.press_level_key(VOLUME_UP),
        [],
        "the press that woke the console"
    );
    assert_eq!(
        console.press_level_key(VOLUME_UP),
        [Effect::SetVolume(heard(60)), Effect::MapNotices]
    );
    Ok(())
}

#[test]
fn a_shutdown_withdraws_the_indicator_and_ends_the_level_keys() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.hold_level_key(VOLUME_UP);
    assert!(shut_down(&mut console).contains(&Effect::UnmapNotices));
    assert_eq!(console.shell.next_deadline_ms(), None);
    assert_eq!(console.press_level_key(VOLUME_DOWN), []);
    assert_eq!(console.shell.level_indicator(), None);
    Ok(())
}

/// Asks the library to make the `number`th profile the current one.
fn make_current(number: usize) -> Effect {
    Effect::Profile(ProfileRequest::MakeCurrent(profile(number).id))
}

/// The `number`th profile, which played `games` last, the last one first.
fn player(number: usize, games: &[usize]) -> Result<Player, InvalidGameId> {
    let history = games
        .iter()
        .zip((0..=100).rev())
        .map(|(&index, seconds)| Ok((game(index)?.id, played(seconds))))
        .collect::<Result<_, InvalidGameId>>()?;
    Ok(Player {
        profile: profile(number).id,
        history,
    })
}

impl Console {
    /// A console with two profiles: game 1 of the first one, which is
    /// current, is suspended and focused, before game 0.
    fn with_a_game_suspended() -> Result<Self, InvalidGameId> {
        let mut console = Self::new(20)?;
        console.suspend(1, UNIT);
        console.profiles(ProfileReport::Added(profile(1)));
        console.press(Action::Back);
        console.presses(Action::Left, ROW_SLOTS);
        console.settle();
        assert_eq!(console.recent()[..2], [1, 0]);
        Ok(console)
    }

    /// Opens Profiles from its button on home.
    fn open_profiles(&mut self) {
        while self.shell.home().system_focus != Some(SystemButton::Profile) {
            self.press(Action::Up);
        }
        self.settle();
        assert_eq!(self.press(Action::Accept), []);
        assert_eq!(*self.screen(), profiles());
    }

    /// Chooses the profile whose tile is `steps` after the focused one.
    fn choose_after(&mut self, steps: usize) -> Vec<Effect> {
        self.presses(Action::Right, steps);
        self.press(Action::Accept)
    }

    /// Opens the page of the profile whose tile is `steps` after the focused
    /// one.
    fn open_page_after(&mut self, steps: usize) {
        self.presses(Action::Right, steps);
        assert_eq!(self.press(Action::Action), []);
        assert_eq!(self.shell.profiles().place(), ProfilesPlace::Page);
    }

    /// Opens the pictures from the page of a profile.
    fn open_pictures(&mut self) {
        self.press(Action::Down);
        assert_eq!(self.press(Action::Accept), []);
        assert_eq!(self.shell.profiles().place(), ProfilesPlace::Picture);
    }

    /// Removes the profile whose page shows.
    fn remove(&mut self) -> Vec<Effect> {
        self.presses(Action::Down, 2);
        assert_eq!(self.shell.profile_row(), ProfileRow::Remove);
        self.press(Action::Accept);
        self.confirm()
    }

    /// Chooses the button that acts of the dialog that shows.
    fn confirm(&mut self) -> Vec<Effect> {
        self.press(Action::Right);
        self.settle();
        self.press(Action::Accept)
    }

    fn profiles(&mut self, report: ProfileReport) -> Vec<Effect> {
        self.input(Input::Profile(report))
    }

    /// The library made the `number`th profile, which played `games`, the
    /// current one.
    fn made_current(
        &mut self,
        number: usize,
        games: &[usize],
    ) -> Result<Vec<Effect>, InvalidGameId> {
        Ok(self.profiles(ProfileReport::MadeCurrent(player(number, games)?)))
    }

    fn current(&self) -> usize {
        self.shell.profiles().current_index()
    }

    /// The profiles shown.
    fn profiles_listed(&self) -> Vec<ProfileId> {
        let listed = self.shell.profiles().listed();
        listed.map(|profile| profile.id).collect()
    }

    fn profile_notices(&self) -> Vec<NoticeKind> {
        let notices = self.shell.notices().iter();
        notices
            .filter(|notice| notice.subject == Subject::Profiles)
            .map(|notice| notice.kind.clone())
            .collect()
    }
}

fn profiles() -> Screen {
    Screen::Profiles { dialog: None }
}

fn is_launching(game: usize) -> impl Fn(&Screen) -> bool {
    move |screen| matches!(screen, Screen::Launching(launch) if launch.game == game)
}

#[test]
fn profiles_opens_on_the_current_profile_and_back_leads_to_its_button() -> TestResult {
    let mut console = Console::with_profiles(3, 3)?;
    console.open_profiles();
    assert_eq!(console.shell.profiles().focus(), 0);
    assert_eq!(
        console.press(Action::Left),
        [Effect::Boundary(Some(Direction::Left))]
    );
    console.presses(Action::Right, 3);
    assert!(console.shell.profiles().add_tile());
    assert_eq!(console.shell.profiles().focus(), 3, "Add a profile");
    assert_eq!(
        console.press(Action::Right),
        [Effect::Boundary(Some(Direction::Right))]
    );
    assert_eq!(console.press(Action::Action), [], "nothing to edit there");
    console.press(Action::Back);
    assert_eq!(*console.screen(), home());
    assert_eq!(
        console.shell.home().system_focus,
        Some(SystemButton::Profile)
    );
    Ok(())
}

#[test]
fn a_profile_chosen_shows_home_with_its_games_on_the_first_slot() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.press(Action::Right);
    console.open_profiles();
    assert_eq!(console.choose_after(1), [make_current(1)]);
    assert_eq!(*console.screen(), profiles(), "not before it is stored");
    assert_eq!(console.current(), 0);
    assert_eq!(console.made_current(1, &[2, 1])?, [Effect::HistoryChanged]);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.current(), 1);
    assert_eq!(console.recent(), [2, 1, 0]);
    assert_eq!(console.shell.home().system_focus, None);
    assert_eq!(console.shell.home().recent_focus, 0);
    Ok(())
}

#[test]
fn the_current_profile_chosen_shows_home_and_changes_nothing() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.press(Action::Right);
    console.open_profiles();
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.home().recent_focus, 0);
    assert_eq!(console.shell.profiles().waiting(), None);
    Ok(())
}

#[test]
fn a_change_of_profile_that_takes_long_shows_the_spinner_on_its_tile() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.open_profiles();
    console.choose_after(1);
    console.wait(SPINNER_AFTER_MS - 1);
    assert_eq!(console.shell.profiles().spinner(), None);
    console.wait(1);
    assert_eq!(console.shell.profiles().spinner(), Some(1));
    console.made_current(1, &[])?;
    console.wait(SPINNER_MINIMUM_MS - 1);
    assert_eq!(console.shell.profiles().spinner(), Some(1));
    console.wait(1);
    assert_eq!(console.shell.profiles().spinner(), None);
    Ok(())
}

#[test]
fn a_later_choice_of_profile_replaces_the_one_that_waits() -> TestResult {
    let mut console = Console::with_profiles(3, 3)?;
    console.open_profiles();
    assert_eq!(console.choose_after(1), [make_current(1)]);
    assert_eq!(console.choose_after(1), [], "one change at a time");
    assert_eq!(
        console.made_current(1, &[])?,
        [Effect::HistoryChanged, make_current(2)]
    );
    assert_eq!(*console.screen(), profiles());
    console.made_current(2, &[])?;
    assert_eq!((console.current(), console.screen()), (2, &home()));
    Ok(())
}

#[test]
fn the_profile_that_was_current_can_be_chosen_back_during_a_change() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.open_profiles();
    console.choose_after(1);
    console.press(Action::Left);
    console.press(Action::Accept);
    assert_eq!(
        console.made_current(1, &[])?,
        [Effect::HistoryChanged, make_current(0)]
    );
    console.made_current(0, &[])?;
    assert_eq!(console.current(), 0);
    Ok(())
}

#[test]
fn another_profile_chosen_with_a_game_open_asks_to_close_it_first() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.open_profiles();
    assert_eq!(console.choose_after(1), []);
    let asks = Dialog::new(Confirm::SwitchProfile { to: profile(1).id });
    assert_eq!(*console.screen(), Screen::Profiles { dialog: Some(asks) });
    console.press(Action::Accept);
    assert_eq!(*console.screen(), profiles(), "Cancel has the focus");
    assert_eq!(console.shell.profiles().waiting(), None);

    console.press(Action::Accept);
    assert_eq!(console.confirm(), [Effect::StopGame]);
    assert_eq!(*console.screen(), profiles());
    assert_eq!(console.current(), 0);
    console.wait(SPINNER_AFTER_MS);
    assert_eq!(console.shell.profiles().spinner(), Some(1));
    assert_eq!(console.exit(Exit::Normal, UNIT), [make_current(1)]);
    console.made_current(1, &[2])?;
    assert_eq!((console.current(), console.screen()), (1, &home()));
    assert_eq!(console.recent()[0], 2);
    Ok(())
}

#[test]
fn a_change_of_profile_leaves_the_player_where_they_went_meanwhile() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.press(Action::Right);
    console.open_profiles();
    console.choose_after(1);
    console.confirm();
    console.press(Action::Back);
    console.press(Action::Down);
    console.open_settings();
    assert_eq!(
        console.exit(Exit::Normal, UNIT).last(),
        Some(&make_current(1))
    );
    console.made_current(1, &[])?;
    assert_eq!(
        (console.current(), console.screen()),
        (1, &Screen::SETTINGS)
    );
    console.press(Action::Back);
    console.press(Action::Back);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.home().system_focus, None, "a fresh focus");
    assert_eq!(console.shell.home().recent_focus, 0);
    Ok(())
}

#[test]
fn a_change_of_profile_under_who_plays_leaves_the_focus_on_its_game() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.open_profiles();
    console.choose_after(1);
    console.confirm();
    console.press(Action::Back);
    console.press(Action::Down);
    console.presses(Action::Right, 2);
    let game = console.recent()[2];
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.exit(Exit::Normal, UNIT).last(),
        Some(&make_current(1))
    );
    console.made_current(1, &[])?;
    assert_eq!(console.shell.who_plays(), Some((game, 1)));
    let focused = |console: &Console| console.recent()[console.shell.home().recent_focus];
    assert_eq!(focused(&console), game);
    console.settle();
    assert_eq!(console.press(Action::Accept), [Effect::StartGame { game }]);
    assert_eq!(focused(&console), game);
    Ok(())
}

#[test]
fn a_profile_chosen_while_a_game_closes_waits_for_its_end() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(1, UNIT);
    console.profiles(ProfileReport::Added(profile(1)));
    console.press(Action::Quick);
    console.choose(MenuEntry::CloseGame);
    console.confirm();
    let stops = console.input(Input::Foreground(None));
    assert!(stops.contains(&Effect::StopGame));
    console.press(Action::Back);
    console.open_profiles();
    assert_eq!(console.choose_after(1), [], "no dialog: it closes already");
    assert_eq!(*console.screen(), profiles());
    assert_eq!(
        console.exit(Exit::Normal, UNIT).last(),
        Some(&make_current(1))
    );
    Ok(())
}

#[test]
fn a_failed_stop_drops_the_change_of_profile_that_waited() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.open_profiles();
    console.choose_after(1);
    console.confirm();
    console.input(Input::GameStopFailed);
    assert_eq!(console.notices(), [(NoticeKind::CloseFailed, 1)]);
    assert_eq!(*console.screen(), profiles());
    assert_eq!(console.shell.suspended_game(), Some(1));
    assert_eq!(console.shell.profiles().waiting(), None);
    assert_eq!(console.exit(Exit::Normal, UNIT), []);
    assert_eq!(console.current(), 0);
    Ok(())
}

#[test]
fn a_game_that_ends_closes_the_dialog_to_switch_profiles_without_acting() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.open_profiles();
    console.choose_after(1);
    console.press(Action::Quick);
    console.exit(Exit::Normal, UNIT);
    console.press(Action::Quick);
    assert_eq!(*console.screen(), profiles());
    assert_eq!(console.shell.profiles().waiting(), None);
    Ok(())
}

#[test]
fn a_game_asks_who_plays_with_several_profiles_only() -> TestResult {
    let mut console = Console::new(3)?;
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }]
    );

    let mut console = Console::with_profiles(3, 3)?;
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(*console.screen(), home());
    assert_eq!(
        console.shell.who_plays(),
        Some((1, 0)),
        "the current profile"
    );
    for edge in [Action::Left, Action::Up, Action::Down] {
        assert_eq!(console.press(edge), [Effect::Boundary(edge.direction())]);
    }
    console.press(Action::Right);
    console.press(Action::Back);
    assert_eq!(console.shell.who_plays(), None);
    assert_eq!(console.shell.home().recent_focus, 1);
    assert_eq!(console.shell.profiles().waiting(), None);

    console.press(Action::Accept);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 1 }],
        "the current profile plays at once"
    );
    Ok(())
}

#[test]
fn a_game_starts_once_the_profile_that_plays_it_is_stored() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.press(Action::Accept);
    assert_eq!(console.choose_after(1), [make_current(1)]);
    assert!(is_launching(0)(console.screen()));
    assert_eq!(
        console.made_current(1, &[2])?,
        [Effect::StartGame { game: 0 }]
    );
    assert_eq!(console.current(), 1);
    assert_eq!(console.recent(), [0, 1, 2], "home keeps still for a launch");

    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.input(Input::GameMapped(UNIT.into()));
    assert_eq!(console.recent(), [0, 1, 2], "nor under the cross-fade");
    assert!(
        console
            .input(Input::Foreground(Some(UNIT.into())))
            .contains(&Effect::HistoryChanged)
    );
    assert_eq!(
        console.recent(),
        [0, 2, 1],
        "the game open, then those they played"
    );
    Ok(())
}

#[test]
fn a_launch_cancelled_before_its_profile_is_stored_starts_nothing() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.press(Action::Right);
    console.press(Action::Accept);
    console.choose_after(1);
    console.wait(SPINNER_AFTER_MS);
    console.press(Action::Back);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.made_current(1, &[])?, [Effect::HistoryChanged]);
    assert_eq!(console.current(), 1, "the choice stands");
    assert_eq!(console.shell.home().recent_focus, 0);
    assert_eq!(console.shell.session_game(), None);
    Ok(())
}

#[test]
fn who_plays_comes_before_the_switch_of_games_and_waits_for_its_answer() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.press(Action::Right);
    console.settle();
    console.press(Action::Accept);
    assert_eq!(console.shell.who_plays(), Some((0, 0)));
    assert_eq!(console.choose_after(1), []);
    let asks = Dialog::new(Confirm::Switch { to: 0 });
    assert_eq!(
        *console.screen(),
        Screen::Home {
            options: None,
            dialog: Some(asks)
        }
    );
    assert_eq!(console.shell.who_plays(), Some((0, 1)));
    console.press(Action::Accept);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.who_plays(), Some((0, 1)), "Cancel goes back");
    assert_eq!(console.current(), 0);

    console.press(Action::Accept);
    assert_eq!(console.confirm(), [Effect::StopGame]);
    assert!(is_launching(0)(console.screen()));
    assert_eq!(console.shell.who_plays(), None);
    assert_eq!(console.current(), 0, "the game that closes is theirs");
    assert_eq!(console.exit(Exit::Normal, UNIT), [make_current(1)]);
    assert_eq!(
        console.made_current(1, &[])?,
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn the_options_ask_who_plays_and_back_leads_to_them() -> TestResult {
    let mut console = Console::with_profiles(20, 2)?;
    console.press(Action::Option);
    assert_eq!(console.press(Action::Accept), []);
    let panel = Screen::home(Some(panel(0)));
    assert_eq!(console.shell.who_plays(), Some((0, 0)));
    assert_eq!(*console.screen(), panel, "the panel stays under it");
    console.press(Action::Option);
    assert_eq!(console.shell.who_plays(), Some((0, 0)), "≡ does nothing");
    console.press(Action::Back);
    assert_eq!(console.shell.who_plays(), None);
    assert_eq!(*console.screen(), panel);

    console.press(Action::Accept);
    assert_eq!(console.choose_after(1), [make_current(1)]);
    assert!(is_launching(0)(console.screen()), "the layers close");
    assert_eq!(console.shell.who_plays(), None);
    assert_eq!(
        console.made_current(1, &[])?,
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn a_failed_stop_closes_who_plays_about_that_game() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.press(Action::Option);
    console.press(Action::Down);
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::StopGame]);
    console.settle();
    console.press(Action::Option);
    console.press(Action::Accept);
    assert_eq!(console.shell.who_plays(), Some((1, 0)));

    console.input(Input::GameStopFailed);
    assert_eq!(console.shell.who_plays(), None);
    assert_eq!(*console.screen(), Screen::home(Some(panel(1))));
    assert_eq!(console.shell.suspended_game(), Some(1));
    Ok(())
}

#[test]
fn the_options_ask_who_plays_before_the_switch_of_games() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.press(Action::Right);
    console.press(Action::Option);
    console.settle();
    console.press(Action::Accept);
    assert_eq!(console.shell.who_plays(), Some((0, 0)));
    console.choose_after(1);
    assert_eq!(
        *console.screen(),
        Screen::Home {
            options: Some(panel(0)),
            dialog: Some(Dialog::new(Confirm::Switch { to: 0 })),
        }
    );
    console.press(Action::Back);
    assert_eq!(console.shell.who_plays(), Some((0, 1)));
    console.press(Action::Back);
    assert_eq!(console.shell.who_plays(), None);
    assert_eq!(*console.screen(), Screen::home(Some(panel(0))));

    console.press(Action::Back);
    console.press(Action::Left);
    console.press(Action::Option);
    console.settle();
    console.press(Action::Accept);
    assert_eq!(*console.screen(), Screen::Playing, "Resume never asks");
    Ok(())
}

#[test]
fn a_change_of_profile_under_the_options_leaves_the_focus_on_their_game() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.open_profiles();
    console.choose_after(1);
    console.confirm();
    console.press(Action::Back);
    console.press(Action::Down);
    console.presses(Action::Right, 3);
    let game = console.recent()[3];
    console.press(Action::Option);
    assert_eq!(console.exit(Exit::Normal, UNIT), [make_current(1)]);
    assert_eq!(
        console.made_current(1, &[7, game])?,
        [Effect::HistoryChanged]
    );
    assert_eq!(*console.screen(), Screen::home(Some(panel(game))));
    assert_eq!(console.recent()[..2], [7, game]);
    console.press(Action::Back);
    assert_eq!(console.shell.home().recent_focus, 1);
    Ok(())
}

#[test]
fn who_plays_opens_on_the_profile_that_waits() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.open_profiles();
    console.choose_after(1);
    console.confirm();
    console.press(Action::Back);
    console.press(Action::Down);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.shell.who_plays(), Some((0, 1)));
    let profiles = console.shell.profiles();
    assert_eq!((profiles.current_index(), profiles.next_index()), (0, 1));

    console.input(Input::GameStopFailed);
    let profiles = console.shell.profiles();
    assert_eq!(profiles.next_index(), 0, "the change is dropped");
    Ok(())
}

#[test]
fn resuming_a_game_never_asks_who_plays() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.settle();
    assert!(console.press(Action::Accept).contains(&Effect::ShowGame {
        instance: UNIT.into()
    }));
    assert_eq!(console.shell.who_plays(), None);
    Ok(())
}

#[test]
fn a_game_that_ends_under_who_plays_leaves_it_and_closes_the_switch() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.press(Action::Right);
    console.settle();
    console.press(Action::Accept);
    console.choose_after(1);
    console.exit(Exit::Normal, UNIT);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.who_plays(), Some((0, 1)));
    console.settle();
    assert_eq!(console.press(Action::Accept), [make_current(1)]);
    Ok(())
}

#[test]
fn closing_the_game_from_the_menu_closes_who_plays() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.press(Action::Right);
    console.settle();
    console.press(Action::Accept);
    console.press(Action::Quick);
    console.choose(MenuEntry::CloseGame);
    assert_eq!(console.confirm(), [Effect::StopGame, Effect::UnmapMenu]);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.who_plays(), None);
    Ok(())
}

#[test]
fn a_change_of_profile_that_fails_gives_its_launch_up() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.press(Action::Right);
    console.press(Action::Accept);
    console.choose_after(1);
    let request = ProfileRequest::MakeCurrent(profile(1).id);
    console.profiles(ProfileReport::Failed(request));
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.home().recent_focus, 1);
    assert_eq!(console.profile_notices(), [NoticeKind::ProfileNotChanged]);
    assert_eq!(console.current(), 0);
    console.settle();
    console.press(Action::Accept);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 1 }]
    );
    Ok(())
}

#[test]
fn a_game_that_fails_during_play_leaves_its_player_current() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.press(Action::Accept);
    console.choose_after(1);
    console.made_current(1, &[2])?;
    let effects = console.input(Input::GameStartFailed(None));
    assert!(effects.contains(&Effect::HistoryChanged));
    assert_eq!(*console.screen(), home());
    assert_eq!((console.current(), console.recent()), (1, vec![2, 0, 1]));
    assert_eq!(
        console.shell.home().recent_focus,
        1,
        "on the game that failed"
    );
    Ok(())
}

#[test]
fn a_new_profile_takes_the_focus_of_the_tile_that_adds_it() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_profiles();
    console.press(Action::Right);
    console.press(Action::Accept);
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::New);
    console.press(Action::Back);
    assert_eq!(console.shell.profiles().focus(), 1);
    console.press(Action::Accept);
    let avatar = COLLECTIONS[0].pictures[0];
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Profile(ProfileRequest::Add { avatar })]
    );
    assert_eq!(console.shell.profiles().adding(), Some(avatar));
    assert_eq!(console.press(Action::Accept), [Effect::Boundary(None)]);
    console.profiles(ProfileReport::Added(profile(1)));
    assert_eq!(console.profiles_listed(), [profile(0).id, profile(1).id]);
    assert_eq!(console.current(), 0, "not the current one");

    assert_eq!(console.text().as_deref(), Some("Profile 2"));
    assert_eq!(console.press(Action::Accept), [], "a press come too late");
    assert_eq!(console.text().as_deref(), Some("Profile 2"));
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(console.text(), None);
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::Profiles);
    assert_eq!(console.shell.profiles().focus(), 1);
    Ok(())
}

#[test]
fn a_profile_added_once_the_player_has_left_the_pictures_asks_for_no_name() -> TestResult {
    let mut console = Console::with_profiles(3, 1)?;
    console.open_profiles();
    console.choose_after(1);
    console.press(Action::Accept);
    console.press(Action::Back);
    console.profiles(ProfileReport::Added(profile(1)));
    assert_eq!(console.text(), None);
    assert_eq!(console.shell.profiles().focus(), 1);

    console.choose_after(1);
    console.press(Action::Accept);
    console.press(Action::Back);
    console.press(Action::Left);
    console.profiles(ProfileReport::Added(profile(2)));
    assert_eq!(console.shell.profiles().focus(), 1, "where the player went");

    console.presses(Action::Right, 2);
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.press(Action::Guide);
    assert_eq!(*console.screen(), home());
    console.profiles(ProfileReport::Added(profile(3)));
    assert_eq!(console.text(), None);
    Ok(())
}

#[test]
fn a_profile_that_could_not_be_added_leaves_its_picture_to_choose_again() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_profiles();
    console.choose_after(1);
    let avatar = COLLECTIONS[0].pictures[0];
    let add = ProfileRequest::Add { avatar };
    let asks = [Effect::Profile(add.clone())];
    assert_eq!(console.press(Action::Accept), asks);
    console.profiles(ProfileReport::Failed(add));
    assert_eq!(console.profile_notices(), [NoticeKind::ProfileNotAdded]);
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::New);
    assert_eq!(console.press(Action::Accept), asks);
    Ok(())
}

#[test]
fn the_name_row_renames_the_profile_whose_page_shows() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.open_profiles();
    console.open_page_after(1);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.text().as_deref(), Some("Profile 2"));
    console.presses(Action::Context, 9);
    assert_eq!(
        console.press(Action::Option),
        [Effect::Boundary(None)],
        "no name is empty"
    );
    console.press(Action::Action);
    assert_eq!(
        console.press(Action::Option),
        [Effect::Boundary(None)],
        "nor made of spaces"
    );
    for c in "Zoë ".chars() {
        console.typing(text_entry::Input::Typed(c));
    }
    let (profile, name) = (profile(1).id, "Zoë".to_owned());
    assert_eq!(
        console.press(Action::Option),
        [Effect::Profile(ProfileRequest::Rename {
            profile,
            name: name.clone()
        })]
    );
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::Page);
    assert_eq!(console.shell.profile_row(), ProfileRow::Name);
    console.profiles(ProfileReport::Renamed { profile, name });

    console.press(Action::Accept);
    assert_eq!(console.text().as_deref(), Some("Zoë"));
    assert_eq!(console.press(Action::Option), [], "the same name");
    Ok(())
}

#[test]
fn a_default_name_left_as_it_is_goes_on_following_the_language() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_profiles();
    console.open_page_after(0);
    for (wording, shown) in [("Profile %1", "Profile 1"), ("Profil %1", "Profil 1")] {
        console.input(Input::DefaultName(wording.into()));
        console.press(Action::Accept);
        assert_eq!(console.text().as_deref(), Some(shown));
        assert_eq!(console.press(Action::Option), []);
    }
    Ok(())
}

#[test]
fn leaving_the_name_of_a_profile_with_home_keeps_the_one_it_has() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_profiles();
    console.open_page_after(0);
    console.press(Action::Accept);
    console.typing(text_entry::Input::Typed('x'));
    console.press(Action::Quick);
    console.press(Action::Back);
    assert_eq!(console.text().as_deref(), Some("Profile 1x"));
    assert_eq!(console.press(Action::Guide), []);
    assert_eq!((console.screen(), console.text()), (&home(), None));
    Ok(())
}

#[test]
fn a_console_has_eight_profiles_at_most() -> TestResult {
    let mut console = Console::with_profiles(3, MAX_PROFILES - 1)?;
    console.open_profiles();
    console.presses(Action::Right, MAX_PROFILES - 1);
    console.press(Action::Accept);
    console.press(Action::Accept);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Boundary(None)],
        "the last one is on its way"
    );
    console.profiles(ProfileReport::Added(profile(MAX_PROFILES - 1)));
    assert!(!console.shell.profiles().add_tile());
    assert_eq!(console.shell.profiles().focus(), MAX_PROFILES - 1);
    console.press(Action::Back);
    assert_eq!(
        console.press(Action::Right),
        [Effect::Boundary(Some(Direction::Right))]
    );
    Ok(())
}

#[test]
fn a_recovered_library_with_more_profiles_shows_them_all_and_adds_none() -> TestResult {
    let mut console = Console::with_profiles(3, MAX_PROFILES + 1)?;
    console.open_profiles();
    assert_eq!(console.profiles_listed().len(), MAX_PROFILES + 1);
    assert!(!console.shell.profiles().add_tile());
    for left in [MAX_PROFILES, MAX_PROFILES - 1] {
        console.open_page_after(1);
        console.remove();
        assert_eq!(console.profiles_listed().len(), left);
        assert_eq!(console.shell.profiles().add_tile(), left < MAX_PROFILES);
    }
    Ok(())
}

#[test]
fn a_picture_opens_on_the_one_in_effect_and_changes_it() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_profiles();
    console.open_page_after(0);
    assert_eq!(
        console.shell.profile_rows(),
        [ProfileRow::Name, ProfileRow::Picture]
    );
    console.open_pictures();
    assert_eq!(console.shell.profiles().picture(), 0, "none chosen yet");
    console.input(Input::AvatarColumns(0));
    console.press(Action::Down);
    assert_eq!(console.shell.profiles().picture(), 1);
    console.input(Input::AvatarColumns(7));
    console.press(Action::Down);
    assert_eq!(console.shell.profiles().picture(), 8);
    let (profile, avatar) = (profile(0).id, COLLECTIONS[0].pictures[8]);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Profile(ProfileRequest::SetAvatar {
            profile,
            avatar
        })]
    );
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::Page);
    console.profiles(ProfileReport::AvatarSet { profile, avatar });
    console.press(Action::Accept);
    assert_eq!(console.shell.profiles().picture(), 8);
    console.presses(Action::Back, 2);
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::Profiles);
    Ok(())
}

#[test]
fn l1_and_r1_change_the_tab_of_the_pictures() -> TestResult {
    let mut console = Console::new(3)?;
    let shown = |console: &Console| {
        let profiles = console.shell.profiles();
        (profiles.collection(), profiles.picture())
    };
    console.open_profiles();
    assert_eq!(console.press(Action::R1), [], "no tab there");
    console.open_page_after(0);
    console.open_pictures();
    console.input(Input::AvatarColumns(10));
    assert_eq!(shown(&console), (0, 0));
    assert_eq!(
        console.press(Action::L1),
        [Effect::Boundary(Some(Direction::Left))]
    );
    let last = COLLECTIONS.len() - 1;
    for tab in 1..=last {
        console.press(Action::Right);
        assert_eq!(console.press(Action::R1), []);
        assert_eq!(shown(&console), (tab, 0), "its first picture");
    }
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::R1),
        [Effect::Boundary(Some(Direction::Right))]
    );
    assert_eq!(shown(&console), (last, 1), "the focus stays");
    console.press(Action::L1);
    assert_eq!(shown(&console), (last - 1, 0));
    Ok(())
}

#[test]
fn a_held_direction_stops_with_the_tab() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_profiles();
    console.open_page_after(0);
    console.open_pictures();
    console.input(Input::AvatarColumns(10));
    console.input(Input::Pressed(Action::Right));
    assert_eq!(console.shell.profiles().picture(), 1);
    console.press(Action::R1);
    console.wait(REPEAT_FAST_AFTER_MS);
    assert_eq!(console.shell.profiles().picture(), 0);
    Ok(())
}

#[test]
fn the_pictures_open_on_the_tab_of_the_one_in_effect() -> TestResult {
    let mut console = Console::new(3)?;
    let id = profile(0).id;
    for (avatar, place) in [
        ("prints/owl-on-bare-branch", (6, 1)),
        ("emoji/panda", (5, 1)),
        ("cubes/gone", (0, 0)),
    ] {
        console.profiles(ProfileReport::AvatarSet {
            profile: id,
            avatar,
        });
        console.open_profiles();
        console.open_page_after(0);
        console.open_pictures();
        let profiles = console.shell.profiles();
        assert_eq!(
            (profiles.collection(), profiles.picture()),
            place,
            "{avatar}"
        );
        console.presses(Action::Back, 3);
    }
    console.profiles(ProfileReport::AvatarSet {
        profile: id,
        avatar: "prints/owl-on-bare-branch",
    });
    console.open_profiles();
    console.press(Action::Right);
    console.press(Action::Accept);
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::New);
    let profiles = console.shell.profiles();
    assert_eq!((profiles.collection(), profiles.picture()), (0, 0));
    Ok(())
}

#[test]
fn a_profile_whose_game_is_not_over_cannot_be_removed() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.open_profiles();
    let both = [ProfileRow::Name, ProfileRow::Picture, ProfileRow::Remove];
    console.open_page_after(1);
    assert_eq!(console.shell.profile_rows(), both);
    console.press(Action::Back);
    console.press(Action::Left);
    console.open_page_after(0);
    assert_eq!(
        console.shell.profile_rows(),
        [ProfileRow::Name, ProfileRow::Picture]
    );
    console.exit(Exit::Normal, UNIT);
    assert_eq!(console.shell.profile_rows(), both);
    Ok(())
}

#[test]
fn a_profile_removed_goes_at_once_and_its_neighbour_takes_the_focus() -> TestResult {
    let mut console = Console::with_profiles(3, 3)?;
    console.open_profiles();
    console.open_page_after(1);
    console.presses(Action::Down, 2);
    console.press(Action::Accept);
    let asks = Dialog::new(Confirm::RemoveProfile);
    assert_eq!(*console.screen(), Screen::Profiles { dialog: Some(asks) });
    console.press(Action::Accept);
    assert_eq!(console.profiles_listed().len(), 3, "Cancel has the focus");

    let removed = profile(1).id;
    assert_eq!(
        console.remove(),
        [Effect::Profile(ProfileRequest::Remove(removed))]
    );
    assert_eq!(console.profiles_listed(), [profile(0).id, profile(2).id]);
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::Profiles);
    assert_eq!(console.shell.profiles().focus(), 1, "the one after it");
    console.profiles(ProfileReport::Removed {
        profile: removed,
        player: None,
    });
    assert_eq!(console.profiles_listed(), [profile(0).id, profile(2).id]);

    console.open_page_after(0);
    console.remove();
    assert_eq!(
        console.shell.profiles().focus(),
        0,
        "the one before the last"
    );
    console.open_page_after(0);
    assert_eq!(
        console.shell.profile_rows(),
        [ProfileRow::Name, ProfileRow::Picture],
        "the last profile stays"
    );
    Ok(())
}

#[test]
fn the_oldest_profile_left_plays_after_the_current_one_is_removed() -> TestResult {
    let mut console = Console::with_profiles(3, 3)?;
    console.open_profiles();
    console.open_page_after(0);
    console.remove();
    assert_eq!(console.current(), 0);
    assert_eq!(console.profiles_listed(), [profile(1).id, profile(2).id]);
    console.press(Action::Back);
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(console.shell.who_plays(), Some((0, 0)));
    assert_eq!(
        console.press(Action::Accept),
        [],
        "not before the removal is stored"
    );
    assert_eq!(
        console.profiles(ProfileReport::Removed {
            profile: profile(0).id,
            player: Some(player(1, &[2])?),
        }),
        [Effect::StartGame { game: 0 }]
    );
    Ok(())
}

#[test]
fn what_the_library_could_not_do_shows_a_notice_and_changes_nothing() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    let avatar = COLLECTIONS[0].pictures[0];
    console.open_profiles();
    console.open_page_after(0);
    console.remove();
    for (request, notice) in [
        (
            ProfileRequest::Remove(profile(0).id),
            NoticeKind::ProfileNotRemoved,
        ),
        (
            ProfileRequest::SetAvatar {
                profile: profile(0).id,
                avatar,
            },
            NoticeKind::ProfileNotChanged,
        ),
        (
            ProfileRequest::Rename {
                profile: profile(0).id,
                name: "Ada".into(),
            },
            NoticeKind::ProfileNotChanged,
        ),
        (ProfileRequest::Add { avatar }, NoticeKind::ProfileNotAdded),
    ] {
        console.profiles(ProfileReport::Failed(request));
        assert_eq!(console.profile_notices().last(), Some(&notice));
        assert_eq!(console.profiles_listed(), [profile(0).id, profile(1).id]);
        assert_eq!(console.current(), 0);
    }
    Ok(())
}

#[test]
fn a_game_imported_after_a_change_has_the_history_of_the_new_profile() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.open_profiles();
    console.choose_after(1);
    console.made_current(1, &[3])?;
    console.import(Report::Imported(game(3)?));
    assert_eq!(console.shell.library().play(3), played(100));
    assert_eq!(console.recent()[0], 3);
    Ok(())
}

#[test]
fn the_menu_opens_over_profiles_and_who_plays_and_home_leaves_them() -> TestResult {
    let mut console = Console::with_profiles(3, 2)?;
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Quick);
    assert_eq!(*console.screen(), menu_over_home());
    console.press(Action::Quick);
    assert_eq!(console.shell.who_plays(), Some((0, 1)));
    assert_eq!(console.press(Action::Guide), []);
    assert_eq!(console.shell.who_plays(), None);
    assert_on_home(&console);

    console.open_profiles();
    console.open_page_after(1);
    console.press(Action::Guide);
    assert_on_home(&console);
    console.open_profiles();
    console.open_page_after(1);
    console.press(Action::Quick);
    assert!(console.shell.profiles_open());
    console.press(Action::Back);
    assert_eq!(*console.screen(), profiles());
    assert_eq!(console.shell.profiles().place(), ProfilesPlace::Page);

    console.press(Action::Back);
    console.press(Action::Accept);
    console.press(Action::Quick);
    console.made_current(1, &[])?;
    assert_eq!(*console.screen(), menu_over_home(), "the menu stays");
    Ok(())
}

const MINUTE_MS: u64 = 60_000;

/// A handheld whose screen turns off after 2 min, and that sleeps after 10.
fn left_alone() -> Result<Console, InvalidGameId> {
    Ok(handheld(20)?.unattended())
}

impl Console {
    fn unattended(mut self) -> Self {
        self.shell.preferences.screen_off = ScreenOff::TwoMinutes;
        self.shell.preferences.sleep_after = SleepAfter::TenMinutes;
        assert_eq!(self.lights(), [(PANEL, Light::Lit)]);
        self
    }

    /// The changes of light since the last call.
    fn lights(&mut self) -> Vec<(u32, Light)> {
        std::mem::take(&mut self.lights)
    }
}

#[test]
fn a_console_left_alone_dims_then_turns_its_screen_off_until_a_button() -> TestResult {
    let mut console = left_alone()?;
    console.wait(2 * MINUTE_MS - DIM_LEAD_MS - 1);
    assert_eq!(console.lights(), []);
    console.wait(1);
    assert_eq!(console.lights(), [(PANEL, Light::Dimmed)]);
    assert_eq!(console.press(Action::Right), []);
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    assert_eq!(
        console.shell.home().recent_focus,
        0,
        "the press is swallowed"
    );

    console.wait(2 * MINUTE_MS);
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
    );
    assert_eq!(console.press(Action::Quick), []);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    console.press(Action::Right);
    assert_eq!(console.shell.home().recent_focus, 1);
    Ok(())
}

/// A handheld on which an app was just used.
fn in_an_app() -> Result<Console, InvalidGameId> {
    let mut games = (0..20).map(game).collect::<Result<Vec<_>, _>>()?;
    games[0].program = Some(hearth_recipe::Kind::App);
    let library = Library::new(games, HashMap::new());
    let shell = ready(Shell::new(attended()), library, players(1));
    let mut console = Console::with(shell).with_panel().unattended();
    console.play(0, UNIT);
    console.wait(20 * MINUTE_MS);
    assert_eq!(console.lights(), [], "the player uses the app");
    Ok(console)
}

/// The same with a film that plays, once the only controller turned itself off.
fn at_a_film() -> Result<Console, InvalidGameId> {
    let mut console = in_an_app()?;
    console.connect(1, None);
    console.unplug_keyboard();
    console.input(Input::AppPlays(true));
    console.input(Input::InputIdle(true));
    assert!(!console.disconnect(1).contains(&Effect::PauseGame));
    Ok(console)
}

#[test]
fn an_app_left_on_its_menus_lets_the_console_sleep() -> TestResult {
    let mut console = in_an_app()?;
    console.input(Input::InputIdle(true));
    console.wait(2 * MINUTE_MS - DIM_LEAD_MS - 1);
    assert_eq!(console.lights(), []);
    console.wait(1);
    assert_eq!(console.lights(), [(PANEL, Light::Dimmed)]);
    // The press that lights the picture does nothing else.
    assert_eq!(console.input(Input::Pressed(Action::Guide)), []);
    assert_eq!(console.input(Input::InputIdle(false)), []);
    assert_eq!(console.input(Input::Released(Action::Guide)), []);
    assert_eq!(*console.screen(), Screen::Playing);
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);

    console.input(Input::InputIdle(true));
    assert_eq!(console.wait(10 * MINUTE_MS - 1), []);
    assert_eq!(console.wait(1), [Effect::Request(PowerRequest::Sleep)]);
    Ok(())
}

#[test]
fn a_film_keeps_the_console_awake_without_a_controller() -> TestResult {
    let mut console = at_a_film()?;
    console.wait(60 * MINUTE_MS);
    assert_eq!((console.lights(), console.prompt()), (vec![], None));
    // A touch, or a volume key.
    console.input(Input::InputIdle(false));
    console.input(Input::InputIdle(true));
    assert_eq!(console.prompt(), None);
    Ok(())
}

#[test]
fn a_film_goes_on_when_one_of_two_controllers_goes() -> TestResult {
    let mut console = in_an_app()?;
    console.takes_part(1);
    console.takes_part(2);
    console.wait(MINUTE_MS);
    console.input(Input::AppPlays(true));
    console.disconnect(2);
    assert!(!console.shell.lost_dialog_in_front());
    assert!(!console.shell.game_held());
    assert_eq!(
        console.notice_kinds(),
        [(&NoticeKind::ControllerDisconnected, Subject::Controller(2))]
    );
    Ok(())
}

#[test]
fn the_next_film_has_time_to_start_without_a_controller() -> TestResult {
    let mut console = at_a_film()?;
    console.input(Input::AppPlays(false));
    console.wait(FILM_GRACE_MS - 1);
    console.input(Input::AppPlays(true));
    console.wait(60 * MINUTE_MS);
    assert_eq!((console.lights(), console.prompt()), (vec![], None));

    // A trailer ends soon after the film.
    console.input(Input::AppPlays(false));
    console.wait(3_000);
    console.input(Input::AppPlays(true));
    console.wait(17_000);
    console.input(Input::AppPlays(false));
    console.wait(FILM_GRACE_MS - 1);
    assert_eq!(console.prompt(), None);
    console.wait(1);
    assert!(console.prompt().is_some(), "the last film is over");
    Ok(())
}

#[test]
fn a_film_that_the_console_paused_is_not_watched() -> TestResult {
    let mut console = at_a_film()?;
    console.input(Input::GoingToSleep);
    console.input(Input::Woke);
    console.lights();
    console.wait(GRACE_MS);
    assert!(console.prompt().is_some(), "nobody can resume the film");
    console.wait(3 * MINUTE_MS);
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
    );

    let mut console = at_a_film()?;
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert_eq!(console.prompt(), None, "the dialog is more urgent");
    console.input(battery(5, Charge::Charging, Warning::None));
    assert!(console.prompt().is_some());
    Ok(())
}

#[test]
fn the_time_for_the_next_film_ends_with_the_app() -> TestResult {
    let mut console = at_a_film()?;
    console.input(Input::AppPlays(false));
    assert_eq!(console.prompt(), None);
    console.input(Input::GameExited(Exit::Normal));
    assert!(console.prompt().is_some());
    Ok(())
}

#[test]
fn a_touch_lights_an_app_that_waits_for_a_controller() -> TestResult {
    let mut console = at_a_film()?;
    console.input(Input::AppPlays(false));
    console.wait(3 * MINUTE_MS);
    assert!(console.prompt().is_some());
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
    );
    console.input(Input::InputIdle(false));
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    Ok(())
}

#[test]
fn a_level_key_is_activity_and_only_lights_a_dimmed_or_dark_screen() -> TestResult {
    let mut console = left_alone()?;
    console.input(Input::Volume(Some(heard(50))));
    console.wait(MINUTE_MS);
    console.press_level_key(VOLUME_UP);
    console.wait(2 * MINUTE_MS - DIM_LEAD_MS - 1);
    assert_eq!(console.lights(), []);

    for (idle_ms, light) in [(1, Light::Dimmed), (2 * MINUTE_MS, Light::Off)] {
        console.wait(idle_ms);
        assert_eq!(console.lights().last(), Some(&(PANEL, light)));
        assert_eq!(console.press_level_key(VOLUME_UP), []);
        assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
        assert_eq!(console.shell.level_indicator(), None);
        console.wait(REPEAT_DELAY_MS);
        assert_eq!(console.shell.volume(), Some(heard(55)));
    }
    Ok(())
}

#[test]
fn a_button_held_until_the_picture_dims_only_lights_it() -> TestResult {
    let mut console = left_alone()?;
    console.input(Input::Pressed(Action::Guide));
    console.wait(2 * MINUTE_MS);
    assert_eq!(console.screen(), &menu_over_home(), "the hold acted first");
    assert_eq!(console.input(Input::Released(Action::Guide)), []);
    assert_eq!(console.screen(), &menu_over_home());
    console.press(Action::Back);

    console.input(Input::Pressed(Action::Right));
    console.wait(2 * MINUTE_MS);
    console.input(Input::Released(Action::Right));
    console.press(Action::Left);
    let focus = console.shell.home().recent_focus;
    console.wait(REPEAT_DELAY_MS);
    assert_eq!(
        console.shell.home().recent_focus,
        focus,
        "nothing is held any more"
    );
    Ok(())
}

#[test]
fn a_console_left_alone_asks_for_sleep_once() -> TestResult {
    let mut console = left_alone()?;
    let sleep = [Effect::Request(PowerRequest::Sleep)];
    assert_eq!(console.wait(10 * MINUTE_MS), sleep);
    console.input(Input::RequestRefused(PowerRequest::Sleep));
    assert_eq!(console.wait(60 * MINUTE_MS), [Effect::UnmapNotices]);
    console.press(Action::Right);
    assert_eq!(console.wait(10 * MINUTE_MS), sleep);
    console.lights();
    console.input(Input::GoingToSleep);
    console.wait(60 * MINUTE_MS);
    assert_eq!(console.lights(), [], "the screen stays off");
    console.input(Input::Woke);
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    Ok(())
}

#[test]
fn a_console_left_alone_during_an_import_dims_but_sleeps_only_after_it() -> ImportResult {
    let mut console = left_alone()?;
    console.copy(&three_games()?);
    assert_eq!(console.wait(60 * MINUTE_MS), []);
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
    );
    console.import(Report::Finished(report_of(ImportEnd::Completed, 2)?));
    assert_eq!(console.wait(10 * MINUTE_MS - 1), []);
    assert_eq!(console.wait(1), [Effect::Request(PowerRequest::Sleep)]);
    Ok(())
}

#[test]
fn the_displays_are_off_from_the_start_of_a_sleep_to_its_end() -> TestResult {
    let mut console = left_alone()?;
    console.input(Input::GoingToSleep);
    assert_eq!(console.lights(), [(PANEL, Light::Off)]);
    console.connect_television();
    console.configured(0, &[PANEL, TELEVISION], PANEL);
    assert_eq!(console.lights(), [(TELEVISION, Light::Off)]);
    console.input(Input::Woke);
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Lit), (TELEVISION, Light::Lit)]
    );
    Ok(())
}

#[test]
fn the_idle_timers_stop_during_play_and_start_again_from_home() -> TestResult {
    let mut console = left_alone()?;
    console.play(1, UNIT);
    assert_eq!(console.wait(60 * MINUTE_MS), []);
    assert_eq!(console.lights(), []);
    console.press(Action::Quick);
    assert_eq!(console.wait(60 * MINUTE_MS), [], "the game goes on");
    assert_eq!(console.lights(), []);
    console.press(Action::Guide);
    console.wait(2 * MINUTE_MS - DIM_LEAD_MS - 1);
    assert_eq!(console.lights(), []);
    console.wait(1);
    assert_eq!(console.lights(), [(PANEL, Light::Dimmed)]);
    Ok(())
}

#[test]
fn the_power_key_does_not_light_the_screen_unless_it_opens_its_menu() -> TestResult {
    let mut console = left_alone()?;
    console.wait(2 * MINUTE_MS);
    console.lights();
    let mut effects = console.input(Input::PowerKey { pressed: true });
    effects.extend(console.input(Input::PowerKey { pressed: false }));
    assert_eq!(effects, [Effect::Request(PowerRequest::Sleep)]);
    assert_eq!(console.lights(), []);

    console.input(Input::SleepAvailable(false));
    console.input(Input::PowerKey { pressed: true });
    console.input(Input::PowerKey { pressed: false });
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    Ok(())
}

#[test]
fn the_console_sleeps_later_while_a_television_shows_the_picture() -> TestResult {
    let mut console = left_alone()?;
    console.shell.preferences.sleep_after_on_tv = SleepAfterOnTv::TwoHours;
    let sleep = [Effect::Request(PowerRequest::Sleep)];
    console.dock();
    console.press(Action::Right);
    assert_eq!(console.wait(120 * MINUTE_MS - 1), []);
    assert_eq!(console.wait(1), sleep);
    Ok(())
}

#[test]
fn another_screen_gives_its_whole_delay() -> TestResult {
    let mut console = left_alone()?;
    console.shell.preferences.sleep_after = SleepAfter::TenMinutes;
    console.shell.preferences.sleep_after_on_tv = SleepAfterOnTv::OneHour;
    console.dock();
    console.press(Action::Right);
    assert_eq!(console.wait(20 * MINUTE_MS), []);
    console.input(Input::Display(DisplayEvent::Removed(TELEVISION)));
    console.configured(2, &[PANEL], PANEL);
    let sleep = Effect::Request(PowerRequest::Sleep);
    assert!(!console.wait(10 * MINUTE_MS - 1).contains(&sleep));
    assert!(console.wait(1).contains(&sleep));
    Ok(())
}

#[test]
fn the_power_key_held_opens_the_power_menu() -> TestResult {
    let mut console = left_alone()?;
    console.wait(2 * MINUTE_MS);
    console.lights();
    console.input(Input::PowerKey { pressed: true });
    console.wait(POWER_HOLD_MS - 1);
    assert_eq!(console.shell.power_menu(), None);
    console.wait(1);
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Sleep));
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    assert_eq!(
        console.input(Input::PowerKey { pressed: false }),
        [],
        "the hold has acted"
    );
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Sleep));
    Ok(())
}

#[test]
fn the_power_menu_left_alone_puts_the_console_to_sleep() -> TestResult {
    let sleep = [Effect::Request(PowerRequest::Sleep)];
    let mut console = Console::new(20)?;
    console.play(1, UNIT);
    console.input(Input::PowerKey { pressed: true });
    console.wait(POWER_HOLD_MS);
    console.input(Input::PowerKey { pressed: false });
    console.wait(POWER_MENU_SLEEP_MS - 1);
    console.press(Action::Down);
    assert_eq!(console.wait(POWER_MENU_SLEEP_MS - 1), []);
    assert_eq!(console.wait(1), sleep, "over a game too");
    console.input(Input::RequestRefused(PowerRequest::Sleep));
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    assert!(!console.wait(60_000).contains(&sleep[0]), "asked only once");

    let mut console = Console::new(3)?;
    console.input(Input::SleepAvailable(false));
    short_power_press(&mut console);
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Restart));
    assert_eq!(console.wait(60 * MINUTE_MS), []);
    Ok(())
}

#[test]
fn the_power_menu_does_not_sleep_while_no_controller_can_answer_it() -> TestResult {
    let sleep = Effect::Request(PowerRequest::Sleep);
    let mut console = power_menu_over_home()?;
    console.wait(POWER_MENU_SLEEP_MS - 1);
    console.unplug_keyboard();
    assert!(console.shell.no_controller().is_some());
    assert!(!console.wait(POWER_MENU_SLEEP_MS).contains(&sleep));
    console.connect(1, None);
    console.controller(ControllerEvent::Active { id: 1 });
    assert_eq!(console.shell.no_controller(), None);
    assert!(!console.wait(POWER_MENU_SLEEP_MS - 1).contains(&sleep));
    assert!(console.wait(1).contains(&sleep));
    Ok(())
}

#[test]
fn the_power_key_answers_the_power_menu() -> TestResult {
    let sleep = [Effect::Request(PowerRequest::Sleep)];
    let mut console = power_menu_over_home()?;
    console.wait(POWER_MENU_SLEEP_MS - 1);
    console.input(Input::PowerKey { pressed: true });
    assert_eq!(console.wait(POWER_HOLD_MS), []);
    console.input(Input::PowerKey { pressed: false });
    assert_eq!(short_power_press(&mut console), sleep);
    console.input(Input::RequestRefused(PowerRequest::Sleep));
    assert!(!console.wait(60_000).contains(&sleep[0]), "asked only once");
    Ok(())
}

#[test]
fn a_choice_refused_in_the_power_menu_does_not_become_a_sleep() -> TestResult {
    let mut console = power_menu_over_home()?;
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.wait(POWER_MENU_SLEEP_MS + 1);
    let refused = console.input(Input::RequestRefused(PowerRequest::Restart));
    let sleep = Effect::Request(PowerRequest::Sleep);
    assert!(!refused.contains(&sleep));
    assert!(!console.wait(POWER_MENU_SLEEP_MS).contains(&sleep));
    Ok(())
}

#[test]
fn the_power_button_of_home_opens_the_power_menu() -> ImportResult {
    let mut console = Console::new(3)?;
    console.press(Action::Down);
    console.presses(Action::Right, 2);
    console.press(Action::Accept);
    assert_eq!(console.shell.power_menu(), Some(PowerRequest::Sleep));
    console.press(Action::Back);
    assert_eq!(console.shell.power_menu(), None);
    assert_eq!(console.shell.home().system_focus, Some(SystemButton::Power));

    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.leave_import();
    console.presses(Action::Right, 2);
    console.press(Action::Accept);
    assert_eq!(console.shell.power_menu(), None);
    assert!(console.kinds().contains(&NoticeKind::WaitForImport));
    Ok(())
}

#[test]
fn a_display_that_turns_on_takes_the_light_of_the_console() -> TestResult {
    let mut console = left_alone()?;
    console.wait(2 * MINUTE_MS);
    console.lights();
    console.dock();
    assert_eq!(console.lights(), [(TELEVISION, Light::Off)]);
    console.press(Action::Right);
    assert_eq!(console.lights(), [(TELEVISION, Light::Lit)]);
    Ok(())
}

#[test]
fn a_shutdown_lights_the_screen() -> TestResult {
    let mut console = left_alone()?;
    console.wait(2 * MINUTE_MS);
    console.lights();
    console.input(Input::ShuttingDown);
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    Ok(())
}

/// What the shell shows where HOME leads: home alone, its first slot focused.
fn assert_on_home(console: &Console) {
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.power_menu(), None);
    let shown = console.shell.home();
    assert_eq!(
        (shown.view, shown.system_focus, shown.recent_focus),
        (HomeView::Recent, None, 0)
    );
}

#[test]
fn the_boot_scene_never_dims_and_goes_dark_with_a_sleep() -> TestResult {
    let mut shell = Shell::new(Settings::default());
    shell.handle(0, opening(library(10)?));
    assert_eq!(shell.idle.light, Light::Lit);
    let timers = |shell: &Shell| shell.idle.next_deadline_ms(shell.idle_delays());
    assert_eq!(timers(&shell), None);

    shell.handle(0, Input::GoingToSleep);
    assert_eq!(shell.idle.light, Light::Off);
    shell.handle(0, Input::ScreenReady);
    assert_eq!(shell.idle.light, Light::Off);
    shell.handle(0, Input::Woke);
    assert_eq!(shell.idle.light, Light::Lit);
    assert!(timers(&shell).is_some());
    Ok(())
}

#[test]
fn home_leaves_the_game_suspended_first_and_focused() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(5, UNIT);
    assert_eq!(
        console.press(Action::Guide),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_on_home(&console);
    assert_eq!(console.input(Input::Foreground(None)), []);
    assert_eq!(console.shell.suspended_game(), Some(5));
    assert_eq!(console.recent()[0], 5);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::ShowGame {
            instance: UNIT.into()
        }]
    );
    Ok(())
}

#[test]
fn home_on_home_never_resumes_the_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(5, UNIT);
    console.press(Action::Guide);
    assert_eq!(
        console.press(Action::Guide),
        [Effect::Boundary(None)],
        "before home is in front"
    );
    assert_eq!(console.input(Input::Foreground(None)), []);
    for away in [Action::Right, Action::Down] {
        console.press(away);
        assert_eq!(console.press(Action::Guide), []);
        assert_on_home(&console);
        assert_eq!(console.shell.suspended_game(), Some(5));
    }
    Ok(())
}

#[test]
fn home_without_a_game_focuses_the_first_slot() -> TestResult {
    let mut console = Console::new(20)?;
    console.presses(Action::Right, 3);
    assert_eq!(console.press(Action::Guide), []);
    assert_on_home(&console);
    assert_eq!(console.press(Action::Guide), [Effect::Boundary(None)]);
    console.press(Action::Down);
    assert_eq!(console.press(Action::Guide), []);
    assert_on_home(&console);
    Ok(())
}

#[test]
fn home_closes_every_layer_without_acting() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(5, UNIT);

    let places: [(&str, &[Action]); 6] = [
        ("the options panel", &[Action::Option]),
        (
            "the details page",
            &[Action::Option, Action::Down, Action::Accept],
        ),
        ("the switch dialog", &[Action::Right, Action::Accept]),
        ("the settings", &[Action::Down, Action::Accept]),
        ("the menu", &[Action::Quick]),
        (
            "the close dialog over the menu",
            &[Action::Quick, Action::Down, Action::Accept, Action::Right],
        ),
    ];
    for (place, path) in places {
        for action in path {
            console.press(*action);
        }
        assert_ne!(console.screen(), &home(), "{place}");
        let effects = console.press(Action::Guide);
        assert!(
            effects.iter().all(|effect| effect == &Effect::UnmapMenu),
            "{place}: {effects:?}"
        );
        assert_on_home(&console);
        assert_eq!(console.shell.suspended_game(), Some(5), "{place}");
    }

    console.open_library();
    assert_eq!(console.press(Action::Guide), []);
    assert_on_home(&console);
    Ok(())
}

#[test]
fn home_closes_the_power_menu_and_goes_home() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::SleepAvailable(false));
    console.suspend(5, UNIT);
    console.press(Action::Right);
    short_power_press(&mut console);
    assert_eq!(console.press(Action::Guide), []);
    assert_on_home(&console);
    Ok(())
}

#[test]
fn home_from_the_menu_over_a_game_leaves_it_suspended() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(5, UNIT);
    console.press(Action::Quick);
    assert_eq!(
        console.press(Action::Guide),
        [Effect::PauseGame, Effect::ShowHome]
    );
    assert_on_home(&console);
    assert_eq!(
        console.input(Input::Foreground(None)),
        [Effect::UnmapMenu],
        "the menu leaves once home is in front"
    );
    assert_eq!(console.shell.suspended_game(), Some(5));
    Ok(())
}

#[test]
fn home_while_the_menu_waits_for_the_game_leads_home() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(5, UNIT);
    console.press(Action::Quick);
    console.press(Action::Guide);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::ShowGame {
            instance: UNIT.into()
        }]
    );
    assert_eq!(console.press(Action::Guide), [Effect::ShowHome]);
    assert_eq!(console.input(Input::Foreground(Some(UNIT.into()))), []);
    assert_eq!(console.input(Input::Foreground(None)), [Effect::UnmapMenu]);
    assert_on_home(&console);
    Ok(())
}

#[test]
fn the_first_accept_after_home_acts() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(5, UNIT);
    console.press(Action::Guide);
    console.input(Input::Foreground(None));
    console.press(Action::Accept);
    assert_eq!(console.screen(), &Screen::Playing, "A resumes at once");

    console.input(Input::Foreground(Some(UNIT.into())));
    console.hold_home();
    assert_eq!(
        console.press(Action::Guide),
        [Effect::PauseGame, Effect::ShowHome]
    );
    Ok(())
}

#[test]
fn home_stops_a_held_direction() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::Pressed(Action::Right));
    console.press(Action::Guide);
    console.wait(REPEAT_FAST_AFTER_MS);
    assert_on_home(&console);

    console.input(Input::Pressed(Action::Down));
    console.hold_home();
    console.wait(REPEAT_FAST_AFTER_MS);
    assert_eq!(console.shell.menu_entry(), Some(MenuEntry::Volume));
    Ok(())
}

#[test]
fn a_press_whose_tick_is_late_counts_as_a_hold() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::Pressed(Action::Guide));
    assert_eq!(console.shell.next_deadline_ms(), Some(HOME_HOLD_MS));
    console.now += HOME_HOLD_MS;
    console.input(Input::Released(Action::Guide));
    assert_eq!(console.screen(), &menu_over_home());
    assert_eq!(console.shell.next_deadline_ms(), None);
    Ok(())
}

#[test]
fn a_game_that_comes_to_the_front_drops_a_held_home() -> TestResult {
    let mut console = launching(2)?;
    console.input(Input::Pressed(Action::Guide));
    console.input(Input::GameMapped(UNIT.into()));
    assert_eq!(console.input(Input::Released(Action::Guide)), []);
    assert_eq!(console.wait(HOME_HOLD_MS), []);
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn a_game_that_the_charger_gives_back_drops_a_held_home() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.input(Input::Pressed(Action::Guide));
    console.input(battery(5, Charge::Charging, Warning::None));
    console.wait(HOME_HOLD_MS);
    console.input(Input::Released(Action::Guide));
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn a_game_that_starts_under_the_menu_keeps_a_held_home() -> TestResult {
    let pressed_under_the_menu = || -> Result<Console, InvalidGameId> {
        let mut console = launching(2)?;
        console.press(Action::Quick);
        console.input(Input::Pressed(Action::Guide));
        console.input(Input::GameMapped(UNIT.into()));
        assert_eq!(console.screen(), &Screen::MENU_OVER_GAME);
        Ok(console)
    };

    let mut console = pressed_under_the_menu()?;
    console.input(Input::Released(Action::Guide));
    assert_eq!(console.screen(), &home());

    let mut console = pressed_under_the_menu()?;
    console.wait(HOME_HOLD_MS);
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn a_sleep_drops_a_held_home() -> TestResult {
    let mut console = Console::new(20)?;
    console.presses(Action::Right, 2);
    console.input(Input::Pressed(Action::Guide));
    console.input(Input::GoingToSleep);
    assert_eq!(console.shell.next_deadline_ms(), None);
    console.wait(HOME_HOLD_MS);
    console.input(Input::Woke);
    console.wait(WAKE_SWALLOW_MS);
    console.input(Input::Released(Action::Guide));
    assert_eq!(console.screen(), &home());
    assert_eq!(console.shell.home().recent_focus, 2);
    Ok(())
}

/// Launches `game` from the library; its unit has started.
fn launching(game: usize) -> Result<Console, InvalidGameId> {
    let mut console = Console::new(20)?;
    console.focus_in_library(game);
    console.press(Action::Accept);
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.milestones();
    Ok(console)
}

#[test]
fn home_during_a_launch_keeps_the_game_behind_home() -> TestResult {
    for waited in [0, SPINNER_AFTER_MS] {
        let mut console = launching(2)?;
        console.wait(waited);
        assert_eq!(console.press(Action::Guide), []);
        assert!(matches!(console.screen(), Screen::Launching(_)));
        assert_eq!(console.shell.home().view, HomeView::Library);
        assert_eq!(
            console.input(Input::GameMapped(UNIT.into())),
            [Effect::PauseGame],
            "it never comes to the front"
        );
        assert_on_home(&console);
        assert_eq!(console.recent()[0], 2);
        assert_eq!(console.shell.suspended_game(), Some(2));
        assert_eq!(console.milestones(), []);

        console.settle();
        assert_eq!(
            console.press(Action::Accept),
            [
                Effect::ShowGame {
                    instance: UNIT.into()
                },
                Effect::GameShown
            ]
        );
        assert_eq!(
            console.input(Input::Foreground(Some(UNIT.into()))),
            [Effect::ResumeGame]
        );
        assert_eq!(
            console.milestones(),
            [Milestone::GameLaunched { game: 2 }],
            "it shows for the first time"
        );
    }
    Ok(())
}

#[test]
fn a_second_home_during_a_launch_changes_nothing() -> TestResult {
    let mut console = launching(2)?;
    console.press(Action::Guide);
    console.wait(SPINNER_AFTER_MS);
    console.press(Action::Guide);
    assert_eq!(
        console.input(Input::GameMapped(UNIT.into())),
        [Effect::PauseGame]
    );
    assert_on_home(&console);
    Ok(())
}

#[test]
fn home_over_the_menu_of_a_launch_keeps_the_game_behind_home() -> TestResult {
    let mut console = launching(2)?;
    console.press(Action::Quick);
    assert_eq!(console.press(Action::Guide), [Effect::UnmapMenu]);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch {
            behind_home: true,
            ..
        })
    ));
    console.press(Action::Quick);
    assert_eq!(
        console.input(Input::GameMapped(UNIT.into())),
        [Effect::PauseGame]
    );
    assert_eq!(console.screen(), &menu_over_home(), "the menu stays");
    assert!(console.offers_close());
    Ok(())
}

#[test]
fn home_over_the_power_menu_of_a_launch_keeps_the_game_behind_home() -> TestResult {
    let mut console = launching(2)?;
    console.input(Input::SleepAvailable(false));
    console.press(Action::Guide);
    short_power_press(&mut console);
    console.press(Action::Guide);
    assert_eq!(console.shell.power_menu(), None);
    short_power_press(&mut console);
    assert_eq!(
        console.input(Input::GameMapped(UNIT.into())),
        [Effect::PauseGame]
    );
    assert_eq!(console.screen(), &home());
    assert_eq!(
        console.shell.power_menu(),
        Some(PowerRequest::Restart),
        "the power menu stays over home"
    );
    Ok(())
}

#[test]
fn a_game_kept_behind_home_can_fail_to_close() -> TestResult {
    let mut console = launching(2)?;
    console.press(Action::Guide);
    console.input(Input::GameMapped(UNIT.into()));
    console.settle();
    console.press(Action::Quick);
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StopGame, Effect::UnmapMenu]
    );
    assert_eq!(
        console.input(Input::GameStopFailed),
        [Effect::PauseGame, Effect::MapNotices],
        "it is suspended again"
    );
    assert_eq!(console.shell.suspended_game(), Some(2));
    Ok(())
}

impl Console {
    /// Opens the stage of the factory reset from Settings.
    fn open_factory_reset(&mut self) {
        self.open_settings();
        self.open_section(Section::System);
        self.focus_setting(SettingsRow::FactoryReset);
        assert_eq!(self.press(Action::Accept), []);
        assert_eq!(
            self.shell.settings_screen().place(),
            Place::FactoryReset(ResetButton::Back)
        );
    }

    /// Asks to erase everything, in the dialog too.
    fn erase_everything(&mut self) -> Vec<Effect> {
        self.press(Action::Down);
        assert_eq!(self.press(Action::Accept), []);
        assert_eq!(self.reset_dialog(), Some(Dialog::new(Confirm::Erase)));
        self.press(Action::Right);
        self.press(Action::Accept)
    }

    fn reset_dialog(&self) -> Option<Dialog> {
        match self.screen() {
            Screen::Settings { dialog } => *dialog,
            _ => None,
        }
    }
}

#[test]
fn a_confirmed_factory_reset_holds_the_dialog_until_the_console_restarts() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_factory_reset();
    assert_eq!(console.erase_everything(), [Effect::RequestReset]);
    console.wait(10 * REQUEST_TIMEOUT_MS);
    for action in [Action::Accept, Action::Left, Action::Back, Action::Guide] {
        assert_eq!(console.press(action), [], "the dialog waits");
        assert!(console.reset_dialog().is_some());
    }
    console.input(Input::ShuttingDown);
    assert_eq!(*console.screen(), Screen::ShuttingDown);
    Ok(())
}

#[test]
fn nothing_is_erased_while_an_import_copies() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.leave_import();
    console.open_factory_reset();
    assert_eq!(console.erase_everything(), [Effect::MapNotices]);
    assert_eq!(console.kinds(), [NoticeKind::WaitForImport]);
    assert_eq!(
        console.reset_dialog().map(|dialog| dialog.confirm),
        Some(Confirm::Erase)
    );
    console.import(Report::Finished(report_of(ImportEnd::Completed, 2)?));
    console.settle();
    assert_eq!(console.press(Action::Accept), [Effect::RequestReset]);
    Ok(())
}

#[test]
fn a_direction_held_as_the_reset_dialog_opens_does_not_act_in_it() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_factory_reset();
    console.input(Input::Pressed(Action::Down));
    console.press(Action::Accept);
    assert_eq!(console.reset_dialog(), Some(Dialog::new(Confirm::Erase)));
    assert_eq!(console.wait(2 * REPEAT_DELAY_MS), []);
    Ok(())
}

#[test]
fn both_safe_choices_leave_the_factory_reset() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_factory_reset();
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Accept), [], "Cancel has the focus");
    assert_eq!(console.reset_dialog(), None);
    console.press(Action::Up);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.place(), (Section::System, Place::Rows));
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::FactoryReset)
    );
    Ok(())
}

#[test]
fn a_refused_factory_reset_erases_nothing_and_can_be_asked_again() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_factory_reset();
    console.erase_everything();
    assert_eq!(console.input(Input::ResetRefused), [Effect::MapNotices]);
    assert_eq!(console.shell.notices()[0].kind, NoticeKind::ResetFailed);
    assert_eq!(
        console.reset_dialog().map(|dialog| dialog.confirm),
        Some(Confirm::Erase)
    );
    assert_eq!(console.press(Action::Accept), [Effect::RequestReset]);
    Ok(())
}

#[test]
fn a_factory_reset_refused_while_the_console_slept_is_told() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_factory_reset();
    console.erase_everything();
    console.input(Input::GoingToSleep);
    console.input(Input::Woke);
    assert_eq!(console.reset_dialog(), None);
    assert_eq!(console.input(Input::ResetRefused), [Effect::MapNotices]);
    assert_eq!(console.shell.notices()[0].kind, NoticeKind::ResetFailed);
    Ok(())
}

#[test]
fn quick_access_keeps_the_factory_reset_dialog_and_sleep_closes_it() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_factory_reset();
    console.press(Action::Down);
    console.press(Action::Accept);
    console.press(Action::Quick);
    console.press(Action::Quick);
    assert_eq!(console.reset_dialog(), Some(Dialog::new(Confirm::Erase)));
    console.input(Input::GoingToSleep);
    console.input(Input::Woke);
    assert_eq!(*console.screen(), Screen::SETTINGS);
    Ok(())
}

thread_local! {
    /// What text entry gave back in this test, `None` once cancelled.
    static ANSWERS: RefCell<Vec<Option<String>>> = const { RefCell::new(Vec::new()) };
}

impl Console {
    fn ask_name(&mut self) {
        let request = Request {
            text: String::new(),
            kind: Kind::Name,
            min_chars: 1,
            max: Limit::Chars(16),
            charset: Charset::Any,
        };
        self.shell
            .ask_text(TextSubject::Name, request, |_, answer| {
                ANSWERS.with_borrow_mut(|answers| answers.push(answer));
                Vec::new()
            });
    }

    fn text(&self) -> Option<String> {
        self.shell.text_entry().map(|(_, entry)| entry.text())
    }

    fn typing(&mut self, input: text_entry::Input) -> Vec<Effect> {
        self.input(Input::Typing(input))
    }

    /// The finger over a key of the second row.
    fn finger(&mut self, phase: Phase, column: f64) -> Vec<Effect> {
        self.typing(text_entry::Input::Touch {
            finger: 0,
            phase,
            x: (column + 0.5) / 12.0,
            y: 0.3,
        })
    }
}

fn answers() -> Vec<Option<String>> {
    ANSWERS.take()
}

#[test]
fn text_is_typed_by_controller_finger_and_keyboard_then_given_back() -> TestResult {
    let mut console = Console::new(20)?;
    console.ask_name();
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.text().as_deref(), Some("G"), "the first key");
    console.finger(Phase::Down, 2.0);
    assert_eq!(console.text().as_deref(), Some("Ge"), "on touch, not lift");
    console.finger(Phase::Up, 2.0);
    console.typing(text_entry::Input::Typed('é'));
    console.press(Action::Option);
    assert_eq!(answers(), [Some("Geé".to_owned())]);
    assert_eq!(console.text(), None);
    assert_eq!(console.shell.home().recent_focus, 0, "home did not move");
    console.press(Action::Right);
    assert_eq!(console.shell.home().recent_focus, 1);
    Ok(())
}

#[test]
fn the_keyboard_keeps_the_arrangement_the_player_chose() -> TestResult {
    let mut console = Console::new(20)?;
    let arrangement = |console: &Console| {
        let (_, entry) = console.shell.text_entry()?;
        Some(entry.arrangement())
    };
    console.ask_name();
    assert_eq!(arrangement(&console), Some(Arrangement::Qwerty));
    console.press(Action::Back);
    let mut languages = Language::all();
    let french = languages.find(|language| language.locale() == "fr_FR");
    console.input(Input::Language(french.unwrap_or_default()));
    console.ask_name();
    assert_eq!(arrangement(&console), Some(Arrangement::Azerty));

    let tap = |console: &mut Console| {
        let touch = |phase| text_entry::Input::Touch {
            finger: 0,
            phase,
            x: 0.25,
            y: 0.9,
        };
        let effects = console.typing(touch(Phase::Down));
        console.typing(touch(Phase::Up));
        effects
    };
    assert_eq!(tap(&mut console), [Effect::StoreSettings]);
    console.press(Action::Back);
    console.ask_name();
    assert_eq!(arrangement(&console), Some(Arrangement::Qwertz));
    let kept = |console: &Console| console.shell.settings().preferences.keyboard;
    assert_eq!(kept(&console), Some(Arrangement::Qwertz));

    // Back on the language's, it follows the language again.
    tap(&mut console);
    tap(&mut console);
    assert_eq!(arrangement(&console), Some(Arrangement::Azerty));
    assert_eq!(kept(&console), None);
    Ok(())
}

#[test]
fn the_keyboard_layout_changes_from_settings() -> TestResult {
    let mut console = region_setting(SettingsRow::KeyboardLayout)?;
    let kept = |console: &Console| console.shell.settings().preferences.keyboard;
    assert_eq!(console.shell.arrangement(), Arrangement::Qwerty);
    assert_eq!(console.press(Action::Left), [Effect::StoreSettings]);
    assert_eq!(console.shell.arrangement(), Arrangement::Qwertz);
    assert_eq!(kept(&console), Some(Arrangement::Qwertz));
    console.press(Action::Right);
    assert_eq!(kept(&console), None, "it follows the language again");
    console.input(Input::Language(french()));
    assert_eq!(console.shell.arrangement(), Arrangement::Azerty);
    Ok(())
}

#[test]
fn text_entry_opens_over_settings_and_returns_to_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.open_settings();
    console.ask_name();
    console.press(Action::Down);
    assert_eq!(console.place(), (Section::Display, Place::Sections));
    console.press(Action::Back);
    assert_eq!(answers(), [None]);
    assert_eq!(*console.screen(), Screen::SETTINGS);
    console.press(Action::Quick);
    console.press(Action::Back);
    assert_eq!(*console.screen(), Screen::SETTINGS);
    Ok(())
}

#[test]
fn quick_access_over_text_entry_keeps_the_text_and_home_leaves_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.ask_name();
    console.press(Action::Accept);
    console.press(Action::Quick);
    assert_eq!(console.screen(), &menu_over_home());
    console.finger(Phase::Down, 2.0);
    console.typing(text_entry::Input::Typed('x'));
    console.press(Action::Back);
    assert_eq!(console.screen(), &home());
    assert_eq!(console.text().as_deref(), Some("G"));

    console.press(Action::Quick);
    console.press(Action::Guide);
    assert_eq!(answers(), [None]);
    assert_eq!((console.screen(), console.text()), (&home(), None));

    console.ask_name();
    assert_eq!(console.press(Action::Guide), []);
    assert_eq!(answers(), [None]);
    assert_eq!((console.screen(), console.text()), (&home(), None));
    Ok(())
}

#[test]
fn a_held_key_stops_under_another_layer_and_asleep() -> TestResult {
    let mut console = Console::new(20)?;
    console.ask_name();
    for leave in [Input::Pressed(Action::Quick), Input::GoingToSleep] {
        console.typing(text_entry::Input::Typed('a'));
        console.typing(text_entry::Input::Typed('b'));
        console.typing(text_entry::Input::Edit {
            edit: Edit::Backspace,
            pressed: true,
        });
        let text = console.text();
        console.input(leave);
        console.wait(5_000);
        assert_eq!(console.text(), text);
        console.press(Action::Back);
    }
    Ok(())
}

#[test]
fn a_touch_on_the_dimmed_keyboard_only_lights_it() -> TestResult {
    let mut console = left_alone()?;
    console.ask_name();
    console.wait(MINUTE_MS);
    console.finger(Phase::Down, 2.0);
    console.finger(Phase::Up, 2.0);
    console.wait(2 * MINUTE_MS - 1);
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed)],
        "the timers start again at each key"
    );
    console.finger(Phase::Down, 3.0);
    console.finger(Phase::Up, 3.0);
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    assert_eq!(console.text().as_deref(), Some("E"));
    console.typing(text_entry::Input::Typed('d'));
    assert_eq!(console.text().as_deref(), Some("Ed"));
    Ok(())
}

#[test]
fn text_entry_takes_the_buttons_of_the_options_panel() -> TestResult {
    let mut console = Console::new(20)?;
    console.press(Action::Option);
    let panel = *console.screen();
    assert!(matches!(
        panel,
        Screen::Home {
            options: Some(_),
            ..
        }
    ));
    console.ask_name();
    for action in [Action::Option, Action::Down, Action::Back] {
        console.press(action);
        assert_eq!(*console.screen(), panel, "{action:?}");
    }
    assert_eq!((answers(), console.text()), (vec![None], None));
    console.press(Action::Option);
    assert_eq!(*console.screen(), Screen::HOME);
    Ok(())
}

#[test]
fn text_entry_opens_over_the_details_of_a_game() -> TestResult {
    let mut console = Console::new(20)?;
    for action in [Action::Option, Action::Down, Action::Accept] {
        console.press(action);
    }
    let details = *console.screen();
    assert!(
        console
            .shell
            .options()
            .is_some_and(|options| options.page.is_some())
    );
    console.ask_name();
    console.press(Action::Back);
    assert_eq!((answers(), console.text()), (vec![None], None));
    assert_eq!(*console.screen(), details);
    Ok(())
}

#[test]
fn text_entry_closes_with_the_options_panel_that_asked() -> TestResult {
    let mut console = Console::new(20)?;
    console.press(Action::Option);
    console.ask_name();
    console.input(Input::GoingToSleep);
    assert_eq!(*console.screen(), Screen::HOME);
    assert_eq!((answers(), console.text()), (vec![None], None));
    Ok(())
}

#[test]
fn text_entry_closes_with_the_screen_that_asked() -> TestResult {
    let mut console = Console::new(20)?;
    console.suspend(4, UNIT);
    console.open_settings();
    console.ask_name();
    console.press(Action::Accept);
    console.press(Action::Quick);
    assert_eq!(answers(), [], "the menu is only over it");
    console.press(Action::Guide);
    assert_eq!(*console.screen(), Screen::HOME);
    assert_eq!((answers(), console.text()), (vec![None], None));
    Ok(())
}

#[test]
fn profiles_and_who_plays_left_alone_dim_then_ask_for_sleep() -> TestResult {
    for who_plays in [false, true] {
        let mut console = left_alone()?;
        console.profiles(ProfileReport::Added(profile(1)));
        if who_plays {
            console.press(Action::Accept);
        } else {
            console.open_profiles();
        }
        console.wait(2 * MINUTE_MS - DIM_LEAD_MS);
        assert_eq!(console.lights(), [(PANEL, Light::Dimmed)]);
        let place = |console: &Console| {
            let profiles = console.shell.profiles();
            (
                profiles.place(),
                profiles.focus(),
                console.shell.who_plays(),
            )
        };
        let before = place(&console);
        for action in [Action::Right, Action::Action, Action::Accept] {
            console.lights();
            console.press(action);
            assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
            assert_eq!(place(&console), before, "{action:?} only lights the screen");
            console.wait(2 * MINUTE_MS);
        }
        assert_eq!(
            console.wait(8 * MINUTE_MS),
            [Effect::Request(PowerRequest::Sleep)]
        );
        console.input(Input::GoingToSleep);
        console.input(Input::Woke);
        let shown = if who_plays { home() } else { profiles() };
        assert_eq!(*console.screen(), shown);
        assert_eq!(console.shell.who_plays(), None, "sleep closes the layers");
    }
    Ok(())
}

#[test]
fn no_idle_timer_runs_while_a_change_of_profile_waits() -> TestResult {
    let mut console = left_alone()?;
    console.suspend(1, UNIT);
    console.profiles(ProfileReport::Added(profile(1)));
    console.lights();
    console.open_profiles();
    console.choose_after(1);
    assert_eq!(console.confirm(), [Effect::StopGame]);
    assert_eq!(console.wait(60 * MINUTE_MS), []);
    assert_eq!(console.lights(), []);
    assert_eq!(console.end(Exit::Normal), [make_current(1)]);
    console.made_current(1, &[])?;
    assert_eq!(*console.screen(), home());
    console.wait(2 * MINUTE_MS - DIM_LEAD_MS - 1);
    assert_eq!(console.lights(), []);
    console.wait(1);
    assert_eq!(console.lights(), [(PANEL, Light::Dimmed)]);
    Ok(())
}

#[test]
fn a_change_of_profile_that_waits_through_a_sleep_acts_after_the_wake() -> TestResult {
    let mut console = left_alone()?;
    console.suspend(1, UNIT);
    console.profiles(ProfileReport::Added(profile(1)));
    console.open_profiles();
    console.choose_after(1);
    console.confirm();
    console.lights();
    console.input(Input::GoingToSleep);
    assert_eq!(console.lights(), [(PANEL, Light::Off)]);
    assert_eq!(console.end(Exit::Normal), []);
    assert_eq!(console.lights(), [], "the screen stays off");
    let effects = console.input(Input::Woke);
    assert_eq!(effects.last(), Some(&make_current(1)));
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);

    // The library answers as the console falls asleep again.
    console.input(Input::GoingToSleep);
    assert_eq!(console.made_current(1, &[])?, []);
    assert_eq!(*console.screen(), profiles());
    assert_eq!(console.lights(), [(PANEL, Light::Off)]);
    let effects = console.input(Input::Woke);
    assert!(effects.contains(&Effect::HistoryChanged));
    assert_eq!(*console.screen(), home());
    assert_eq!(console.current(), 1);
    Ok(())
}

#[test]
fn a_game_closed_for_another_profile_tells_that_it_was_not_saved() -> TestResult {
    let mut console = Console::with_a_game_suspended()?;
    console.input(Input::SaveError(Some(SaveError::NoSpace)));
    console.open_profiles();
    console.choose_after(1);
    assert_eq!(console.shell.save_error(), Some(SaveError::NoSpace));
    assert_eq!(console.confirm(), [Effect::StopGame]);
    let effects = console.end(Exit::SaveFailed);
    assert!(effects.contains(&make_current(1)));
    let notices = console.shell.notices();
    let last = notices.last().map(|notice| (&notice.kind, notice.subject));
    assert_eq!(last, Some((&NoticeKind::ClosedUnsaved, Subject::Game(1))));
    console.made_current(1, &[])?;
    assert_eq!(console.shell.save_error(), None);
    Ok(())
}

#[test]
fn the_open_game_sees_the_buttons_of_the_chosen_layout() -> ImportResult {
    let mut console = Console::new(0)?;
    console.shell.library = library_with_buttons(2)?;
    assert_eq!(console.shell.game_buttons(), None, "no game is open");
    console.press(Action::Accept);
    let in_place = ButtonMarks::ALL.map(|marks| (marks, SeenButtons::default()));
    assert_eq!(console.shell.game_buttons(), Some(in_place));

    console
        .shell
        .preferences
        .change(SettingsRow::ButtonsInGames, true);
    let [unknown, (_, xbox), playstation, nintendo] =
        console.shell.game_buttons().ok_or("a game is open")?;
    assert_eq!(
        xbox.0[..2],
        [Some(Position::East), Some(Position::South)],
        "A is on the button marked A"
    );
    assert_eq!(
        [unknown, playstation, nintendo],
        [in_place[0], in_place[2], in_place[3]]
    );
    Ok(())
}

const NEXT: &str = "0.2.0";

fn directory_of(drive: u32) -> PathBuf {
    format!("/run/media/{drive}").into()
}

fn update_on(drive: u32) -> Update {
    Update {
        version: NEXT.into(),
        source: updates::Source::Drive {
            drive: DriveId(drive),
            directory: directory_of(drive),
        },
    }
}

/// `drive` holds the update of [`update_on`].
fn found_update(drive: u32) -> updates::Report {
    updates::Report::Found {
        drive: DriveId(drive),
        version: NEXT.into(),
        directory: directory_of(drive),
    }
}

impl Console {
    fn update(&mut self, report: updates::Report) -> Vec<Effect> {
        self.input(Input::Update(report))
    }

    /// Connects `drive`, which holds an update.
    fn offer_update(&mut self, drive: u32) {
        self.drives(&[drive]);
        self.update(found_update(drive));
        self.settle();
    }

    /// Opens the stage of the update from Settings.
    fn open_update(&mut self) {
        self.open_settings();
        self.open_section(Section::System);
        self.focus_setting(SettingsRow::SystemUpdate);
        self.press(Action::Accept);
        assert!(self.update_step().is_some());
    }

    /// Connects drive 1, which holds an update, and opens its stage.
    fn open_update_stage(&mut self) {
        self.open_update();
        assert_eq!(self.update_step(), Some(UpdateStep::Waiting));
        self.offer_update(1);
        assert_eq!(
            self.update_step(),
            Some(UpdateStep::Found(Origin::Drive(DriveId(1))))
        );
    }

    /// Connects drive 1, which holds an update, and applies it.
    fn apply_update(&mut self) {
        self.open_update_stage();
        assert_eq!(
            self.press(Action::Accept),
            [Effect::ApplyUpdate(update_on(1))]
        );
        assert_eq!(self.update_step(), Some(UpdateStep::Applying));
    }

    fn update_ready(&mut self) {
        self.update(updates::Report::Ready {
            version: NEXT.into(),
        });
        self.settle();
    }

    fn update_step(&self) -> Option<UpdateStep> {
        match self.place().1 {
            Place::UpdateStage { step, .. } => Some(step),
            _ => None,
        }
    }

    fn update_stop(&self) -> Option<Stop> {
        match self.shell.system_update().progress() {
            Progress::Stopped { stop, .. } => Some(*stop),
            _ => None,
        }
    }

    /// The step the stage shows once closed and opened again.
    fn reopened_step(&mut self) -> Option<UpdateStep> {
        self.press(Action::Back);
        assert_eq!(self.place().1, Place::Rows);
        self.press(Action::Accept);
        self.update_step()
    }
}

#[test]
fn an_update_is_applied_then_restarts_the_console() -> TestResult {
    let mut console = Console::new(3)?;
    console.apply_update();
    console.update(updates::Report::Applying {
        version: NEXT.into(),
        directory: Some(directory_of(1)),
        progress: 40,
    });
    assert_eq!(
        *console.shell.system_update().progress(),
        Progress::Applying {
            version: NEXT.into(),
            percent: 40,
            from: Some(Origin::Drive(DriveId(1))),
        }
    );
    console.update_ready();
    assert_eq!(console.update_step(), Some(UpdateStep::Ready));
    assert_eq!(console.kinds(), [], "the stage tells it");
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Request(PowerRequest::Restart)]
    );
    let waits = console.place();
    for action in [Action::Guide, Action::Accept, Action::Back, Action::Down] {
        assert_eq!(console.press(action), [], "{action:?}");
        assert_eq!(console.place(), waits, "{action:?}");
    }
    console.input(Input::RequestRefused(PowerRequest::Restart));
    console.press(Action::Back);
    assert_eq!(console.place().1, Place::Rows);
    Ok(())
}

impl Console {
    /// A cable connects the console to a network, or no longer does; returns the
    /// effects but those on the clock.
    fn cable(&mut self, connected: bool) -> Vec<Effect> {
        let mut effects = self.input(by_cable(if connected {
            WiredLink::Connected
        } else {
            WiredLink::Unplugged
        }));
        effects.retain(|effect| !matches!(effect, Effect::FollowNetworkTime(_)));
        effects
    }

    fn answer_online(&mut self, answer: updates::Online) -> Vec<Effect> {
        self.update(updates::Report::Online(answer))
    }

    /// Opens the stage of the update, which finds one online.
    fn find_online(&mut self) {
        self.cable(true);
        self.open_update();
        self.wait(SPINNER_MINIMUM_MS);
        self.answer_online(updates::Online::Newer(NEXT.into()));
        self.settle();
        assert_eq!(self.update_step(), Some(UpdateStep::Found(Origin::Online)));
    }
}

#[test]
fn a_stage_without_an_update_looks_for_one_online() -> TestResult {
    let mut console = Console::new(3)?;
    console.shell.preferences.look_for_updates = false;
    let looks = Effect::LookForUpdateOnline;
    assert_eq!(console.cable(true), []);
    console.open_settings();
    console.open_section(Section::System);
    console.focus_setting(SettingsRow::SystemUpdate);
    assert_eq!(console.press(Action::Accept), std::slice::from_ref(&looks));
    assert_eq!(console.shell.online_search(), Some(OnlineSearch::Searching));

    console.answer_online(updates::Online::UpToDate);
    assert_eq!(
        console.shell.online_search(),
        Some(OnlineSearch::Searching),
        "its spinner shows long enough"
    );
    assert_eq!(console.wait(SPINNER_MINIMUM_MS), []);
    assert_eq!(console.shell.online_search(), Some(OnlineSearch::UpToDate));
    assert_eq!(console.update_step(), Some(UpdateStep::Waiting));

    console.press(Action::Back);
    assert_eq!(console.press(Action::Accept), [looks], "opened again");
    console.wait(SPINNER_MINIMUM_MS);
    assert_eq!(console.answer_online(updates::Online::Unanswered), []);
    assert_eq!(
        console.shell.online_search(),
        Some(OnlineSearch::Unanswered)
    );
    assert_eq!(console.wait(60_000), [], "it does not insist");
    assert_eq!(console.kinds(), []);
    Ok(())
}

#[test]
fn a_console_without_a_network_says_nothing_of_it() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_update();
    assert_eq!(console.shell.online_search(), None);
    assert_eq!(console.cable(true), [Effect::LookForUpdateOnline]);
    assert_eq!(console.cable(false), []);
    assert_eq!(console.shell.online_search(), None);
    assert_eq!(console.cable(true), [Effect::LookForUpdateOnline]);
    assert_eq!(console.cable(false), []);
    console.answer_online(updates::Online::Unanswered);
    assert_eq!(console.cable(true), [Effect::LookForUpdateOnline]);
    console.wait(SPINNER_MINIMUM_MS);
    assert_eq!(console.shell.online_search(), Some(OnlineSearch::Searching));
    Ok(())
}

#[test]
fn a_look_left_and_asked_for_again_is_the_same() -> TestResult {
    let mut console = Console::new(3)?;
    console.cable(true);
    console.open_update();
    console.press(Action::Back);
    assert_eq!(console.press(Action::Accept), []);
    console.press(Action::Back);
    console.wait(SPINNER_MINIMUM_MS);
    console.answer_online(updates::Online::Newer(NEXT.into()));
    assert_eq!(console.kinds(), [], "the notice waits for home");
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Found(Origin::Online))
    );
    Ok(())
}

const HOUR_MS: u64 = 60 * 60 * 1000;

#[test]
fn the_console_looks_for_an_update_by_itself_and_tells_of_it_once() -> TestResult {
    let mut console = Console::new(3)?;
    let looks = Effect::LookForUpdateOnline;
    assert_eq!(console.cable(true), std::slice::from_ref(&looks));
    console.answer_online(updates::Online::Unanswered);
    assert!(!console.wait(RETRY_MS - 1).contains(&looks));
    assert!(console.wait(1).contains(&looks), "without an answer");
    console.answer_online(updates::Online::Newer(NEXT.into()));
    console.wait(SPINNER_MINIMUM_MS);
    assert_eq!(console.kinds(), [NoticeKind::UpdateOnline(NEXT.into())]);
    assert!(!console.wait(23 * HOUR_MS).contains(&looks));
    assert!(console.wait(HOUR_MS).contains(&looks), "a day later");
    console.answer_online(updates::Online::Newer(NEXT.into()));
    console.wait(SPINNER_MINIMUM_MS);
    assert_eq!(console.kinds(), [], "told already");
    Ok(())
}

#[test]
fn an_update_online_is_never_told_over_a_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.cable(true);
    console.play(0, "one");
    console.answer_online(updates::Online::Newer(NEXT.into()));
    let during = console.wait(48 * HOUR_MS);
    assert!(!during.contains(&Effect::LookForUpdateOnline));
    assert_eq!(console.kinds(), []);
    console.press(Action::Guide);
    console.input(Input::Released(Action::Guide));
    console.settle();
    assert_eq!(console.kinds(), [NoticeKind::UpdateOnline(NEXT.into())]);
    console.press(Action::Accept);
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(console.kinds(), [], "it goes with home");
    Ok(())
}

#[test]
fn an_update_online_waits_for_the_picture_to_be_told() -> TestResult {
    let mut console = left_alone()?;
    console.cable(true);
    console.wait(2 * MINUTE_MS);
    console.answer_online(updates::Online::Newer(NEXT.into()));
    assert_eq!(console.kinds(), []);
    console.press(Action::Right);
    assert_eq!(console.kinds(), [NoticeKind::UpdateOnline(NEXT.into())]);
    Ok(())
}

#[test]
fn a_version_online_that_did_not_start_is_offered_by_the_stage_only() -> TestResult {
    let mut console = Console::new(3)?;
    console.cable(true);
    console.wait(SPINNER_MINIMUM_MS);
    console.answer_online(updates::Online::Tried(NEXT.into()));
    assert_eq!(console.kinds(), []);
    console.open_update();
    console.wait(SPINNER_MINIMUM_MS);
    console.answer_online(updates::Online::Tried(NEXT.into()));
    assert_eq!(console.shell.update_version(), Some(NEXT));
    Ok(())
}

#[test]
fn the_console_looks_again_once_connected_again() -> TestResult {
    let mut console = Console::new(3)?;
    let looks = [Effect::LookForUpdateOnline];
    assert_eq!(console.cable(true), looks);
    console.cable(false);
    assert_eq!(console.cable(true), looks);
    console.answer_online(updates::Online::UpToDate);
    console.wait(SPINNER_MINIMUM_MS);
    console.cable(false);
    assert_eq!(console.cable(true), [], "it has its answer");
    Ok(())
}

#[test]
fn an_update_that_the_stage_showed_is_not_told_again() -> TestResult {
    let mut console = Console::new(3)?;
    console.find_online();
    console.presses(Action::Back, 3);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.kinds(), []);
    Ok(())
}

#[test]
fn the_look_for_updates_can_be_off() -> TestResult {
    let mut console = Console::new(3)?;
    console.cable(true);
    console.answer_online(updates::Online::UpToDate);
    console.wait(SPINNER_MINIMUM_MS);
    console.open_settings();
    console.open_section(Section::System);
    console.focus_setting(SettingsRow::LookForUpdates);
    console.press(Action::Accept);
    assert!(!console.shell.preferences().look_for_updates);
    console.press(Action::Up);
    assert_eq!(console.press(Action::Accept), [Effect::LookForUpdateOnline]);
    console.presses(Action::Back, 3);
    console.answer_online(updates::Online::Newer(NEXT.into()));
    assert!(
        !console
            .wait(48 * HOUR_MS)
            .contains(&Effect::LookForUpdateOnline)
    );
    assert_eq!(console.kinds(), []);
    Ok(())
}

#[test]
fn the_look_for_updates_turned_on_again_looks_at_once() -> TestResult {
    let mut console = Console::new(3)?;
    console.cable(true);
    console.answer_online(updates::Online::UpToDate);
    console.wait(SPINNER_MINIMUM_MS);
    console.open_settings();
    console.open_section(Section::System);
    console.focus_setting(SettingsRow::LookForUpdates);
    console.presses(Action::Accept, 2);
    let back = [Action::Back, Action::Back].map(|action| console.press(action));
    assert!(back.concat().contains(&Effect::LookForUpdateOnline));
    Ok(())
}

#[test]
fn an_update_online_is_downloaded_and_waits_for_the_restart() -> TestResult {
    let mut console = Console::new(3)?;
    console.find_online();
    assert_eq!(console.shell.update_version(), Some(NEXT));
    let online = Update {
        version: NEXT.into(),
        source: updates::Source::Online,
    };
    assert_eq!(console.press(Action::Accept), [Effect::ApplyUpdate(online)]);
    console.update(updates::Report::Applying {
        version: NEXT.into(),
        directory: None,
        progress: 40,
    });
    assert_eq!(console.shell.update_origin(), Some(Origin::Online));
    console.drives(&[1]);
    console.drives(&[]);
    assert_eq!(console.update_step(), Some(UpdateStep::Applying));
    console.update_ready();
    assert_eq!(console.update_step(), Some(UpdateStep::Ready));
    Ok(())
}

#[test]
fn an_update_online_goes_with_the_connection() -> TestResult {
    let mut console = Console::new(3)?;
    console.find_online();
    console.cable(false);
    assert_eq!(console.update_step(), Some(UpdateStep::Waiting));
    assert_eq!(console.press(Action::Accept), []);
    Ok(())
}

#[test]
fn a_download_that_stops_is_told_and_can_be_started_again() -> TestResult {
    for failure in [Failure::Damaged, Failure::NotWritten] {
        let mut console = Console::new(3)?;
        console.find_online();
        console.press(Action::Accept);
        console.update(updates::Report::Stopped(failure));
        console.settle();
        assert_eq!(console.update_stop(), Some(Stop::NotDownloaded));
        console.press(Action::Accept);
        assert_eq!(console.place().1, Place::Rows);
        assert_eq!(console.press(Action::Accept), [Effect::LookForUpdateOnline]);
    }
    Ok(())
}

#[test]
fn an_update_on_a_drive_comes_before_the_one_online() -> TestResult {
    let mut console = Console::new(3)?;
    console.cable(true);
    console.answer_online(updates::Online::UpToDate);
    console.wait(SPINNER_MINIMUM_MS);
    console.offer_update(1);
    console.open_update();
    let on_drive = UpdateStep::Found(Origin::Drive(DriveId(1)));
    assert_eq!(console.update_step(), Some(on_drive));
    assert_eq!(console.shell.online_search(), None);
    assert!(console.drives(&[]).contains(&Effect::LookForUpdateOnline));

    console.wait(SPINNER_MINIMUM_MS);
    console.answer_online(updates::Online::Newer(NEXT.into()));
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Found(Origin::Online))
    );
    console.offer_update(2);
    let on_drive = UpdateStep::Found(Origin::Drive(DriveId(2)));
    assert_eq!(console.update_step(), Some(on_drive));
    Ok(())
}

#[test]
fn an_update_waits_for_the_charger_below_30_percent() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_update_stage();
    console.input(battery(29, Charge::Discharging, Warning::None));
    console.settle();
    assert_eq!(console.press(Action::Accept), [Effect::MapNotices]);
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Found(Origin::Drive(DriveId(1)))),
        "it stays"
    );
    assert_eq!(console.kinds(), [NoticeKind::ConnectToUpdate]);
    assert_eq!(console.sound(Action::Accept), None);

    console.input(battery(29, Charge::Charging, Warning::None));
    console.settle();
    assert_eq!(console.kinds(), [NoticeKind::Charging(29)]);
    let effects = console.press(Action::Accept);
    assert_eq!(effects, [Effect::ApplyUpdate(update_on(1))]);

    let mut console = Console::new(3)?;
    console.open_update_stage();
    console.input(battery(30, Charge::Discharging, Warning::None));
    console.settle();
    let effects = console.press(Action::Accept);
    assert_eq!(effects, [Effect::ApplyUpdate(update_on(1))]);
    Ok(())
}

#[test]
fn an_update_goes_on_while_its_stage_is_closed() -> TestResult {
    let mut console = Console::new(3)?;
    console.apply_update();
    assert_eq!(console.reopened_step(), Some(UpdateStep::Applying));
    console.press(Action::Back);
    assert_eq!(console.input(Input::PowerKey { pressed: true }), []);
    console.input(Input::PowerKey { pressed: false });
    assert_eq!(console.kinds(), [NoticeKind::WaitForUpdate]);

    console.update_ready();
    assert_eq!(console.place().1, Place::Rows);
    assert!(console.kinds().contains(&NoticeKind::UpdateReady));
    assert!(!console.shell.writing());
    console.press(Action::Accept);
    assert_eq!(console.update_step(), Some(UpdateStep::Ready));
    Ok(())
}

#[test]
fn a_drive_that_holds_an_update_is_announced_once_and_not_on_its_stage() -> TestResult {
    let mut console = Console::new(3)?;
    console.offer_update(1);
    let found = NoticeKind::UpdateFound(NEXT.into());
    assert_eq!(console.kinds(), std::slice::from_ref(&found));
    console.drives(&[]);
    assert!(!console.kinds().contains(&found), "it left with the drive");

    console.open_update();
    assert_eq!(console.update_step(), Some(UpdateStep::Waiting));
    console.offer_update(2);
    assert!(!console.kinds().contains(&found));
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Found(Origin::Drive(DriveId(2))))
    );
    Ok(())
}

#[test]
fn a_drive_there_at_the_start_is_not_announced() -> TestResult {
    let mut console = Console::new(3)?;
    console.input(Input::Drives(vec![Drive {
        plugged_in: false,
        ..usb(1)
    }]));
    console.update(found_update(1));
    assert_eq!(console.kinds(), []);
    console.open_update();
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Found(Origin::Drive(DriveId(1))))
    );
    Ok(())
}

#[test]
fn an_update_that_is_not_for_the_console_is_told_and_not_offered() -> TestResult {
    let mut console = Console::new(3)?;
    console.drives(&[1]);
    console.update(updates::Report::Untrusted(DriveId(1)));
    assert_eq!(console.kinds(), [NoticeKind::UpdateDamaged]);
    console.open_update();
    assert_eq!(console.update_step(), Some(UpdateStep::Waiting));
    Ok(())
}

#[test]
fn the_stage_waits_for_a_drive_again_once_its_own_is_gone() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_update();
    console.offer_update(1);
    console.drives(&[1, 2]);
    console.update(found_update(2));
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Found(Origin::Drive(DriveId(1))))
    );
    console.drives(&[2]);
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Found(Origin::Drive(DriveId(2))))
    );
    assert_eq!(
        console.press(Action::Accept),
        [],
        "a press meant for the update that was offered"
    );
    console.drives(&[]);
    assert_eq!(console.update_step(), Some(UpdateStep::Waiting));
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.kinds(), [], "the stage tells it");
    Ok(())
}

#[test]
fn an_update_that_stops_says_why_and_can_be_started_again() -> TestResult {
    let mut console = Console::new(3)?;
    console.apply_update();
    console.drives(&[]);
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Applying),
        "until the service ends"
    );
    console.update(updates::Report::Stopped(Failure::NotWritten));
    console.settle();
    assert_eq!(console.update_step(), Some(UpdateStep::Stopped));
    assert_eq!(console.update_stop(), Some(Stop::DriveRemoved));
    console.press(Action::Accept);
    assert_eq!(console.place().1, Place::Rows);
    assert_eq!(console.update_stop(), None, "the stage has told it");

    console.offer_update(2);
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.press(Action::Back);
    console.update(updates::Report::Stopped(Failure::Damaged));
    assert!(console.kinds().contains(&NoticeKind::UpdateStopped));
    console.press(Action::Accept);
    assert_eq!(console.update_step(), Some(UpdateStep::Stopped));
    assert!(console.update_stop().is_some());
    console.drives(&[2, 3]);
    console.update(updates::Report::NotFound(DriveId(3)));
    assert!(console.update_stop().is_some());
    console.drives(&[2, 3, 4]);
    console.update(updates::Report::Untrusted(DriveId(4)));
    assert!(console.update_stop().is_some(), "until it is closed");
    console.press(Action::Back);
    assert_eq!(console.update_stop(), None);
    Ok(())
}

#[test]
fn a_stage_opened_before_the_first_report_follows_the_update() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_update();
    assert_eq!(console.update_step(), Some(UpdateStep::Waiting));
    console.update(updates::Report::Applying {
        version: NEXT.into(),
        directory: Some(directory_of(1)),
        progress: 40,
    });
    assert_eq!(console.update_step(), Some(UpdateStep::Applying));

    let mut console = Console::new(3)?;
    console.open_update();
    console.update_ready();
    assert_eq!(console.update_step(), Some(UpdateStep::Ready));
    Ok(())
}

#[test]
fn a_shell_that_restarts_during_an_update_names_the_removal_of_its_drive() -> TestResult {
    for drives in [[1, 2], [2, 1]] {
        let mut console = Console::new(3)?;
        console.drives(&drives);
        console.update(updates::Report::Applying {
            version: NEXT.into(),
            directory: Some(directory_of(1)),
            progress: 0,
        });
        console.drives(&[2]);
        console.update(updates::Report::Stopped(Failure::NotWritten));
        assert_eq!(console.update_stop(), Some(Stop::DriveRemoved));
    }
    Ok(())
}

#[test]
fn an_update_cut_short_names_the_removal_of_its_drive_reported_after() -> TestResult {
    let stopped = Some(Stop::Failed(Failure::Damaged));
    for (wait_ms, expected) in [(500, Some(Stop::DriveRemoved)), (60_000, stopped)] {
        let mut console = Console::new(3)?;
        console.apply_update();
        console.update(updates::Report::Stopped(Failure::Damaged));
        assert_eq!(console.update_stop(), stopped);
        console.wait(wait_ms);
        console.drives(&[]);
        assert_eq!(console.update_stop(), expected, "{wait_ms} ms after");
    }
    Ok(())
}

#[test]
fn the_removal_of_the_drive_leaves_the_notice_of_the_end() -> TestResult {
    let ready = updates::Report::Ready {
        version: NEXT.into(),
    };
    let stopped = updates::Report::Stopped(Failure::NotWritten);
    for (end, told) in [
        (ready, NoticeKind::UpdateReady),
        (stopped, NoticeKind::UpdateStopped),
    ] {
        let mut console = Console::new(3)?;
        console.apply_update();
        console.press(Action::Back);
        console.update(end);
        console.drives(&[]);
        assert_eq!(console.kinds(), [told]);
    }
    Ok(())
}

#[test]
fn a_damaged_update_shows_on_the_stage() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_update();
    console.drives(&[1]);
    console.update(updates::Report::Untrusted(DriveId(1)));
    assert!(console.shell.system_update().damaged());
    assert_eq!(console.kinds(), [], "the stage tells it");

    console.drives(&[1, 2]);
    console.update(found_update(2));
    assert!(!console.shell.system_update().damaged());
    console.drives(&[1, 2, 3]);
    console.update(updates::Report::Untrusted(DriveId(3)));
    assert_eq!(console.kinds(), [NoticeKind::UpdateDamaged]);
    Ok(())
}

#[test]
fn only_the_last_look_at_a_drive_counts() -> TestResult {
    let mut console = Console::new(3)?;
    console.drives(&[1]);
    let mut drive = usb(1);
    drive.mounts.push("/run/media/1/late".into());
    console.input(Input::Drives(vec![drive]));
    console.update(updates::Report::NotFound(DriveId(1)));
    console.update(found_update(1));
    assert_eq!(console.kinds(), [NoticeKind::UpdateFound(NEXT.into())]);
    Ok(())
}

#[test]
fn the_end_of_a_copy_tells_of_the_removal_of_its_drive() -> ImportResult {
    let removed = ImportEnd::Interrupted(Interruption::DriveRemoved);
    for removal_first in [true, false] {
        let mut console = Console::new(3)?;
        console.copy(&three_games()?);
        console.update(found_update(1));
        console.leave_import();
        console.open_update();
        assert_eq!(
            console.update_step(),
            Some(UpdateStep::Found(Origin::Drive(DriveId(1))))
        );
        if removal_first {
            console.drives(&[]);
        }
        console.import(Report::Finished(report_of(removed, 1)?));
        console.drives(&[]);
        assert_eq!(console.update_step(), Some(UpdateStep::Waiting));
        assert_eq!(
            console.kinds(),
            [NoticeKind::RemovedDuringImport {
                imported: 1,
                games: 2,
            }]
        );
    }
    Ok(())
}

#[test]
fn an_update_that_starts_withdraws_its_offer() -> TestResult {
    let mut console = Console::new(3)?;
    console.offer_update(1);
    assert_eq!(console.kinds(), [NoticeKind::UpdateFound(NEXT.into())]);
    console.open_update();
    console.press(Action::Accept);
    assert_eq!(console.update_step(), Some(UpdateStep::Applying));
    assert_eq!(console.kinds(), []);
    Ok(())
}

#[test]
fn the_stage_keeps_to_the_update_it_offers() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_update();
    console.offer_update(1);
    console.drives(&[1, 2]);
    console.update(updates::Report::Found {
        drive: DriveId(2),
        version: "0.3.0".into(),
        directory: directory_of(2),
    });
    assert_eq!(console.shell.update_version(), Some(NEXT));
    assert_eq!(
        console.press(Action::Accept),
        [Effect::ApplyUpdate(update_on(1))]
    );
    Ok(())
}

#[test]
fn the_stage_waits_while_its_drive_is_looked_at_again() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_update();
    console.offer_update(1);
    let mut drive = usb(1);
    drive.mounts.push("/run/media/1/late".into());
    console.input(Input::Drives(vec![drive]));
    assert_eq!(console.update_step(), Some(UpdateStep::Waiting));
    console.update(found_update(1));
    assert_eq!(
        console.update_step(),
        Some(UpdateStep::Found(Origin::Drive(DriveId(1))))
    );
    assert_eq!(console.kinds(), []);
    Ok(())
}

#[test]
fn the_console_stays_awake_to_show_the_end_of_an_update() -> TestResult {
    let mut console = Console::new(3)?;
    console.shell.preferences.sleep_after_on_tv = SleepAfterOnTv::OneHour;
    let sleep = Effect::Request(PowerRequest::Sleep);
    console.apply_update();
    assert!(!console.wait(3_600_000).contains(&sleep));
    console.update_ready();
    assert!(!console.wait(60_000).contains(&sleep));
    assert!(console.wait(3_600_000).contains(&sleep));
    Ok(())
}

#[test]
fn nothing_restarts_or_erases_the_console_during_a_write() -> ImportResult {
    let mut console = Console::new(3)?;
    console.update(updates::Report::Applying {
        version: NEXT.into(),
        directory: Some(directory_of(1)),
        progress: 0,
    });
    console.open_factory_reset();
    assert_eq!(console.erase_everything(), [Effect::MapNotices]);
    assert_eq!(console.kinds(), [NoticeKind::WaitForUpdate]);
    assert!(console.reset_dialog().is_some());
    Ok(())
}

#[test]
fn a_drive_without_games_is_told_once_it_holds_no_update_either() -> ImportResult {
    let no_games = found(&[])?;
    let version = NoticeKind::UpdateFound(NEXT.into());
    for (held, told) in [
        (found_update(1), version),
        (
            updates::Report::Untrusted(DriveId(1)),
            NoticeKind::UpdateDamaged,
        ),
        (
            updates::Report::NotFound(DriveId(1)),
            NoticeKind::NoGamesFound,
        ),
    ] {
        let mut console = Console::new(3)?;
        console.drives(&[1]);
        console.scanned(1, Some(&no_games));
        assert_eq!(console.kinds(), []);
        console.update(held.clone());
        assert_eq!(console.kinds(), std::slice::from_ref(&told));

        let mut console = Console::new(3)?;
        console.drives(&[1]);
        console.update(held);
        console.scanned(1, Some(&no_games));
        assert_eq!(console.kinds(), [told], "in the other order too");
    }
    Ok(())
}

/// A console whose games have an A and a B to place, played with a
/// controller marked as an Xbox one, on the page of the buttons of the first.
fn on_the_buttons_page() -> Result<Console, Box<dyn std::error::Error>> {
    let mut console = Console::new(0)?;
    console.shell.library = library_with_buttons(20)?;
    console.input(Input::Marks(ButtonMarks::Xbox));
    console.press(Action::Option);
    console.presses(Action::Down, 2);
    console.press(Action::Accept);
    Ok(console)
}

impl Console {
    /// Where A and B are, on the page of the buttons.
    fn places(&self) -> Vec<Position> {
        let places = self.shell.placed_buttons();
        let buttons = places.iter().flat_map(ButtonPlaces::iter);
        buttons.map(|(_, place)| place).collect()
    }

    /// Goes from the layout to a button of the controller, on that page.
    fn go_to(&mut self, side: Action, down: usize) {
        self.press(Action::Down);
        if side == Action::Right {
            self.press(Action::Right);
        }
        self.presses(Action::Down, down);
    }

    fn focused_button(&self) -> Option<ButtonsFocus> {
        Some(self.shell.options()?.buttons_page()?.focus)
    }

    fn focused_choice(&self) -> Option<GameButton> {
        Some(self.shell.button_choice()?.focus)
    }
}

#[test]
fn the_buttons_of_a_game_follow_the_layout_chosen_for_it() -> Result<(), Box<dyn std::error::Error>>
{
    let mut console = on_the_buttons_page()?;
    assert_eq!(console.places(), [Position::East, Position::South]);
    assert_eq!(console.shell.layout_choice(0), LayoutChoice::Console);

    assert_eq!(console.press(Action::Left), [Effect::StoreSettings]);
    assert_eq!(console.shell.layout_choice(0), LayoutChoice::Matching);
    assert_eq!(console.places(), [Position::South, Position::East]);
    assert_eq!(console.shell.layout_choice(1), LayoutChoice::Console);

    assert_eq!(console.press(Action::Right), [Effect::StoreSettings]);
    assert_eq!(
        console.shell.settings().game_layouts,
        BTreeMap::new(),
        "a game that follows the console's setting is not kept"
    );
    assert_eq!(console.press(Action::Accept), []);
    console
        .shell
        .preferences
        .change(SettingsRow::ButtonsInGames, true);
    assert_eq!(console.places(), [Position::South, Position::East]);
    assert_eq!(console.press(Action::Right), [Effect::StoreSettings]);
    assert_eq!(console.shell.layout_choice(0), LayoutChoice::Original);
    assert_eq!(console.places(), [Position::East, Position::South]);
    Ok(())
}

/// How far down the right side the bottom face button is.
const TO_SOUTH: usize = 6;

#[test]
fn the_focus_goes_around_the_drawing_of_the_controller() -> Result<(), Box<dyn std::error::Error>> {
    let mut console = on_the_buttons_page()?;
    let at = |position| Some(ButtonsFocus::Button(position));
    assert_eq!(
        console.press(Action::Up),
        [Effect::Boundary(Some(Direction::Up))]
    );
    console.press(Action::Down);
    assert_eq!(console.focused_button(), at(Position::Select));
    assert_eq!(
        console.press(Action::Left),
        [Effect::Boundary(Some(Direction::Left))]
    );
    console.press(Action::Right);
    assert_eq!(console.focused_button(), at(Position::Start));
    assert_eq!(
        console.press(Action::Right),
        [Effect::Boundary(Some(Direction::Right))]
    );
    console.presses(Action::Down, TO_SOUTH);
    assert_eq!(console.focused_button(), at(Position::South));
    console.press(Action::Left);
    assert_eq!(
        console.focused_button(),
        at(Position::L3),
        "the last one of the shorter side"
    );
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    console.presses(Action::Up, 4);
    assert_eq!(console.focused_button(), Some(ButtonsFocus::Layout));
    Ok(())
}

#[test]
fn a_button_does_what_the_player_chooses() -> Result<(), Box<dyn std::error::Error>> {
    let mut console = on_the_buttons_page()?;
    console.go_to(Action::Left, 2);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(
        console.focused_choice(),
        Some(GameButton::A),
        "the first one, as L1 does nothing"
    );
    assert_eq!(console.press(Action::Accept), [Effect::StoreSettings]);
    assert_eq!(console.focused_choice(), None);
    assert_eq!(console.places(), [Position::L1, Position::South]);
    assert_eq!(console.shell.layout_choice(0), LayoutChoice::Custom);

    console.press(Action::Accept);
    console.press(Action::Down);
    assert_eq!(console.focused_choice(), Some(GameButton::B));
    assert_eq!(console.press(Action::Accept), [Effect::StoreSettings]);
    assert_eq!(
        console.places(),
        [Position::South, Position::L1],
        "the two trade places"
    );

    console.presses(Action::Up, 3);
    console.press(Action::Left);
    assert_eq!(console.shell.layout_choice(0), LayoutChoice::Matching);
    console.press(Action::Right);
    assert_eq!(
        (console.shell.layout_choice(0), console.places()),
        (LayoutChoice::Custom, vec![Position::South, Position::L1]),
        "the player's own layout is kept"
    );
    let mut again = opened(library_with_buttons(20)?, console.shell.settings());
    again.handle(0, Input::Marks(ButtonMarks::Nintendo));
    assert_eq!(again.layout_choice(0), LayoutChoice::Custom);
    Ok(())
}

#[test]
fn the_list_opens_on_what_the_button_does() -> Result<(), Box<dyn std::error::Error>> {
    let mut console = on_the_buttons_page()?;
    console.go_to(Action::Right, TO_SOUTH);
    let page = *console.screen();
    console.press(Action::Accept);
    assert_eq!(console.focused_choice(), Some(GameButton::B));
    assert_eq!(
        console.press(Action::Down),
        [Effect::Boundary(Some(Direction::Down))]
    );
    assert_eq!(
        console.press(Action::Accept),
        [],
        "what it does already changes nothing"
    );
    assert_eq!(*console.screen(), page);

    console.press(Action::Accept);
    console.press(Action::Up);
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(*console.screen(), page);
    assert_eq!(console.shell.layout_choice(0), LayoutChoice::Console);

    console.press(Action::Accept);
    let list = *console.screen();
    console.press(Action::Quick);
    assert!(matches!(console.screen(), Screen::QuickAccess { .. }));
    console.press(Action::Quick);
    assert_eq!(*console.screen(), list, "it stays under quick access");
    assert_eq!(console.press(Action::Guide), []);
    assert_on_home(&console);
    Ok(())
}

#[test]
fn y_gives_the_layout_of_the_console_back() -> Result<(), Box<dyn std::error::Error>> {
    let mut console = on_the_buttons_page()?;
    assert_eq!(console.press(Action::Action), [], "nothing to put back");
    console.go_to(Action::Left, 2);
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Action), [], "not under the list");
    console.press(Action::Accept);
    assert_eq!(console.shell.layout_choice(0), LayoutChoice::Custom);

    console.press(Action::Quick);
    assert_eq!(console.press(Action::Action), [], "nor under quick access");
    console.press(Action::Quick);
    assert_eq!(console.press(Action::Action), [Effect::StoreSettings]);
    assert_eq!(console.shell.layout_choice(0), LayoutChoice::Console);
    assert_eq!(console.places(), [Position::East, Position::South]);
    console.presses(Action::Up, 3);
    console.press(Action::Left);
    assert_eq!(
        console.places(),
        [Position::L1, Position::South],
        "the player's own layout is one of the choices still"
    );
    Ok(())
}

#[test]
fn another_controller_chooses_from_the_places_shown() -> Result<(), Box<dyn std::error::Error>> {
    let mut console = on_the_buttons_page()?;
    console.press(Action::Left);
    assert_eq!(console.places(), [Position::South, Position::East]);
    console.go_to(Action::Left, 2);
    console.press(Action::Accept);
    console.input(Input::Marks(ButtonMarks::PlayStation));
    assert_eq!(console.places(), [Position::South, Position::East]);
    console.press(Action::Accept);
    assert_eq!(console.places(), [Position::L1, Position::East]);
    Ok(())
}

#[test]
fn an_open_game_sees_its_own_layout_at_once() -> Result<(), Box<dyn std::error::Error>> {
    let mut console = on_the_buttons_page()?;
    console.presses(Action::Back, 2);
    console.suspend(0, UNIT);
    console.press(Action::Option);
    console.presses(Action::Down, 2);
    console.press(Action::Accept);
    console.go_to(Action::Right, 1);
    console.press(Action::Accept);
    console.press(Action::Accept);
    let seen = console.shell.game_buttons().ok_or("a game is open")?;
    for (marks, seen) in seen {
        let changed: Vec<_> = Position::ALL
            .into_iter()
            .zip(seen.0)
            .filter(|&(position, seen)| seen != Some(position))
            .collect();
        assert_eq!(
            changed,
            [(Position::East, None), (Position::R2, Some(Position::East))],
            "{marks:?}"
        );
    }
    Ok(())
}

#[test]
fn places_that_are_not_the_buttons_of_the_game_do_not_count()
-> Result<(), Box<dyn std::error::Error>> {
    let library = library_with_buttons(1)?;
    let game = library.get(0).ok_or("a game")?.id;
    let mut settings = attended();
    settings.game_layouts.insert(
        game,
        GameLayout {
            choice: LayoutChoice::Custom,
            custom: Some(toml::from_str("a = \"south\"")?),
        },
    );
    let shell = opened(library, settings);
    assert_eq!(shell.layout_choice(0), LayoutChoice::Console);
    Ok(())
}

#[test]
fn a_first_boot_left_alone_turns_the_screen_off_but_never_sleeps() -> TestResult {
    let shell = opened_at(Step::DateAndTime, library(20)?, attended());
    let mut console = Console::with(shell).with_panel().unattended();
    console.edit_date();
    assert_eq!(console.wait(60 * MINUTE_MS), []);
    assert_eq!(console.shell.editor(), None, "the edit is dropped");
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
    );
    Ok(())
}

impl Console {
    /// The sound of a press and its release.
    fn sound(&mut self, action: Action) -> Option<Sound> {
        self.input(Input::Pressed(action));
        let pressed = self.shell.sound();
        self.input(Input::Released(action));
        pressed.or(self.shell.sound())
    }

    fn hears(&mut self, sounds: &[(Action, Option<Sound>)]) {
        for (step, (action, sound)) in sounds.iter().enumerate() {
            assert_eq!(self.sound(*action), *sound, "step {step}, {action:?}");
        }
    }
}

#[test]
fn each_press_on_home_and_in_the_menus_has_its_sound() -> TestResult {
    let mut console = Console::new(3)?;
    console.input(Input::Volume(Some(Volume {
        percent: 95,
        muted: false,
    })));
    console.hears(&[
        (Action::Left, Some(Sound::Boundary)),
        (Action::Right, Some(Sound::Move)),
        (Action::Back, Some(Sound::Boundary)),
        (Action::Guide, Some(Sound::Back)),
        (Action::Guide, Some(Sound::Boundary)),
        (Action::Quick, Some(Sound::PanelOpen)),
        (Action::Right, Some(Sound::Move)),
        (Action::Accept, None),
        (Action::Down, Some(Sound::Move)),
        (Action::Down, Some(Sound::Move)),
        (Action::Accept, Some(Sound::PanelOpen)),
        (Action::Back, Some(Sound::Back)),
        (Action::Back, Some(Sound::PanelClose)),
        (Action::Quick, Some(Sound::PanelOpen)),
        (Action::Quick, Some(Sound::PanelClose)),
        (Action::Quick, Some(Sound::PanelOpen)),
        (Action::Guide, Some(Sound::PanelClose)),
        (Action::Right, Some(Sound::Move)),
        (Action::Right, Some(Sound::Move)),
        (Action::Right, Some(Sound::Move)),
        (Action::Accept, None),
    ]);
    Ok(())
}

#[test]
fn each_press_in_settings_has_its_sound() -> TestResult {
    let mut console = Console::new(3)?;
    console.input(Input::Volume(Some(heard(50))));
    console.hears(&[
        (Action::Down, Some(Sound::Move)),
        (Action::Right, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Left, Some(Sound::Boundary)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Right, Some(Sound::Move)),
        (Action::Accept, None),
        (Action::Left, Some(Sound::Move)),
        (Action::Back, Some(Sound::Back)),
        (Action::Down, Some(Sound::Move)),
        (Action::Right, Some(Sound::Move)),
        (Action::Down, Some(Sound::Move)),
        (Action::Left, Some(Sound::Move)),
        (Action::Back, Some(Sound::Back)),
    ]);
    Ok(())
}

#[test]
fn the_options_of_a_game_and_its_buttons_have_their_sounds()
-> Result<(), Box<dyn std::error::Error>> {
    let mut console = Console::new(0)?;
    console.shell.library = library_with_buttons(3)?;
    console.input(Input::Marks(ButtonMarks::Xbox));
    console.hears(&[
        (Action::Option, Some(Sound::PanelOpen)),
        (Action::Option, Some(Sound::PanelClose)),
        (Action::Option, Some(Sound::PanelOpen)),
        (Action::Down, Some(Sound::Move)),
        (Action::Down, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Right, Some(Sound::Move)),
        (Action::Down, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Left, Some(Sound::Boundary)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Action, Some(Sound::Accept)),
        (Action::Action, None),
        (Action::Back, Some(Sound::Back)),
        (Action::Back, Some(Sound::PanelClose)),
    ]);
    Ok(())
}

#[test]
fn text_entry_has_its_sounds() -> TestResult {
    let mut console = Console::new(3)?;
    console.ask_name();
    console.hears(&[
        (Action::Right, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Move)),
        (Action::Option, Some(Sound::Accept)),
    ]);
    console.ask_name();
    console.hears(&[
        (Action::Option, Some(Sound::Boundary)),
        (Action::Back, Some(Sound::Back)),
    ]);
    Ok(())
}

#[test]
fn the_first_boot_has_its_sounds() -> TestResult {
    first_boot(Step::DateAndTime)?.hears(&[(Action::Back, Some(Sound::Back))]);
    let mut console = first_boot(Step::DateAndTime)?;
    console.edit_date();
    console.hears(&[
        (Action::Up, Some(Sound::Move)),
        (Action::Right, Some(Sound::Move)),
        (Action::Back, Some(Sound::Back)),
    ]);
    console.hears(&[
        (Action::Up, Some(Sound::Move)),
        (Action::Down, Some(Sound::Move)),
        (Action::Left, Some(Sound::Boundary)),
    ]);
    console.focus_clock_row(ClockRow::TimeFormat);
    console.hears(&[
        (Action::Accept, None),
        (Action::Right, Some(Sound::Move)),
        (Action::Down, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Back, Some(Sound::Back)),
    ]);
    Ok(())
}

#[test]
fn the_installer_has_its_sounds() -> TestResult {
    let disks = [internal_disk("nvme0n1"), internal_disk("sda")];
    let mut console = installer(&disks)?;
    console.hears(&[
        (Action::Up, Some(Sound::Boundary)),
        (Action::Down, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Back, Some(Sound::Back)),
        (Action::Down, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Down, Some(Sound::Move)),
        (Action::Down, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Right, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Accept)),
        (Action::Accept, None),
    ]);
    console.input(Input::Installation(installation::Report::Failed));
    console.settle();
    console.hears(&[
        (Action::Down, Some(Sound::Move)),
        (Action::Back, Some(Sound::Back)),
    ]);
    Ok(())
}

#[test]
fn games_that_the_console_lacks_something_for_are_left_out_at_first() -> ImportResult {
    let games = found(&[Finding::new("One"), Finding::new("Two")])?;
    let mut console = Console::new(3)?;
    console.input(beyond());
    console.drives(&[1]);
    console.scanned(1, Some(&games));
    console.open_import();
    assert_eq!(console.step(), Some(ImportStep::Choose));
    assert!(!(0..2).any(|game| console.shell.import().is_included(game)));
    console.press(Action::Down);
    console.press(Action::Accept);
    assert!(console.shell.import().is_included(0), "the player may");
    Ok(())
}

#[test]
fn an_open_game_learns_when_the_console_works() -> ImportResult {
    let mut console = Console::new(20)?;
    let games = three_games()?;
    console.suspend(0, UNIT);
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&games));
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartImport, Effect::ConsoleBusy(true)]
    );
    let ended = Report::Finished(report_of(ImportEnd::Completed, 0)?);
    assert!(console.import(ended).contains(&Effect::ConsoleBusy(false)));
    Ok(())
}

#[test]
fn a_game_started_while_the_console_works_learns_it() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.leave_import();
    console.press(Action::Up);
    console.settle();
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StartGame { game: 0 }]
    );
    let started = console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    assert!(started.contains(&Effect::ConsoleBusy(true)), "{started:?}");
    Ok(())
}

#[test]
fn the_import_has_its_sounds() -> ImportResult {
    let games = found(&[Finding::new("One"), Finding::new("Two")])?;
    let mut console = Console::new(3)?;
    console.drives(&[1]);
    console.scanned(1, Some(&games));
    console.open_import();
    assert_eq!(console.step(), Some(ImportStep::Choose));
    console.hears(&[
        (Action::Down, Some(Sound::Move)),
        (Action::Accept, Some(Sound::Toggle)),
        (Action::Down, Some(Sound::Move)),
        (Action::Down, Some(Sound::Boundary)),
        (Action::Back, Some(Sound::Back)),
    ]);
    Ok(())
}

#[test]
fn a_press_that_acts_presses_the_focused_element() -> TestResult {
    let mut console = Console::new(3)?;
    let mut pressed = |action| {
        console.input(Input::Pressed(action));
        let pressed = console.shell.element_pressed();
        console.input(Input::Released(action));
        pressed
    };
    assert!(!pressed(Action::Left), "the edge");
    assert!(!pressed(Action::Right), "a move");
    assert!(pressed(Action::Accept), "a launch");
    assert_eq!(console.shell.launched_game(), Some(1));
    console.press(Action::Back);
    Ok(())
}

#[test]
fn interface_sounds_can_be_turned_off() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_settings();
    console.open_section(Section::Sound);
    console.focus_setting(SettingsRow::InterfaceSounds);
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::InterfaceSounds)
    );
    console.hears(&[
        (Action::Accept, None),
        (Action::Down, None),
        (Action::Back, None),
        (Action::Accept, None),
        (Action::Accept, Some(Sound::Toggle)),
    ]);
    Ok(())
}

#[test]
fn a_launch_has_its_sound_and_a_game_in_front_none() -> TestResult {
    let mut console = Console::new(3)?;
    assert_eq!(console.sound(Action::Accept), Some(Sound::Launch));
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    console.input(Input::GameMapped(UNIT.into()));
    console.input(Input::Foreground(Some(UNIT.into())));
    assert_eq!(*console.screen(), Screen::Playing);
    console.hears(&[
        (Action::Accept, None),
        (Action::Down, None),
        (Action::Quick, Some(Sound::PanelOpen)),
        (Action::Down, Some(Sound::Move)),
        (Action::Up, Some(Sound::Move)),
        (Action::Back, Some(Sound::PanelClose)),
    ]);
    assert_eq!(*console.screen(), Screen::Playing);
    console.input(Input::RequestRefused(PowerRequest::Sleep));
    assert_eq!(console.shell.notices().len(), 1);
    assert_eq!(console.shell.sound(), None, "a notice during play");
    Ok(())
}

#[test]
fn home_during_a_launch_is_silent_until_the_menu_opens_over_it() -> TestResult {
    let mut console = Console::new(3)?;
    console.press(Action::Accept);
    console.hears(&[
        (Action::Guide, None),
        (Action::Quick, Some(Sound::PanelOpen)),
        (Action::Back, Some(Sound::PanelClose)),
    ]);
    console.wait(SPINNER_AFTER_MS);
    assert_eq!(console.sound(Action::Back), Some(Sound::Back), "cancelled");
    Ok(())
}

#[test]
fn a_hold_of_home_sounds_when_the_menu_opens() -> TestResult {
    let mut console = Console::new(3)?;
    console.input(Input::Pressed(Action::Guide));
    assert_eq!(console.shell.sound(), None);
    console.wait(HOME_HOLD_MS);
    assert_eq!(console.shell.sound(), Some(Sound::PanelOpen));
    console.input(Input::Released(Action::Guide));
    assert_eq!(console.shell.sound(), None);
    Ok(())
}

#[test]
fn a_notice_sounds_when_it_appears_and_not_when_it_changes() -> TestResult {
    let mut console = Console::new(3)?;
    let refused = |request| Input::RequestRefused(request);
    console.input(refused(PowerRequest::Sleep));
    assert_eq!(console.shell.sound(), Some(Sound::Error));
    console.input(refused(PowerRequest::Restart));
    assert_eq!(console.shell.sound(), None, "it replaces the first");

    let mut console = handheld(3)?;
    console.connect_television();
    console.configured(1, &[TELEVISION], TELEVISION);
    assert_eq!(console.shell.sound(), Some(Sound::Notice));
    Ok(())
}

#[test]
fn sleep_and_wake_are_silent() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(Input::GoingToSleep);
    assert_eq!(console.shell.sound(), None);
    console.input(Input::Woke);
    assert_eq!(console.shell.sound(), None);
    assert_eq!(
        console.sound(Action::Accept),
        None,
        "the press that woke it"
    );
    Ok(())
}

#[test]
fn a_held_direction_ticks_at_most_every_50_ms_and_not_at_the_edge() -> TestResult {
    let mut console = Console::new(100)?;
    console.open_library();
    console.input(Input::Pressed(Action::Down));
    let mut ticks = vec![console.now];
    let mut last = console.shell.sound();
    while let Some(at) = console.shell.next_deadline_ms() {
        console.now = at;
        console.input(Input::Tick);
        last = console.shell.sound();
        if last.is_some() {
            assert_eq!(last, Some(Sound::Move));
            ticks.push(at);
        }
    }
    assert_eq!(last, None, "the edge, still held");
    assert!(ticks.len() > 5);
    assert!(ticks.windows(2).all(|pair| pair[1] - pair[0] >= 50));
    Ok(())
}

/// Settings, on a row of Language and region.
fn region_setting(row: SettingsRow) -> Result<Console, InvalidGameId> {
    let mut console = Console::new(1)?;
    console.open_settings();
    console.open_section(Section::Region);
    console.focus_setting(row);
    Ok(console)
}

#[test]
fn a_language_chosen_in_settings_applies_and_closes_its_page() -> TestResult {
    let mut console = region_setting(SettingsRow::Language)?;
    let on = |language| (Section::Region, Place::Language(language));
    console.press(Action::Accept);
    assert_eq!(console.place(), on(Language::default()));
    assert_eq!(
        console.press(Action::Right),
        [Effect::Boundary(Some(Direction::Right))]
    );
    console.press(Action::Down);
    assert_eq!(console.place(), on(french()));
    console.press(Action::Quick);
    console.press(Action::Back);
    assert_eq!(
        console.place(),
        on(Language::default()),
        "the current one has the focus again"
    );
    console.press(Action::Down);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::SetLanguage(french())]
    );
    assert_eq!(console.shell.language(), french());
    assert_eq!(console.place(), (Section::Region, Place::Rows));
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Language));

    console.press(Action::Accept);
    assert_eq!(console.place(), on(french()));
    assert_eq!(console.press(Action::Back), [], "B chooses nothing");
    assert_eq!(console.place(), (Section::Region, Place::Rows));
    Ok(())
}

#[test]
fn waking_keeps_the_focus_in_a_list_of_choices() -> TestResult {
    let mut console = region_setting(SettingsRow::Language)?;
    console.press(Action::Accept);
    console.press(Action::Down);
    let focused = (Section::Region, Place::Language(french()));
    assert_eq!(console.place(), focused);
    console.input(Input::GoingToSleep);
    console.input(Input::Woke);
    assert_eq!(console.place(), focused);
    Ok(())
}

#[test]
fn a_time_zone_is_chosen_from_settings() -> Result<(), Box<dyn std::error::Error>> {
    let zones = crate::clock::time_zones(Language::default())?;
    let mut console = region_setting(SettingsRow::TimeZone)?;
    console.input(Input::TimeZone("Europe/Paris".into()));
    assert_eq!(console.press(Action::Accept), [Effect::ReadTimeZones]);
    console.input(Input::TimeZones(zones.clone()));
    assert!(console.shell.zone_lists().is_some());
    console.press(Action::Accept);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::SetClock(ClockCommand::SetTimeZone(
            "Europe/Paris".into()
        ))]
    );
    assert!(console.shell.zone_lists().is_none());
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::TimeZone));

    console.press(Action::Back);
    console.input(Input::TimeZones(zones));
    assert!(
        console.shell.zone_lists().is_none(),
        "the row that asked for them lost the focus"
    );
    Ok(())
}

#[test]
fn the_date_and_the_time_are_edited_from_settings() -> TestResult {
    let mut console = region_setting(SettingsRow::DateAndTime)?;
    console.press(Action::Accept);
    let on = |edited| (Section::Region, Place::DateAndTime(edited));
    assert_eq!(console.place(), on(Edited::Date));
    console.press(Action::Down);
    let time = on(Edited::Time);
    assert_eq!(console.place(), time);
    assert_eq!(console.press(Action::Accept), [Effect::ReadClock]);
    console.input(NOON);
    console.press(Action::Up);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::SetClock(ClockCommand::SetTime(Time {
            hour: 13,
            minute: 0
        }))]
    );
    assert_eq!(console.place(), time);

    console.press(Action::Accept);
    console.input(NOON);
    console.press(Action::Back);
    assert!(console.shell.editor().is_none());
    assert_eq!(console.place(), time, "B ends the edition alone");

    console.press(Action::Accept);
    console.input(NOON);
    console.press(Action::Quick);
    assert!(console.shell.editor().is_none(), "a menu ends the edition");
    console.press(Action::Back);
    assert_eq!(console.place(), time);
    Ok(())
}

fn by_cable(link: WiredLink) -> Input {
    Input::Network(wireless::Event::State(Some(State {
        wifi: None,
        wired: Some(Wired {
            enabled: true,
            link,
        }),
    })))
}

#[test]
fn the_clock_follows_the_network_while_the_console_is_connected() -> NetworkResult {
    let mut console = Console::new(1)?;
    console.shell.preferences.look_for_updates = false;
    // It may still follow it, if the shell has restarted.
    assert_eq!(
        console.input(by_cable(WiredLink::Unplugged)),
        [Effect::FollowNetworkTime(false)]
    );
    assert_eq!(console.input(by_cable(WiredLink::Connecting)), []);
    assert_eq!(
        console.input(by_cable(WiredLink::Connected)),
        [Effect::FollowNetworkTime(true)]
    );
    assert_eq!(console.input(by_cable(WiredLink::Connected)), []);
    assert_eq!(
        console.input(by_cable(WiredLink::Unplugged)),
        [Effect::FollowNetworkTime(false)]
    );
    // Each network may give the time that the one before did not.
    let home = secured("Home")?;
    let in_range = wifi(std::slice::from_ref(&home));
    let effects = console.is_joined(in_range.clone(), &home);
    assert!(
        effects.contains(&Effect::FollowNetworkTime(true)),
        "{effects:?}"
    );
    let away = secured("Away")?;
    let effects = console.is_joined(in_range, &away);
    assert!(
        effects.contains(&Effect::FollowNetworkTime(true)),
        "{effects:?}"
    );
    Ok(())
}

#[test]
fn the_player_sets_the_clock_only_while_the_network_does_not() -> TestResult {
    let mut console = first_boot(Step::DateAndTime)?;
    console.input(by_cable(WiredLink::Connected));
    console.edit_date();
    console.input(Input::NetworkTime(true));
    assert_eq!(console.shell.editor(), None, "the edited value is dropped");
    assert_eq!(console.press(Action::Accept), []);
    assert!(
        console.shell.notices().is_empty(),
        "that A was meant to keep the value"
    );
    console.wait(GRACE_MS);

    for row in [ClockRow::Date, ClockRow::Time] {
        console.focus_clock_row(row);
        let effects = console.press(Action::Accept);
        assert!(!effects.contains(&Effect::ReadClock), "{effects:?}");
        let last = console.shell.notices().last().map(|notice| &notice.kind);
        assert_eq!(last, Some(&NoticeKind::NetworkSetsClock));
    }
    console.input(NOON);
    assert_eq!(console.shell.editor(), None);

    console.input(by_cable(WiredLink::Unplugged));
    console.wait(GRACE_MS);
    console.press(Action::Up);
    console.edit_date();
    Ok(())
}

#[test]
fn the_time_format_changes_from_settings() -> TestResult {
    let mut console = region_setting(SettingsRow::TimeFormat)?;
    let of_language = Language::default().hour_cycle();
    assert_eq!(console.press(Action::Right), [Effect::StoreSettings]);
    assert_ne!(console.shell.hour_cycle(), of_language);
    assert_eq!(console.press(Action::Left), [Effect::StoreSettings]);
    assert_eq!(console.shell.hour_cycle(), of_language);
    Ok(())
}

#[test]
fn a_level_key_has_its_sound_outside_a_game() -> TestResult {
    let mut console = console_at(heard(95))?;
    for (key, sound) in [
        (VOLUME_UP, Some(Sound::Move)),
        (VOLUME_UP, Some(Sound::Boundary)),
        (LevelKey::Mute, None),
        (VOLUME_DOWN, None),
        (LevelKey::Mute, Some(Sound::Move)),
    ] {
        let effects = console.input(Input::LevelKey { key, pressed: true });
        assert_eq!(console.shell.sound(), sound, "{key:?}");
        console.answer(&effects);
        console.release_level_key(key);
    }
    console.play(0, UNIT);
    console.input(Input::LevelKey {
        key: VOLUME_DOWN,
        pressed: true,
    });
    assert_eq!(console.shell.level_indicator(), Some(Level::Volume));
    assert_eq!(console.shell.sound(), None);
    Ok(())
}

#[test]
fn a_volume_key_and_a_direction_that_repeat_together_make_one_sound() -> TestResult {
    let mut console = console_at(heard(50))?;
    console.input(Input::Pressed(Action::Right));
    console.input(Input::LevelKey {
        key: VOLUME_UP,
        pressed: true,
    });
    console.wait(REPEAT_DELAY_MS);
    assert_eq!(console.shell.home().recent_focus, 2);
    assert_eq!(console.shell.sound(), Some(Sound::Move));
    Ok(())
}

#[test]
fn the_date_opens_with_a_sound() -> TestResult {
    let mut console = region_setting(SettingsRow::DateAndTime)?;
    console.press(Action::Accept);
    assert_eq!(
        console.shell.settings_screen().place(),
        Place::DateAndTime(Edited::Date)
    );
    assert_eq!(console.sound(Action::Accept), Some(Sound::Accept));
    Ok(())
}

#[test]
fn a_refused_press_has_only_the_sound_of_its_notice() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.leave_import();
    console.open_factory_reset();
    console.erase_everything();
    assert_eq!(console.kinds(), [NoticeKind::WaitForImport]);
    console.input(Input::Pressed(Action::Accept));
    assert_eq!(console.shell.sound(), None, "the notice shows already");
    assert!(!console.shell.element_pressed());
    Ok(())
}

#[test]
fn the_restart_of_an_update_is_refused_while_an_import_copies() -> ImportResult {
    let mut console = Console::new(3)?;
    console.copy(&three_games()?);
    console.leave_import();
    console.update_ready();
    console.open_update();
    assert_eq!(console.update_step(), Some(UpdateStep::Ready));
    console.press(Action::Accept);
    assert!(console.kinds().contains(&NoticeKind::WaitForImport));
    console.input(Input::Pressed(Action::Accept));
    assert_eq!(console.shell.sound(), None, "the notice shows already");
    assert!(!console.shell.element_pressed());
    Ok(())
}

#[test]
fn an_update_that_stops_on_its_stage_sounds_as_an_error() -> TestResult {
    let mut console = Console::new(3)?;
    console.apply_update();
    console.update(updates::Report::Stopped(Failure::Damaged));
    assert_eq!(console.update_step(), Some(UpdateStep::Stopped));
    assert_eq!(console.shell.sound(), Some(Sound::Error));
    Ok(())
}

#[test]
fn a_held_direction_stops_when_the_stage_of_the_update_opens() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_update();
    console.offer_update(1);
    console.input(Input::Pressed(Action::Down));
    console.press(Action::Back);
    console.press(Action::Accept);
    let opened = console.place();
    console.wait(2000);
    assert_eq!(console.place(), opened);
    Ok(())
}

#[test]
fn home_sounds_when_it_leaves_text_entry_or_the_power_menu() -> TestResult {
    let mut console = Console::new(3)?;
    console.ask_name();
    assert_eq!(console.sound(Action::Guide), Some(Sound::Back));
    console.press(Action::Accept);
    console.shell.open_power_menu();
    assert_eq!(console.sound(Action::Guide), Some(Sound::Back));
    Ok(())
}

/// A gamepad that nobody paired yet.
const GAMEPAD: &str = "gamepad";
const OTHER_GAMEPAD: &str = "other gamepad";

fn gamepad(name: &str) -> bluetooth::Device {
    bluetooth::Device {
        id: DeviceId(name.into()),
        name: name.into(),
        address: format!("address of {name}"),
        kind: bluetooth::Kind::Gamepad,
        connected: false,
        trusted: false,
    }
}

fn bluetooth_command(command: bluetooth::Command) -> Effect {
    Effect::Bluetooth(command)
}

fn keep(name: &str) -> Effect {
    bluetooth_command(bluetooth::Command::Keep(DeviceId(name.into())))
}

fn release(name: &str) -> Effect {
    bluetooth_command(bluetooth::Command::Release(DeviceId(name.into())))
}

const LISTEN: Effect = Effect::Bluetooth(bluetooth::Command::StartAutomaticPairing);
const STOP_LISTENING: Effect = Effect::Bluetooth(bluetooth::Command::StopAutomaticPairing);

impl Console {
    /// A console whose home screen has just shown, with nothing to drive it.
    fn starting(len: usize) -> Result<Self, InvalidGameId> {
        let mut shell = Shell::new(attended());
        shell.handle(0, opening(library(len)?));
        shell.handle(0, Input::ScreenReady);
        Ok(Self::with(shell))
    }

    /// A console on its home screen, past the time controllers have to come
    /// back, with none.
    fn without_controller(len: usize) -> Result<Self, InvalidGameId> {
        let mut console = Self::new(len)?;
        console.input(Input::Bluetooth(bluetooth::Event::Adapter(
            bluetooth::Adapter::On,
        )));
        assert_eq!(console.unplug_keyboard(), [LISTEN, Effect::MapNoController]);
        Ok(console)
    }

    /// Only controllers drive the console from now on.
    fn unplug_keyboard(&mut self) -> Vec<Effect> {
        self.input(Input::Keyboard(KeyboardEvent::Removed { id: 0 }))
    }

    /// The controller `id` connects as player 1: over Bluetooth when it is
    /// one of the gamepads.
    fn connect(&mut self, id: u32, gamepad: Option<&str>) -> Vec<Effect> {
        self.controller(ControllerEvent::Connected { id });
        self.controller(ControllerEvent::Player { id, number: 1 });
        if let Some(name) = gamepad {
            self.controller(ControllerEvent::Connection {
                id,
                connection: Connection::Bluetooth,
            });
            self.controller(ControllerEvent::Address {
                id,
                address: format!("address of {name}"),
            });
        }
        self.input(Input::Controller(ControllerEvent::Done))
    }

    fn disconnect(&mut self, id: u32) -> Vec<Effect> {
        self.controller(ControllerEvent::Removed { id });
        self.input(Input::Controller(ControllerEvent::Done))
    }

    fn bluetooth(&mut self, event: bluetooth::Event) -> Vec<Effect> {
        self.input(Input::Bluetooth(event))
    }

    fn starts_pairing(&mut self, name: &str) -> Vec<Effect> {
        self.bluetooth(bluetooth::Event::Found(vec![gamepad(name)]));
        self.bluetooth(bluetooth::Event::PairingStarted(DeviceId(name.into())))
    }

    /// The pairing of the gamepad `name`, one of `paired`, succeeds.
    fn is_paired(&mut self, name: &str, paired: &[&str]) -> Vec<Effect> {
        let paired = paired.iter().map(|name| gamepad(name)).collect();
        self.bluetooth(bluetooth::Event::Paired(paired));
        self.bluetooth(bluetooth::Event::PairingEnded {
            device: DeviceId(name.into()),
            result: Ok(()),
        })
    }

    fn prompt(&self) -> Option<Prompt> {
        self.shell.no_controller()
    }

    fn notice_kinds(&self) -> Vec<(&NoticeKind, Subject)> {
        let notices = self.shell.notices().iter();
        notices
            .map(|notice| (&notice.kind, notice.subject))
            .collect()
    }
}

#[test]
fn a_console_without_a_controller_says_so_after_a_grace() -> TestResult {
    let mut console = Console::with(Shell::new(attended()));
    console.input(opening(library(3)?));
    assert_eq!(console.wait(60_000), [], "nothing has shown yet");
    console.input(Input::ScreenReady);
    assert_eq!(console.wait(GRACE_MS - 1), []);
    assert_eq!(console.prompt(), None);
    assert_eq!(console.wait(1), [LISTEN, Effect::MapNoController]);
    assert_eq!(console.prompt(), Some(Prompt::Cable), "no adapter");

    console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::Off));
    assert_eq!(console.prompt(), Some(Prompt::Searching));
    console.bluetooth(bluetooth::Event::SearchFailed(bluetooth::Failure::Blocked));
    assert_eq!(console.prompt(), Some(Prompt::Cable));
    console.bluetooth(bluetooth::Event::SearchRecovered);
    assert_eq!(console.prompt(), Some(Prompt::Searching));

    assert_eq!(
        console.connect(1, None),
        [
            STOP_LISTENING,
            Effect::UnmapNoController,
            Effect::MapNotices
        ]
    );
    assert_eq!(console.prompt(), None);
    assert_eq!(
        console.notice_kinds(),
        [(&NoticeKind::ControllerConnected, Subject::Controller(1))]
    );
    Ok(())
}

#[test]
fn controllers_that_come_back_in_time_show_nothing() -> TestResult {
    let mut console = Console::starting(3)?;
    console.wait(GRACE_MS / 2);
    assert_eq!(console.connect(1, None), []);
    assert_eq!(console.wait(GRACE_MS), []);

    console.input(Input::GoingToSleep);
    console.disconnect(1);
    console.input(Input::Woke);
    console.wait(GRACE_MS / 2);
    assert_eq!(console.connect(2, None), []);
    assert_eq!(console.wait(GRACE_MS), []);
    assert_eq!((console.prompt(), console.shell.notices()), (None, &[][..]));

    console.connect(3, None);
    console.disconnect(3);
    assert_eq!(
        console.notice_kinds(),
        [(&NoticeKind::ControllerDisconnected, Subject::Controller(1))]
    );
    Ok(())
}

#[test]
fn a_game_goes_on_while_the_controllers_come_back_by_themselves() -> TestResult {
    let mut console = Console::starting(20)?;
    console.connect(1, None);
    console.wait(GRACE_MS);
    console.play(0, UNIT);
    console.input(Input::ControllersInterrupted);
    assert_eq!(console.disconnect(1), []);
    console.wait(INTERRUPTED_GRACE_MS - 1);
    assert_eq!(*console.screen(), Screen::Playing);
    assert_eq!(console.connect(2, None), []);
    console.wait(INTERRUPTED_GRACE_MS);
    assert_eq!(*console.screen(), Screen::Playing);
    assert_eq!((console.prompt(), console.shell.notices()), (None, &[][..]));

    // One that does not come back is missed in the end.
    console.input(Input::ControllersInterrupted);
    console.disconnect(2);
    console.wait(INTERRUPTED_GRACE_MS);
    assert!(console.prompt().is_some());

    // Nothing was left to come back: the pairing goes on.
    assert_eq!(console.input(Input::ControllersInterrupted), []);
    assert!(console.prompt().is_some());
    Ok(())
}

#[test]
fn the_end_of_the_last_controller_ends_an_edit() -> TestResult {
    let mut console = first_boot(Step::DateAndTime)?;
    console.unplug_keyboard();
    console.edit_date();
    console.disconnect(1);
    assert!(console.shell.editor().is_some());
    console.disconnect(2);
    assert!(console.prompt().is_some());
    assert_eq!(console.shell.editor(), None);
    assert_eq!(console.input(NOON), []);
    assert_eq!(console.shell.editor(), None);
    console.connect(3, None);
    assert_eq!(console.clock_row(), Some(ClockRow::Date));
    Ok(())
}

#[test]
fn a_keyboard_drives_the_console_alone() -> TestResult {
    let mut console = Console::without_controller(3)?;
    assert_eq!(
        console.input(Input::Keyboard(KEYBOARD)),
        [STOP_LISTENING, Effect::UnmapNoController]
    );
    assert_eq!(console.unplug_keyboard(), [LISTEN, Effect::MapNoController]);
    Ok(())
}

#[test]
fn a_gamepad_found_drives_the_console_from_its_first_press() -> TestResult {
    let mut console = Console::without_controller(3)?;
    assert_eq!(console.starts_pairing(GAMEPAD), []);
    let connecting = Prompt::Connecting(GAMEPAD.into());
    assert_eq!(console.prompt(), Some(connecting.clone()));
    assert_eq!(console.is_paired(GAMEPAD, &[GAMEPAD]), []);
    assert_eq!(console.prompt(), Some(connecting));

    // It may bring a keyboard, which proves nothing.
    let keyboard = KeyboardEvent::Connected {
        id: 0,
        connection: Connection::Bluetooth,
        address: Some(gamepad(GAMEPAD).address),
    };
    assert_eq!(console.input(Input::Keyboard(keyboard)), []);
    assert_eq!(console.connect(1, Some(GAMEPAD)), []);
    assert_eq!(console.prompt(), Some(Prompt::Press(Some(GAMEPAD.into()))));
    assert_eq!(console.shell.notices(), []);

    let focus = console.shell.home().recent_focus;
    console.controller(ControllerEvent::Active { id: 1 });
    assert_eq!(
        console.press(Action::Right),
        [
            keep(GAMEPAD),
            STOP_LISTENING,
            Effect::UnmapNoController,
            Effect::MapNotices
        ]
    );
    assert_eq!(console.shell.home().recent_focus, focus, "swallowed");
    assert_eq!(
        console.notice_kinds(),
        [(&NoticeKind::ControllerConnected, Subject::Controller(1))]
    );
    console.press(Action::Right);
    assert_eq!(console.shell.home().recent_focus, focus + 1);
    Ok(())
}

#[test]
fn a_gamepad_may_be_connected_before_its_pairing_ends() -> TestResult {
    let mut console = Console::without_controller(3)?;
    console.starts_pairing(GAMEPAD);
    console.connect(1, Some("another address"));
    assert_eq!(
        console.prompt(),
        Some(Prompt::Connecting(GAMEPAD.into())),
        "it does not count before its press"
    );
    let mut revealed = gamepad(GAMEPAD);
    revealed.address = "address of another address".into();
    console.bluetooth(bluetooth::Event::Paired(vec![revealed]));
    console.bluetooth(bluetooth::Event::PairingEnded {
        device: DeviceId(GAMEPAD.into()),
        result: Ok(()),
    });
    assert_eq!(console.prompt(), Some(Prompt::Press(Some(GAMEPAD.into()))));
    Ok(())
}

#[test]
fn the_gamepads_nobody_presses_lose_their_pairing() -> TestResult {
    let mut console = Console::without_controller(3)?;
    let both = [GAMEPAD, OTHER_GAMEPAD];
    console.starts_pairing(GAMEPAD);
    console.is_paired(GAMEPAD, &[GAMEPAD]);
    console.connect(1, Some(GAMEPAD));
    console.starts_pairing(OTHER_GAMEPAD);
    assert_eq!(
        console.prompt(),
        Some(Prompt::Press(Some(GAMEPAD.into()))),
        "the first still waits"
    );
    console.is_paired(OTHER_GAMEPAD, &both);
    console.connect(2, Some(OTHER_GAMEPAD));
    assert_eq!(console.prompt(), Some(Prompt::Press(None)));

    console.controller(ControllerEvent::Active { id: 2 });
    assert_eq!(
        console.press(Action::Accept),
        [
            keep(OTHER_GAMEPAD),
            release(GAMEPAD),
            STOP_LISTENING,
            Effect::UnmapNoController,
            Effect::MapNotices
        ]
    );
    // Until it leaves, without a word, the other does nothing.
    assert!(console.shell.ignores_controller(1));
    assert!(!console.shell.ignores_controller(2));
    console.wait(INFO_MS);
    console.disconnect(1);
    assert_eq!(console.shell.notices(), []);
    Ok(())
}

#[test]
fn a_gamepad_that_nobody_presses_is_forgotten_and_the_search_goes_on() -> TestResult {
    let mut console = Console::without_controller(3)?;
    console.starts_pairing(GAMEPAD);
    console.is_paired(GAMEPAD, &[GAMEPAD]);
    console.connect(1, Some(GAMEPAD));
    assert_eq!(console.wait(PRESS_MS), [release(GAMEPAD)]);
    assert_eq!(console.prompt(), Some(Prompt::Searching));
    console.controller(ControllerEvent::Active { id: 1 });
    assert_eq!(console.press(Action::Accept), [], "it is too late");
    // The pairing goes before the controller does.
    assert_eq!(console.bluetooth(bluetooth::Event::Paired(vec![])), []);
    assert_eq!(console.input(Input::Controller(ControllerEvent::Done)), []);
    assert_eq!(console.disconnect(1), []);
    assert_eq!(console.prompt(), Some(Prompt::Searching));
    Ok(())
}

#[test]
fn a_gamepad_that_fails_leaves_the_search_going_on() -> TestResult {
    let mut console = Console::without_controller(3)?;
    console.starts_pairing(GAMEPAD);
    console.bluetooth(bluetooth::Event::PairingEnded {
        device: DeviceId(GAMEPAD.into()),
        result: Err(bluetooth::Failure::Refused),
    });
    let failed = Some(Prompt::Failed(GAMEPAD.into()));
    assert_eq!(console.prompt(), failed);
    assert_eq!(console.wait(FAILED_MS), []);
    assert_eq!(console.prompt(), Some(Prompt::Searching));

    // Paired, but never a controller.
    console.starts_pairing(GAMEPAD);
    console.is_paired(GAMEPAD, &[GAMEPAD]);
    assert_eq!(console.wait(CONNECT_MS), [release(GAMEPAD)]);
    assert_eq!(console.prompt(), failed);
    Ok(())
}

#[test]
fn a_controller_that_connects_ends_the_pairing_under_way() -> TestResult {
    let mut console = Console::without_controller(3)?;
    console.starts_pairing(GAMEPAD);
    assert_eq!(
        console.connect(1, None),
        [
            STOP_LISTENING,
            release(GAMEPAD),
            Effect::UnmapNoController,
            Effect::MapNotices
        ]
    );
    assert_eq!(
        console.starts_pairing(OTHER_GAMEPAD),
        [release(OTHER_GAMEPAD)],
        "it began before the search stopped"
    );
    Ok(())
}

#[test]
fn a_controller_paired_before_counts_at_once() -> TestResult {
    let mut console = Console::without_controller(3)?;
    console.starts_pairing(GAMEPAD);
    let mut known = gamepad(OTHER_GAMEPAD);
    known.trusted = true;
    console.bluetooth(bluetooth::Event::Paired(vec![gamepad(GAMEPAD), known]));
    assert_eq!(
        console.connect(1, Some(OTHER_GAMEPAD)),
        [
            STOP_LISTENING,
            release(GAMEPAD),
            Effect::UnmapNoController,
            Effect::MapNotices
        ]
    );
    Ok(())
}

#[test]
fn a_controller_that_bluez_names_late_counts_then() -> TestResult {
    let mut console = Console::without_controller(3)?;
    console.starts_pairing(GAMEPAD);
    assert_eq!(console.connect(1, Some(OTHER_GAMEPAD)), []);
    let mut known = gamepad(OTHER_GAMEPAD);
    known.trusted = true;
    assert_eq!(
        console.bluetooth(bluetooth::Event::Paired(vec![known])),
        [
            STOP_LISTENING,
            release(GAMEPAD),
            Effect::UnmapNoController,
            Effect::MapNotices
        ]
    );
    Ok(())
}

#[test]
fn a_game_pauses_until_a_controller_drives_the_console() -> TestResult {
    for menu_open in [false, true] {
        let mut console = Console::starting(20)?;
        console.connect(1, None);
        console.wait(GRACE_MS);
        console.play(0, UNIT);
        if menu_open {
            console.press(Action::Quick);
        }
        let screen = *console.screen();
        let effects = console.disconnect(1);
        let paused: Vec<_> = effects
            .iter()
            .filter(|effect| matches!(effect, Effect::PauseGame | Effect::ResumeGame))
            .collect();
        assert_eq!(paused, [&Effect::PauseGame]);
        assert!(effects.contains(&Effect::MapNoController));
        assert_eq!(console.press(Action::Back), [], "nobody can press");
        console.wait(MINUTE_MS);

        let effects = console.connect(2, None);
        assert!(effects.contains(&Effect::UnmapNoController));
        assert!(effects.contains(&Effect::ResumeGame));
        assert_eq!(*console.screen(), screen);
    }
    Ok(())
}

#[test]
fn a_console_left_without_a_controller_over_a_game_sleeps_until_one_connects() -> TestResult {
    let mut console = left_alone()?;
    console.connect(1, None);
    console.unplug_keyboard();
    console.play(0, UNIT);
    console.disconnect(1);
    console.lights();
    console.wait(5 * MINUTE_MS);
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
    );
    assert_eq!(*console.screen(), Screen::Playing);

    console.connect(1, None);
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    assert!(console.prompt().is_none());
    Ok(())
}

#[test]
fn a_controller_or_a_keyboard_that_connects_lights_the_screen() -> ImportResult {
    let connect: [fn(&mut Console) -> Vec<Effect>; 2] = [
        |console| console.connect(1, None),
        |console| console.input(Input::Keyboard(KEYBOARD)),
    ];
    for connect in connect {
        for critical in [false, true] {
            let mut console = left_alone()?;
            if critical {
                console.copy(&three_games()?);
                console.input(battery(5, Charge::Discharging, Warning::Critical));
            }
            console.unplug_keyboard();
            console.wait(3 * MINUTE_MS);
            assert_eq!(
                console.lights(),
                [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
            );
            connect(&mut console);
            assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
            assert_eq!(console.shell.critical_dialog_in_front(), critical);
        }
    }
    Ok(())
}

#[test]
fn what_comes_back_by_itself_leaves_the_screen_off() -> TestResult {
    let mut console = left_alone()?;
    console.connect(1, None);
    console.wait(3 * MINUTE_MS);
    console.lights();
    console.input(Input::ControllersInterrupted);
    console.disconnect(1);
    console.unplug_keyboard();
    console.wait(GRACE_MS);
    console.connect(1, None);
    console.input(Input::Keyboard(KEYBOARD));
    assert_eq!(console.lights(), []);
    Ok(())
}

#[test]
fn a_game_that_comes_to_the_front_without_a_controller_is_paused() -> TestResult {
    let mut console = Console::starting(20)?;
    console.connect(1, None);
    console.wait(GRACE_MS);
    console.press(Action::Accept);
    console.disconnect(1);
    assert!(console.prompt().is_some());
    console.input(Input::GameStarted {
        instance: UNIT.into(),
    });
    let effects = console.input(Input::GameMapped(UNIT.into()));
    assert_eq!(*console.screen(), Screen::Playing);
    assert!(effects.contains(&Effect::PauseGame));
    console.input(Input::Foreground(Some(UNIT.into())));

    // Sleep, under the layer, has nothing more to pause.
    let effects = console.input(Input::GoingToSleep);
    assert!(!effects.contains(&Effect::PauseGame));
    // It goes on for a controller, not for the wake alone.
    assert!(!console.input(Input::Woke).contains(&Effect::ResumeGame));
    assert!(console.connect(2, None).contains(&Effect::ResumeGame));
    assert_eq!(*console.screen(), Screen::Playing);
    Ok(())
}

#[test]
fn controllers_that_turn_themselves_off_do_not_light_the_screen() -> TestResult {
    let mut console = left_alone()?;
    console.connect(1, None);
    console.unplug_keyboard();
    console.wait(3 * MINUTE_MS);
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
    );
    assert_eq!(console.disconnect(1), [LISTEN, Effect::MapNotices]);
    assert_eq!(console.prompt(), None);

    assert_eq!(console.starts_pairing(GAMEPAD), [Effect::MapNoController]);
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    assert_eq!(console.prompt(), Some(Prompt::Connecting(GAMEPAD.into())));

    // It fails, and is tried again and again.
    console.bluetooth(bluetooth::Event::PairingEnded {
        device: DeviceId(GAMEPAD.into()),
        result: Err(bluetooth::Failure::Refused),
    });
    console.wait(3 * MINUTE_MS);
    console.lights();
    assert_eq!(console.starts_pairing(GAMEPAD), []);
    assert_eq!(console.lights(), []);
    Ok(())
}

#[test]
fn the_power_key_opens_no_menu_that_nobody_can_use() -> TestResult {
    let mut console = Console::without_controller(3)?;
    let power_key = |console: &mut Console| {
        console.input(Input::PowerKey { pressed: true });
        console.input(Input::PowerKey { pressed: false })
    };
    assert_eq!(
        power_key(&mut console),
        [Effect::Request(PowerRequest::Sleep)]
    );
    console.input(Input::SleepAvailable(false));
    assert_eq!(power_key(&mut console), []);
    assert_eq!(console.shell.power_menu(), None);
    Ok(())
}

fn internal_disk(name: &str) -> Disk {
    Disk {
        name: name.into(),
        model: None,
        size: 512_000_000_000,
        drive: String::new(),
    }
}

/// A console that started from the installation medium, where an earlier shell
/// left what `found` says.
fn started_from_medium(found: installation::Found) -> Result<Console, InvalidGameId> {
    let mut shell = Shell::new(attended());
    shell.handle(0, Input::Installer(found));
    Ok(Console::with(ready(shell, library(0)?, players(1))))
}

/// An installer that shows the choice among `disks`.
fn installer(disks: &[Disk]) -> Result<Console, InvalidGameId> {
    let mut console = started_from_medium(installation::Found::Nothing)?;
    console.input(Input::Disks(disks.to_vec()));
    let effects = console.press(Action::Accept);
    assert!(matches!(
        effects[..],
        [
            Effect::SetLanguage(_),
            Effect::RecordFirstBoot(Step::Language)
        ]
    ));
    Ok(console)
}

#[test]
fn the_installation_starts_once_confirmed() -> TestResult {
    let disk = internal_disk("nvme0n1");
    let mut console = installer(std::slice::from_ref(&disk))?;
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Accept), [], "on Cancel");
    console.press(Action::Accept);
    console.press(Action::Right);
    let install = [Effect::Install(disk)];
    assert_eq!(console.press(Action::Accept), install);

    console.input(Input::PowerKey { pressed: true });
    console.input(Input::PowerKey { pressed: false });
    assert_eq!(console.kinds(), [NoticeKind::WaitForInstallation]);
    assert_eq!(console.shell.power_menu(), None);

    console.input(Input::Installation(installation::Report::Failed));
    console.settle();
    assert_eq!(console.press(Action::Accept), install, "tried again");
    console.input(Input::Installation(installation::Report::Installed));
    console.settle();
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Request(PowerRequest::PowerOff)]
    );
    Ok(())
}

#[test]
fn an_installation_waits_for_the_charger_below_50_percent() -> TestResult {
    let disk = internal_disk("nvme0n1");
    let mut console = installer(std::slice::from_ref(&disk))?;
    let asks = Screen::Installer {
        dialog: Some(Dialog::new(Confirm::Install)),
    };
    console.input(battery(49, Charge::Discharging, Warning::None));
    console.settle();
    assert_eq!(console.press(Action::Accept), [Effect::MapNotices]);
    assert_eq!(*console.screen(), Screen::INSTALLER);
    assert_eq!(console.kinds(), [NoticeKind::ConnectToInstall]);

    console.input(battery(50, Charge::Discharging, Warning::None));
    console.settle();
    console.press(Action::Accept);
    assert_eq!(*console.screen(), asks);
    console.input(battery(49, Charge::Discharging, Warning::None));
    console.settle();
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [], "it ran down meanwhile");
    assert_eq!(*console.screen(), Screen::INSTALLER);

    console.input(battery(49, Charge::Charging, Warning::None));
    console.settle();
    console.press(Action::Accept);
    console.press(Action::Right);
    let install = [Effect::Install(disk)];
    assert_eq!(console.press(Action::Accept), install);
    console.input(Input::Installation(installation::Report::Failed));
    console.input(battery(49, Charge::Discharging, Warning::None));
    console.settle();
    assert_eq!(console.press(Action::Accept), [], "tried again");
    let step = console.shell.installer().map(Installer::step);
    assert_eq!(step, Some(installer::Step::Failed));
    console.input(battery(49, Charge::Full, Warning::None));
    console.settle();
    assert_eq!(console.press(Action::Accept), install);
    Ok(())
}

#[test]
fn a_shell_that_starts_again_finds_the_installation() -> TestResult {
    let mut console = started_from_medium(installation::Found::UnderWay("nvme0n1".into()))?;
    console.input(Input::Disks(vec![internal_disk("nvme0n1")]));
    assert_eq!(console.press(Action::Accept), []);
    let step = console.shell.installer().map(Installer::step);
    assert_eq!(step, Some(installer::Step::Installing { percent: 0 }));
    console.input(Input::PowerKey { pressed: true });
    console.input(Input::PowerKey { pressed: false });
    assert_eq!(console.kinds(), [NoticeKind::WaitForInstallation]);
    assert_eq!(console.shell.power_menu(), None);

    // It does not know which disk the player had chosen.
    console.input(Input::Installation(installation::Report::Failed));
    console.settle();
    assert_eq!(console.press(Action::Accept), []);
    let step = console.shell.installer().map(Installer::step);
    assert_eq!(step, Some(installer::Step::Disk));

    let console = started_from_medium(installation::Found::Installed)?;
    let step = console.shell.installer().map(Installer::step);
    assert_eq!(step, Some(installer::Step::Done));
    Ok(())
}

#[test]
fn a_failure_never_erases_a_disk_that_took_the_place_of_the_one_confirmed() -> TestResult {
    let disk = internal_disk("sda");
    let mut console = installer(std::slice::from_ref(&disk))?;
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::Install(disk)]);
    console.input(Input::Installation(installation::Report::Failed));
    let other = Disk {
        size: 256_000_000_000,
        ..internal_disk("sda")
    };
    console.input(Input::Disks(vec![other.clone()]));
    console.settle();
    assert_eq!(console.press(Action::Accept), []);
    let installer = console.shell.installer();
    assert_eq!(installer.map(Installer::step), Some(installer::Step::Disk));
    assert_eq!(installer.and_then(Installer::chosen), Some(&other));
    Ok(())
}

#[test]
fn a_press_does_not_choose_a_disk_that_just_took_the_place_of_another() -> TestResult {
    let (first, second) = (internal_disk("nvme0n1"), internal_disk("nvme1n1"));
    let third = internal_disk("sda");
    let mut console = installer(&[first.clone(), second, third.clone()])?;
    console.press(Action::Down);
    console.input(Input::Disks(vec![first.clone(), third]));
    console.press(Action::Accept);
    let chosen = console.shell.installer().and_then(Installer::chosen);
    assert_eq!(chosen, Some(&first));
    Ok(())
}

#[test]
fn the_dialog_closes_when_its_disk_goes() -> TestResult {
    let (removable, internal) = (internal_disk("mmcblk0"), internal_disk("nvme0n1"));
    let mut console = installer(&[removable, internal.clone()])?;
    console.press(Action::Down);
    console.press(Action::Down);
    console.press(Action::Accept);
    let asks = Screen::Installer {
        dialog: Some(Dialog::new(Confirm::Install)),
    };
    assert_eq!(*console.screen(), asks);
    console.input(Input::Disks(vec![internal]));
    assert_eq!(*console.screen(), Screen::INSTALLER);
    assert_eq!(console.press(Action::Accept), [], "the disk just changed");
    assert_eq!(*console.screen(), Screen::INSTALLER);
    Ok(())
}

#[test]
fn the_installer_never_sleeps() -> TestResult {
    let mut console = installer(&[])?;
    console.input(Input::SleepAvailable(true));
    console.input(Input::PowerKey { pressed: true });
    console.input(Input::PowerKey { pressed: false });
    assert_eq!(
        console.shell.power_rows(),
        [PowerRequest::Restart, PowerRequest::PowerOff]
    );
    Ok(())
}

fn battery(percent: u8, charge: Charge, warning: Warning) -> Input {
    Input::Battery(Some(Battery {
        percent,
        charge,
        warning,
    }))
}

#[test]
fn during_a_game_the_battery_warns_and_the_charger_only_withdraws_the_warning() -> TestResult {
    let kinds = |console: &Console| -> Vec<NoticeKind> {
        let notices = console.shell.notices().iter();
        notices.map(|notice| notice.kind.clone()).collect()
    };
    let mut console = Console::new(20)?;
    console.input(battery(16, Charge::Discharging, Warning::None));
    console.play(0, UNIT);
    console.input(battery(15, Charge::Discharging, Warning::Low));
    assert_eq!(kinds(&console), [NoticeKind::BatteryLow(15)]);
    assert_eq!(console.shell.sound(), None);
    console.input(battery(15, Charge::Charging, Warning::None));
    assert_eq!(kinds(&console), []);

    console.press(Action::Guide);
    console.input(battery(15, Charge::Discharging, Warning::Low));
    assert_eq!(console.shell.sound(), Some(Sound::Notice));
    console.input(battery(15, Charge::Charging, Warning::None));
    assert_eq!(kinds(&console), [NoticeKind::Charging(15)]);
    console.input(Input::Battery(None));
    assert_eq!(console.shell.battery(), None);
    Ok(())
}

#[test]
fn a_critical_battery_pauses_the_game_and_counts_down_to_a_sleep() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::SleepAvailable(true));
    console.play(0, UNIT);
    let effects = console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
    assert_eq!(console.screen(), &Screen::Playing);
    assert_eq!(console.shell.sound(), Some(Sound::Error));
    let focus = |console: &Console| console.shell.critical_dialog().map(|dialog| dialog.focus);
    assert_eq!(
        focus(&console),
        Some(CriticalButton::Power(PowerRequest::Sleep))
    );
    assert_eq!(console.shell.critical_seconds(), Some(60));
    console.wait(1000);
    assert_eq!(console.shell.critical_seconds(), Some(59));

    let asked = [Effect::Request(PowerRequest::Sleep)];
    assert_eq!(console.wait(CRITICAL_COUNT_MS - 1000), asked);
    assert_eq!(console.press(Action::Back), []);
    console.input(Input::RequestRefused(PowerRequest::Sleep));
    assert_eq!(
        console.shell.critical_seconds(),
        Some(60),
        "it counts again"
    );
    assert_eq!(console.press(Action::Accept), asked);

    console.input(Input::GoingToSleep);
    assert_eq!(console.shell.critical_dialog(), None);
    console.wait(CRITICAL_COUNT_MS);
    console.input(Input::Woke);
    assert_eq!(console.shell.critical_seconds(), Some(60), "it asks again");
    Ok(())
}

#[test]
fn a_critical_battery_lights_the_screen_for_its_dialog() -> TestResult {
    let mut console = left_alone()?;
    console.wait(2 * MINUTE_MS);
    console.lights();
    console.input(battery(14, Charge::Discharging, Warning::Low));
    assert_eq!(console.lights(), [], "a notice leaves the screen off");
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    console.wait(ACCEPT_SWALLOW_MS);
    console.press(Action::Back);
    assert_eq!(console.shell.critical_dialog(), None);
    Ok(())
}

#[test]
fn a_closed_critical_dialog_leaves_the_rest_of_the_discharge_to_notices() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::SleepAvailable(true));
    console.play(0, UNIT);
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.wait(ACCEPT_SWALLOW_MS);
    console.press(Action::Right);
    let effects = console.press(Action::Accept);
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert_eq!(console.screen(), &Screen::Playing);
    assert!(console.shell.notices().is_empty());

    console.input(battery(4, Charge::Discharging, Warning::Critical));
    assert_eq!(console.shell.critical_dialog(), None);
    assert_eq!(console.screen(), &Screen::Playing);
    let kinds = console.shell.notices().iter().map(|notice| &notice.kind);
    assert!(kinds.eq([&NoticeKind::BatteryAlmostEmpty(4)]));

    console.input(battery(4, Charge::Charging, Warning::None));
    console.input(battery(4, Charge::Discharging, Warning::Critical));
    assert!(console.shell.critical_dialog().is_some(), "a new discharge");
    let effects = console.input(battery(4, Charge::Charging, Warning::None));
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert_eq!(console.shell.critical_dialog(), None);
    assert_eq!(console.screen(), &Screen::Playing);
    let kinds = console.shell.notices().iter().map(|notice| &notice.kind);
    assert!(kinds.eq([&NoticeKind::Charging(4)]));
    Ok(())
}

#[test]
fn a_console_that_cannot_sleep_offers_to_power_off_but_does_not_focus_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::SleepAvailable(false));
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    let focus = |console: &Console| console.shell.critical_dialog().map(|dialog| dialog.focus);
    assert_eq!(focus(&console), Some(CriticalButton::Dismiss));
    assert_eq!(
        console.wait(CRITICAL_COUNT_MS),
        [Effect::Request(PowerRequest::PowerOff)]
    );

    let mut console = Console::new(20)?;
    console.input(Input::SleepAvailable(true));
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.wait(CRITICAL_COUNT_MS - 1000);
    console.input(Input::SleepAvailable(false));
    assert_eq!(focus(&console), Some(CriticalButton::Dismiss));
    assert_eq!(console.shell.critical_seconds(), Some(60), "a power off");
    console.input(Input::SleepAvailable(true));
    assert_eq!(
        focus(&console),
        Some(CriticalButton::Power(PowerRequest::Sleep))
    );
    Ok(())
}

#[test]
fn nothing_held_reaches_the_critical_dialog_nor_what_is_under_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::Pressed(Action::Right));
    console.input(Input::Pressed(Action::Guide));
    let focus = console.shell.home().recent_focus;
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.input(Input::Released(Action::Guide));
    console.wait(1000);
    let dialog = console.shell.critical_dialog();
    assert_eq!(
        dialog.map(|dialog| dialog.focus),
        Some(CriticalButton::Power(PowerRequest::Sleep))
    );

    console.input(Input::Pressed(Action::Right));
    console.input(battery(5, Charge::Charging, Warning::None));
    console.wait(1000);
    assert_eq!(console.shell.home().recent_focus, focus);

    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.wait(ACCEPT_SWALLOW_MS);
    console.input(Input::Pressed(Action::Right));
    console.press(Action::Accept);
    assert_eq!(console.shell.critical_dialog(), None);
    console.wait(1000);
    assert_eq!(console.shell.home().recent_focus, focus);
    Ok(())
}

#[test]
fn a_press_meant_for_a_refused_sleep_does_not_close_the_critical_dialog() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.wait(ACCEPT_SWALLOW_MS);
    console.press(Action::Accept);
    assert!(console.shell.request_pending());
    console.input(Input::SleepAvailable(false));
    console.input(Input::RequestRefused(PowerRequest::Sleep));
    assert_eq!(console.shell.critical_seconds(), Some(60));
    console.press(Action::Accept);
    assert!(console.shell.critical_dialog().is_some());
    Ok(())
}

#[test]
fn the_charger_leaves_nothing_that_waits_for_the_critical_dialog() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.wait(CRITICAL_COUNT_MS);
    assert!(console.shell.request_pending());
    console.input(battery(5, Charge::Charging, Warning::None));
    assert!(!console.shell.request_pending());
    console.press(Action::Accept);
    assert_eq!(*console.screen(), Screen::HOME, "meant for the dialog");
    console.wait(ACCEPT_SWALLOW_MS);
    assert_eq!(console.sound(Action::Accept), Some(Sound::Launch));
    Ok(())
}

#[test]
fn the_critical_dialog_holds_a_game_under_quick_access_until_it_closes() -> TestResult {
    for (answer, screen) in [
        (Action::Back, menu_over_game()),
        (Action::Accept, Screen::Playing),
    ] {
        let mut console = Console::new(20)?;
        console.input(Input::SleepAvailable(true));
        console.play(0, UNIT);
        console.press(Action::Quick);
        let effects = console.input(battery(5, Charge::Discharging, Warning::Critical));
        assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
        assert_eq!(console.screen(), &menu_over_game());
        console.wait(ACCEPT_SWALLOW_MS);
        console.press(Action::Right);
        let effects = console.press(answer);
        assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
        assert_eq!(console.screen(), &screen);
    }
    Ok(())
}

#[test]
fn home_leaves_a_game_that_the_critical_dialog_holds_paused() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    let effects = console.press(Action::Guide);
    assert!(!effects.contains(&Effect::PauseGame), "{effects:?}");
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.critical_dialog(), None);
    Ok(())
}

#[test]
fn a_critical_battery_cuts_no_import_short() -> ImportResult {
    let mut console = Console::new(3)?;
    console.input(Input::SleepAvailable(true));
    console.copy(&three_games()?);
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    let request = |console: &Console| {
        let dialog = console.shell.critical_dialog();
        dialog.map(|dialog| dialog.request)
    };
    assert_eq!(request(&console), Some(None));
    assert_eq!(console.shell.critical_seconds(), None);
    assert_eq!(console.wait(2 * CRITICAL_COUNT_MS), []);
    console.import(Report::Finished(report_of(ImportEnd::Completed, 2)?));
    assert_eq!(request(&console), Some(Some(PowerRequest::Sleep)));
    assert_eq!(console.shell.critical_seconds(), Some(60));
    Ok(())
}

#[test]
fn the_count_of_the_critical_dialog_stands_still_until_logind_answers() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::SleepAvailable(true));
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.wait(10_000);
    console.press(Action::Accept);
    console.wait(5000);
    console.input(Input::Brightness(Some(50)));
    assert_eq!(console.shell.critical_seconds(), Some(50));
    console.input(Input::RequestRefused(PowerRequest::Sleep));
    assert_eq!(console.shell.critical_seconds(), Some(60));
    Ok(())
}

#[test]
fn the_critical_dialog_waits_for_the_first_screen() -> TestResult {
    let mut shell = Shell::new(Settings::default());
    shell.handle(0, Input::Recovered(None));
    shell.handle(0, battery(5, Charge::Discharging, Warning::Critical));
    shell.handle(0, opening(library(3)?));
    assert_eq!(shell.critical_dialog(), None);
    shell.handle(0, Input::ScreenReady);
    assert!(shell.critical_dialog().is_some());
    Ok(())
}

#[test]
fn a_console_without_a_controller_asks_for_one_after_the_critical_dialog() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    let effects = console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
    assert_eq!(console.unplug_keyboard(), [LISTEN]);
    assert_eq!(console.prompt(), None);

    let effects = console.input(battery(5, Charge::Charging, Warning::None));
    assert!(effects.contains(&Effect::MapNoController), "{effects:?}");
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert!(console.prompt().is_some());
    let effects = console.connect(1, None);
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

/// In a game with `players` controllers, whose ids are their numbers, and a keyboard.
fn playing_with(players: u32) -> Result<Console, InvalidGameId> {
    let mut console = Console::new(20)?;
    for number in 1..=players {
        console.takes_part(number);
    }
    console.wait(10_000);
    console.play(0, UNIT);
    Ok(console)
}

impl Console {
    fn lost_players(&self) -> Vec<u32> {
        self.shell.lost_players().collect()
    }

    fn takes_part(&mut self, number: u32) -> Vec<Effect> {
        self.controller(ControllerEvent::Connected { id: number });
        self.controller(ControllerEvent::Player { id: number, number });
        self.input(Input::Controller(ControllerEvent::Done))
    }
}

#[test]
fn a_controller_lost_during_a_game_pauses_it_until_it_is_back() -> TestResult {
    let mut console = playing_with(2)?;
    let effects = console.disconnect(2);
    assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
    assert_eq!(console.lost_players(), [2]);
    assert_eq!(console.shell.sound(), Some(Sound::Error));
    assert_eq!(console.notice_kinds(), [], "the dialog tells it");
    assert_eq!(console.press(Action::Accept), [], "meant for the game");
    assert_eq!(console.lost_players(), [2]);

    let effects = console.disconnect(1);
    assert!(!effects.contains(&Effect::PauseGame), "{effects:?}");
    assert_eq!(console.lost_players(), [1, 2]);
    console.takes_part(1);
    assert_eq!(console.lost_players(), [2]);
    let effects = console.takes_part(2);
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert!(!console.shell.lost_dialog_in_front());
    assert_eq!(console.screen(), &Screen::Playing);
    Ok(())
}

#[test]
fn the_player_goes_on_without_a_lost_controller() -> TestResult {
    for (over_menu, answer, screen) in [
        (false, Action::Accept, Screen::Playing),
        (false, Action::Back, Screen::Playing),
        (true, Action::Accept, Screen::Playing),
        (true, Action::Back, menu_over_game()),
    ] {
        let mut console = playing_with(2)?;
        if over_menu {
            console.press(Action::Quick);
        }
        console.disconnect(2);
        assert!(console.shell.game_held());
        console.wait(ACCEPT_SWALLOW_MS);
        let effects = console.press(answer);
        assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
        assert!(console.lost_players().is_empty());
        assert_eq!(console.screen(), &screen);
    }
    Ok(())
}

#[test]
fn home_leaves_a_game_that_lost_a_controller_paused() -> TestResult {
    let mut console = playing_with(2)?;
    console.disconnect(2);
    let effects = console.press(Action::Guide);
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert_eq!(*console.screen(), home());
    assert!(console.lost_players().is_empty());
    console.disconnect(1);
    assert!(console.lost_players().is_empty());
    assert_eq!(
        console.notice_kinds(),
        [(&NoticeKind::ControllerDisconnected, Subject::Controller(1))]
    );
    Ok(())
}

#[test]
fn a_game_that_ends_closes_the_dialog_about_its_controllers() -> TestResult {
    let mut console = playing_with(2)?;
    console.disconnect(2);
    console.input(Input::GameExited(Exit::Normal));
    assert!(console.lost_players().is_empty());
    assert_eq!(*console.screen(), home());
    Ok(())
}

#[test]
fn the_last_controller_lost_leads_to_the_no_controller_layer_alone() -> TestResult {
    let mut console = playing_with(2)?;
    console.unplug_keyboard();
    console.disconnect(2);
    assert_eq!(console.lost_players(), [2]);
    let effects = console.disconnect(1);
    assert!(effects.contains(&Effect::MapNoController), "{effects:?}");
    assert!(console.lost_players().is_empty());
    assert_eq!(console.notice_kinds(), [], "the layer tells it");
    let effects = console.takes_part(1);
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    Ok(())
}

#[test]
fn a_critical_battery_comes_before_a_lost_controller() -> TestResult {
    let mut console = playing_with(2)?;
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.disconnect(2);
    assert!(console.lost_players().is_empty());
    console.wait(ACCEPT_SWALLOW_MS);
    let effects = console.press(Action::Back);
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert!(console.shell.lost_dialog_in_front());

    let mut console = playing_with(2)?;
    console.disconnect(2);
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert!(console.shell.critical_dialog_in_front());
    let effects = console.input(battery(5, Charge::Charging, Warning::None));
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert!(console.shell.lost_dialog_in_front());
    Ok(())
}

#[test]
fn a_controller_back_during_an_interruption_closes_the_dialog() -> TestResult {
    let mut console = playing_with(2)?;
    console.disconnect(2);
    console.input(Input::ControllersInterrupted);
    console.disconnect(1);
    assert_eq!(console.lost_players(), [2], "the first comes back");
    console.takes_part(1);
    let effects = console.takes_part(2);
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    Ok(())
}

#[test]
fn a_lost_controller_may_come_back_as_another_player() -> TestResult {
    let mut console = playing_with(3)?;
    console.disconnect(1);
    console.wait(ACCEPT_SWALLOW_MS);
    console.press(Action::Accept);
    console.disconnect(3);
    assert_eq!(console.lost_players(), [3]);
    let effects = console.takes_part(1);
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert!(console.lost_players().is_empty());
    Ok(())
}

#[test]
fn an_interruption_that_renumbers_the_controllers_loses_none() -> TestResult {
    let mut console = playing_with(3)?;
    console.disconnect(2);
    console.wait(ACCEPT_SWALLOW_MS);
    console.press(Action::Accept);
    console.input(Input::ControllersInterrupted);
    console.disconnect(1);
    console.disconnect(3);
    console.takes_part(1);
    console.takes_part(2);
    let effects = console.wait(INTERRUPTED_GRACE_MS);
    assert!(!effects.contains(&Effect::PauseGame), "{effects:?}");
    assert!(console.lost_players().is_empty());
    Ok(())
}

#[test]
fn the_dialog_outlasts_an_interruption_that_brings_all_but_one_back() -> TestResult {
    let mut console = playing_with(3)?;
    console.disconnect(2);
    console.input(Input::ControllersInterrupted);
    console.disconnect(1);
    console.disconnect(3);
    assert_eq!(console.lost_players(), [2], "the others are to come back");
    console.takes_part(1);
    let effects = console.takes_part(2);
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    console.wait(INTERRUPTED_GRACE_MS);
    assert_eq!(console.lost_players(), [3], "by the numbers now");
    let effects = console.takes_part(3);
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    Ok(())
}

#[test]
fn a_controller_still_missing_after_a_sleep_is_told_again() -> TestResult {
    let mut console = playing_with(2)?;
    console.disconnect(2);
    console.input(Input::GoingToSleep);
    assert!(console.lost_players().is_empty());
    let effects = console.input(Input::Woke);
    assert!(effects.contains(&Effect::ResumeGame), "{effects:?}");
    let effects = console.wait(GRACE_MS);
    assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
    assert_eq!(console.lost_players(), [2]);
    Ok(())
}

#[test]
fn home_tells_of_a_controller_that_the_dialog_had_yet_to() -> TestResult {
    let mut console = playing_with(2)?;
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.disconnect(2);
    console.press(Action::Guide);
    assert!(
        console
            .notice_kinds()
            .contains(&(&NoticeKind::ControllerDisconnected, Subject::Controller(2)))
    );
    Ok(())
}

#[test]
fn a_controller_that_an_interruption_does_not_bring_back_is_lost() -> TestResult {
    let mut console = playing_with(2)?;
    console.input(Input::ControllersInterrupted);
    console.disconnect(1);
    let effects = console.disconnect(2);
    assert!(!effects.contains(&Effect::PauseGame), "{effects:?}");
    console.takes_part(1);
    assert!(console.lost_players().is_empty());
    let effects = console.wait(INTERRUPTED_GRACE_MS);
    assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
    assert_eq!(console.lost_players(), [2]);
    Ok(())
}

#[test]
fn a_controller_that_takes_the_place_of_another_at_once_pauses_nothing() -> TestResult {
    let mut console = playing_with(2)?;
    console.controller(ControllerEvent::Removed { id: 2 });
    console.controller(ControllerEvent::Connected { id: 3 });
    console.controller(ControllerEvent::Player { id: 3, number: 2 });
    let effects = console.input(Input::Controller(ControllerEvent::Done));
    assert!(!effects.contains(&Effect::PauseGame), "{effects:?}");
    assert!(console.lost_players().is_empty());
    assert_eq!(
        console.notice_kinds(),
        [(&NoticeKind::ControllerConnected, Subject::Controller(2))]
    );
    console.disconnect(3);
    assert_eq!(console.lost_players(), [2]);
    assert_eq!(console.notice_kinds(), [], "the dialog says otherwise");
    Ok(())
}

#[test]
fn a_lost_controller_is_told_whatever_answers_the_critical_battery() -> TestResult {
    for answer in [Action::Back, Action::Accept, Action::Quick] {
        let mut console = playing_with(3)?;
        console.disconnect(2);
        console.input(battery(5, Charge::Discharging, Warning::Critical));
        console.disconnect(3);
        assert_eq!(console.lost_players(), [2], "{answer:?}");
        console.wait(ACCEPT_SWALLOW_MS);
        console.press(Action::Right);
        let effects = console.press(answer);
        assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
        assert!(console.shell.lost_dialog_in_front(), "{answer:?}");
        assert!(console.lost_players().contains(&3), "{answer:?}");
    }
    Ok(())
}

#[test]
fn a_press_meant_for_the_dialog_of_a_controller_that_is_back_does_nothing() -> TestResult {
    let mut console = playing_with(2)?;
    console.press(Action::Quick);
    console.press(Action::Up);
    console.disconnect(2);
    console.wait(ACCEPT_SWALLOW_MS);
    console.takes_part(2);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.screen(), &menu_over_game());
    assert_eq!(console.shell.power_menu(), None);
    Ok(())
}

#[test]
fn a_game_pauses_at_the_loss_of_a_controller_while_a_request_waits() -> TestResult {
    let mut console = playing_with(2)?;
    console.input(Input::PowerKey { pressed: true });
    console.wait(POWER_HOLD_MS);
    console.input(Input::PowerKey { pressed: false });
    console.wait(ACCEPT_SWALLOW_MS);
    console.press(Action::Down);
    console.press(Action::Accept);
    assert!(console.shell.request_pending());
    let effects = console.disconnect(2);
    assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
    assert!(console.lost_players().is_empty());
    let effects = console.input(Input::RequestRefused(PowerRequest::Restart));
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert_eq!(console.lost_players(), [2]);
    Ok(())
}

#[test]
fn a_controller_answers_the_critical_dialog_that_opened_without_one() -> TestResult {
    let mut console = Console::without_controller(20)?;
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert!(console.shell.critical_dialog_in_front());
    assert!(console.prompt().is_some(), "under it");

    console.connect(1, None);
    assert_eq!(console.prompt(), None);
    assert!(console.shell.critical_dialog_in_front());
    console.wait(ACCEPT_SWALLOW_MS);
    console.press(Action::Back);
    assert_eq!(console.shell.critical_dialog(), None);
    Ok(())
}

#[test]
fn the_critical_dialog_and_the_no_controller_layer_pause_a_game_once() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    let mut effects = console.unplug_keyboard();
    effects.extend(console.input(battery(5, Charge::Discharging, Warning::Critical)));
    assert!(console.shell.critical_dialog_in_front());
    effects.extend(console.input(battery(5, Charge::Charging, Warning::None)));
    assert!(console.prompt().is_some());
    effects.extend(console.connect(1, None));
    effects.retain(|effect| matches!(effect, Effect::PauseGame | Effect::ResumeGame));
    assert_eq!(effects, [Effect::PauseGame, Effect::ResumeGame]);
    Ok(())
}

#[test]
fn a_game_that_the_critical_dialog_paused_waits_for_interrupted_controllers() -> TestResult {
    let mut console = Console::starting(20)?;
    console.connect(1, None);
    console.wait(GRACE_MS);
    console.play(0, UNIT);
    console.input(Input::ControllersInterrupted);
    console.disconnect(1);
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    let effects = console.input(battery(5, Charge::Charging, Warning::None));
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert_eq!(console.prompt(), None);
    assert!(console.connect(2, None).contains(&Effect::ResumeGame));
    Ok(())
}

#[test]
fn a_gamepad_paired_behind_the_critical_dialog_answers_it_from_its_second_press() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::Bluetooth(bluetooth::Event::Adapter(
        bluetooth::Adapter::On,
    )));
    console.input(Input::SleepAvailable(true));
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert_eq!(console.unplug_keyboard(), [LISTEN]);
    console.starts_pairing(GAMEPAD);
    console.is_paired(GAMEPAD, &[GAMEPAD]);
    console.connect(1, Some(GAMEPAD));
    console.controller(ControllerEvent::Active { id: 1 });
    console.wait(ACCEPT_SWALLOW_MS);

    let asked = Effect::Request(PowerRequest::Sleep);
    let effects = console.press(Action::Accept);
    assert!(effects.contains(&keep(GAMEPAD)), "{effects:?}");
    assert!(!effects.contains(&asked), "{effects:?}");
    assert!(console.shell.critical_dialog_in_front());
    assert_eq!(console.press(Action::Accept), [asked]);
    Ok(())
}

#[test]
fn a_wake_without_a_controller_asks_about_the_critical_battery_first() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::SleepAvailable(true));
    console.play(0, UNIT);
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.unplug_keyboard();
    console.input(Input::GoingToSleep);
    let mut effects = console.input(Input::Woke);
    assert!(console.shell.critical_dialog_in_front());
    effects.extend(console.wait(GRACE_MS));
    assert_eq!(console.prompt(), None);
    effects.extend(console.input(battery(5, Charge::Charging, Warning::None)));
    assert!(console.prompt().is_some());
    assert!(!effects.contains(&Effect::ResumeGame), "{effects:?}");
    assert!(console.connect(1, None).contains(&Effect::ResumeGame));
    Ok(())
}

#[test]
fn the_count_that_starts_after_an_import_lights_the_screen() -> ImportResult {
    let mut console = left_alone()?;
    console.copy(&three_games()?);
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    console.wait(3 * MINUTE_MS);
    assert_eq!(
        console.lights(),
        [(PANEL, Light::Dimmed), (PANEL, Light::Off)]
    );
    console.import(Report::Finished(report_of(ImportEnd::Completed, 2)?));
    assert_eq!(console.shell.critical_seconds(), Some(60));
    assert_eq!(console.lights(), [(PANEL, Light::Lit)]);
    Ok(())
}

type NetworkResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn network(name: &str, security: Security, signal: Option<Signal>) -> NetworkResult<Network> {
    let ssid = Ssid::new(name)?;
    Ok(Network {
        id: NetworkId { ssid, security },
        signal,
        known: false,
    })
}

fn secured(name: &str) -> NetworkResult<Network> {
    network(name, Security::Passphrase, Some(Signal::Good))
}

fn known(name: &str, signal: Option<Signal>) -> NetworkResult<Network> {
    Ok(Network {
        known: true,
        ..network(name, Security::Passphrase, signal)?
    })
}

fn wifi(networks: &[Network]) -> Wifi {
    Wifi {
        enabled: true,
        hardware_blocked: false,
        networks: networks.to_vec(),
        connection: None,
        failure: None,
    }
}

fn join_command(network: &Network, passphrase: Option<&str>) -> NetworkResult<Effect> {
    Ok(Effect::Network(Command::Join {
        network: network.id.clone(),
        passphrase: passphrase.map(Passphrase::new).transpose()?,
    }))
}

impl Console {
    /// Settings, on the rows of the Network section.
    fn on_networks(wifi: Wifi) -> Result<Self, InvalidGameId> {
        let mut console = Self::new(1)?;
        console.wifi(wifi);
        console.open_settings();
        while console.place().0 != Section::Network {
            console.press(Action::Down);
        }
        console.press(Action::Right);
        Ok(console)
    }

    fn network_event(&mut self, event: wireless::Event) -> Vec<Effect> {
        self.input(Input::Network(event))
    }

    fn wifi(&mut self, wifi: Wifi) -> Vec<Effect> {
        self.network_event(wireless::Event::State(Some(State {
            wifi: Some(wifi),
            wired: None,
        })))
    }

    /// The state once `network` could not be joined.
    fn join_fails(
        &mut self,
        mut wifi: Wifi,
        network: &Network,
        reason: wireless::Failure,
    ) -> Vec<Effect> {
        wifi.failure = Some(JoinFailure {
            network: network.id.clone(),
            reason,
        });
        self.join_event(wireless::Event::State(Some(State {
            wifi: Some(wifi),
            wired: None,
        })))
    }

    /// An answer to a join, once the spinner has shown long enough.
    fn join_event(&mut self, event: wireless::Event) -> Vec<Effect> {
        let mut effects = self.network_event(event);
        effects.extend(self.wait(SPINNER_MINIMUM_MS));
        effects
    }

    /// The state once `network` is joined.
    fn is_joined(&mut self, mut wifi: Wifi, network: &Network) -> Vec<Effect> {
        for listed in &mut wifi.networks {
            listed.known |= listed.id == network.id;
        }
        wifi.connection = Some(wireless::Connection {
            network: network.id.clone(),
            link: Link::Connected,
        });
        self.join_event(wireless::Event::State(Some(State {
            wifi: Some(wifi),
            wired: None,
        })))
    }

    /// The names of the rows, and what each network is.
    fn listed(&self) -> Vec<(String, Standing)> {
        let networks = self.shell.networks();
        networks
            .map(|(network, standing)| (network.id.ssid.to_string(), standing))
            .collect()
    }

    fn network_dialog(&self) -> Option<Confirm> {
        match self.screen() {
            Screen::Settings { dialog } => dialog.map(|dialog| dialog.confirm),
            _ => None,
        }
    }

    fn text_subject(&self) -> Option<TextSubject> {
        self.shell.text_entry().map(|(subject, _)| subject)
    }

    /// Types `text`, and ends the entry with it.
    fn type_text(&mut self, text: &str) -> Vec<Effect> {
        for typed in text.chars() {
            self.typing(text_entry::Input::Typed(typed));
        }
        self.press(Action::Option)
    }
}

const SCAN: Effect = Effect::Network(Command::Scan(true));
const STOP_SCAN: Effect = Effect::Network(Command::Scan(false));
const CANCEL_JOIN: Effect = Effect::Network(Command::CancelJoin);
const PASSWORD: &str = "correct horse";

#[test]
fn the_network_section_shows_with_its_hardware() -> NetworkResult {
    let mut console = Console::new(1)?;
    let shown = |console: &Console| {
        let sections = console.shell.settings_sections();
        sections.contains(&Section::Network)
    };
    assert!(!shown(&console), "nothing is known of the hardware");
    let state = |wifi, wired| wireless::Event::State(Some(State { wifi, wired }));
    console.network_event(state(None, None));
    assert!(!shown(&console));
    let port = Wired {
        enabled: false,
        link: WiredLink::Unplugged,
    };
    console.network_event(state(None, Some(port)));
    assert!(shown(&console));

    console.open_settings();
    console.open_section(Section::Network);
    let row = console.shell.settings_row();
    assert_eq!(row, Some(SettingsRow::WiredConnection));
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Network(Command::SetWired(true))]
    );
    assert_eq!(
        console.network_event(wireless::Event::State(None)),
        [Effect::Storage(storage::Command::Measure)]
    );
    assert!(!shown(&console), "NetworkManager stopped");
    assert_eq!(console.place().0, Section::Storage, "the next section");
    Ok(())
}

#[test]
fn a_network_is_joined_with_its_password() -> NetworkResult {
    let home = secured("Home")?;
    let in_range = wifi(std::slice::from_ref(&home));
    let mut console = Console::on_networks(in_range.clone())?;
    console.focus_setting(SettingsRow::Network(0));
    assert_eq!(console.press(Action::Accept), [STOP_SCAN]);
    assert_eq!(console.text_subject(), Some(TextSubject::NetworkPassword));
    assert_eq!(
        console.type_text(PASSWORD),
        [join_command(&home, Some(PASSWORD))?]
    );
    assert_eq!(console.network_dialog(), Some(Confirm::Joining));
    assert_eq!(console.shell.joined_name().as_deref(), Some("Home"));
    assert_eq!(
        console.is_joined(in_range, &home),
        [Effect::FollowNetworkTime(true), SCAN]
    );
    assert_eq!(console.network_dialog(), None);
    assert_eq!(console.listed(), [("Home".into(), Standing::Connected)]);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Network(0)));
    assert!(console.shell.wifi_connected());
    Ok(())
}

#[test]
fn a_wrong_password_is_asked_again_with_the_text_typed() -> NetworkResult {
    let home = secured("Home")?;
    let in_range = wifi(std::slice::from_ref(&home));
    let mut console = Console::on_networks(in_range.clone())?;
    console.focus_setting(SettingsRow::Network(0));
    console.press(Action::Accept);
    console.type_text(PASSWORD);
    console.join_fails(in_range.clone(), &home, wireless::Failure::WrongPassphrase);
    assert_eq!(console.text_subject(), Some(TextSubject::WrongPassword));

    let corrected = format!("{PASSWORD}s");
    assert_eq!(
        console.type_text("s"),
        [join_command(&home, Some(&corrected))?],
        "after the text typed before"
    );
    assert_eq!(
        console.join_fails(in_range.clone(), &home, wireless::Failure::WrongPassphrase),
        [],
        "the failure of the join before"
    );
    assert_eq!(console.network_dialog(), Some(Confirm::Joining));
    console.wifi(in_range.clone());
    console.join_fails(in_range, &home, wireless::Failure::WrongPassphrase);
    assert_eq!(console.text_subject(), Some(TextSubject::WrongPassword));
    assert_eq!(console.press(Action::Back), [SCAN], "nothing is under way");
    assert_eq!(console.network_dialog(), None);
    Ok(())
}

#[test]
fn a_saved_password_that_is_refused_is_asked_anew() -> NetworkResult {
    let home = known("Home", Some(Signal::Good))?;
    let in_range = wifi(std::slice::from_ref(&home));
    let mut console = Console::on_networks(in_range.clone())?;
    console.focus_setting(SettingsRow::Network(0));
    console.press(Action::Accept);
    let page = (Section::Network, Place::Network(NetworkRow::Connection));
    assert_eq!(console.place(), page);
    assert_eq!(
        console.press(Action::Accept),
        [join_command(&home, None)?, STOP_SCAN]
    );
    console.join_fails(in_range, &home, wireless::Failure::WrongPassphrase);
    assert_eq!(console.text_subject(), Some(TextSubject::WrongPassword));
    assert_eq!(console.text().as_deref(), Some(""));
    console.press(Action::Back);
    assert_eq!(console.place(), page);
    Ok(())
}

#[test]
fn a_network_that_does_not_show_its_name_is_joined_by_it() -> NetworkResult {
    let mut console = Console::on_networks(wifi(&[]))?;
    console.focus_setting(SettingsRow::OtherNetwork);
    console.press(Action::Accept);
    assert_eq!(console.text_subject(), Some(TextSubject::NetworkName));
    let find = |name: &str| Ok::<_, wireless::InvalidSsid>(Command::Find(Ssid::new(name)?));
    let found = |name: &str, network| {
        let ssid = Ssid::new(name)?;
        Ok::<_, wireless::InvalidSsid>(wireless::Event::Found { ssid, network })
    };
    assert_eq!(
        console.type_text("Atti"),
        [Effect::Network(find("Atti")?), STOP_SCAN]
    );
    assert!(console.shell.looks_for_name());
    console.join_event(found("Atti", None)?);
    assert_eq!(console.network_dialog(), Some(Confirm::JoinFailed));
    assert_eq!(console.shell.join_error(), Some(JoinError::NameNotFound));

    console.wait(ACCEPT_SWALLOW_MS);
    assert_eq!(console.press(Action::Accept), [SCAN]);
    assert_eq!(console.text().as_deref(), Some("Atti"), "the name typed");
    assert_eq!(
        console.type_text("c"),
        [Effect::Network(find("Attic")?), STOP_SCAN]
    );
    let attic = secured("Attic")?;
    console.join_event(found("Attic", Some(attic.id.clone()))?);
    assert_eq!(console.text_subject(), Some(TextSubject::NetworkPassword));
    assert_eq!(
        console.type_text(PASSWORD),
        [join_command(&attic, Some(PASSWORD))?]
    );
    Ok(())
}

#[test]
fn a_join_ends_with_its_dialog() -> NetworkResult {
    let cafe = network("Cafe", Security::Open, Some(Signal::Fair))?;
    let joining = || {
        let mut console = Console::on_networks(wifi(std::slice::from_ref(&cafe)))?;
        console.focus_setting(SettingsRow::Network(0));
        assert_eq!(
            console.press(Action::Accept),
            [join_command(&cafe, None)?, STOP_SCAN]
        );
        Ok::<_, Box<dyn std::error::Error>>(console)
    };
    for action in [Action::Accept, Action::Back] {
        assert_eq!(joining()?.press(action), [CANCEL_JOIN, SCAN], "{action:?}");
    }
    let mut console = joining()?;
    assert!(console.press(Action::Guide).contains(&CANCEL_JOIN));
    let mut console = joining()?;
    let asleep = console.input(Input::GoingToSleep);
    let place = |effect| asleep.iter().position(|it| *it == effect);
    let (cancelled, released) = (place(CANCEL_JOIN), place(Effect::ReleaseInhibitor));
    assert!(cancelled.is_some() && cancelled < released, "{asleep:?}");

    let mut console = joining()?;
    assert!(!console.press(Action::Quick).contains(&CANCEL_JOIN));
    assert!(!console.press(Action::Back).contains(&CANCEL_JOIN));
    assert_eq!(console.network_dialog(), Some(Confirm::Joining));
    Ok(())
}

#[test]
fn a_join_that_failed_is_tried_again() -> NetworkResult {
    let home = secured("Home")?;
    let in_range = wifi(std::slice::from_ref(&home));
    let mut console = Console::on_networks(in_range.clone())?;
    console.focus_setting(SettingsRow::Network(0));
    console.press(Action::Accept);
    console.type_text(PASSWORD);
    console.join_fails(in_range, &home, wireless::Failure::NoAddress);
    assert_eq!(console.network_dialog(), Some(Confirm::JoinFailed));
    assert_eq!(console.shell.join_error(), Some(JoinError::NoAddress));
    console.wait(ACCEPT_SWALLOW_MS);
    let again = join_command(&home, Some(PASSWORD))?;
    assert_eq!(console.press(Action::Accept), [again]);
    let command = Command::Join {
        network: home.id,
        passphrase: Passphrase::new(PASSWORD).ok(),
    };
    console.join_event(wireless::Event::Refused(command, Refusal::LessProtected));
    assert_eq!(console.shell.join_error(), Some(JoinError::LessProtected));
    assert_eq!(console.press(Action::Back), [SCAN]);
    assert_eq!(console.network_dialog(), None);
    Ok(())
}

#[test]
fn the_networks_keep_their_place_until_the_section_opens_again() -> NetworkResult {
    let (near, far, late) = (secured("Near")?, secured("Far")?, secured("Late")?);
    let mut console = Console::on_networks(wifi(&[near.clone(), far.clone()]))?;
    let names = |console: &Console| {
        let listed = console.listed().into_iter();
        listed.map(|(name, _)| name).collect::<Vec<_>>()
    };
    console.wifi(wifi(&[late.clone(), far.clone(), near.clone()]));
    assert_eq!(names(&console), ["Near", "Far", "Late"]);
    console.wifi(wifi(&[far.clone(), near.clone()]));
    assert_eq!(names(&console), ["Near", "Far", "Late"], "none goes");

    console.focus_setting(SettingsRow::OtherNetwork);
    let new = secured("New")?;
    console.wifi(wifi(&[new.clone(), far.clone(), near.clone()]));
    assert_eq!(names(&console), ["Near", "Far", "Late"], "nor pushes it");
    console.press(Action::Up);
    assert_eq!(names(&console), ["Near", "Far", "Late", "New"]);

    console.press(Action::Back);
    console.press(Action::Down);
    console.press(Action::Up);
    assert_eq!(names(&console), ["New", "Far", "Near"]);
    Ok(())
}

#[test]
fn a_search_without_result_says_so_and_goes_on() -> NetworkResult {
    let mut console = Console::on_networks(wifi(&[]))?;
    assert_eq!(console.shell.network_search(), Some(Search::Searching));
    assert_eq!(console.wait(SEARCH_MS), []);
    assert_eq!(console.shell.network_search(), Some(Search::NothingInRange));
    console.wifi(wifi(&[secured("Home")?]));
    assert_eq!(console.shell.network_search(), None);
    assert_eq!(console.listed(), [("Home".into(), Standing::New)]);
    Ok(())
}

#[test]
fn a_network_forgotten_out_of_range_goes_and_leaves_the_focus_in_place() -> NetworkResult {
    let (gone, home) = (known("Attic", None)?, known("Home", None)?);
    let mut console = Console::on_networks(wifi(&[gone.clone(), home.clone()]))?;
    console.wait(SEARCH_MS);
    console.focus_setting(SettingsRow::Network(0));
    console.press(Action::Accept);
    console.press(Action::Down);
    assert_eq!(console.press(Action::Accept), [], "it asks first");
    assert_eq!(console.network_dialog(), Some(Confirm::ForgetNetwork));
    assert_eq!(console.press(Action::Accept), [], "on Cancel");
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Network(Command::Forget(gone.id))]
    );
    assert_eq!(console.place(), (Section::Network, Place::Rows));
    console.wifi(wifi(&[home]));
    assert_eq!(console.listed(), [("Home".into(), Standing::OutOfRange)]);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Network(0)));
    Ok(())
}

#[test]
fn a_network_the_console_cannot_join_says_why() -> NetworkResult {
    let networks = [
        network("Office", Security::Enterprise, Some(Signal::Good))?,
        network("Attic", Security::Outdated, Some(Signal::Good))?,
    ];
    let mut console = Console::on_networks(wifi(&networks))?;
    for (row, notice) in [
        (0, NoticeKind::NetworkNeedsAccount),
        (1, NoticeKind::NetworkTooOld),
    ] {
        console.focus_setting(SettingsRow::Network(row));
        console.press(Action::Accept);
        assert_eq!(console.text_subject(), None);
        let shown = console.notice_kinds();
        assert!(shown.iter().any(|(kind, _)| **kind == notice), "{shown:?}");
    }
    let blocked = Wifi {
        hardware_blocked: true,
        ..wifi(&networks)
    };
    let mut console = Console::on_networks(wifi(&networks))?;
    console.focus_setting(SettingsRow::Network(0));
    assert_eq!(console.wifi(blocked), [STOP_SCAN]);
    assert_eq!(console.listed(), []);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Wifi));
    console.wait(ACCEPT_SWALLOW_MS);
    console.press(Action::Accept);
    let shown = console.notice_kinds();
    assert!(
        shown
            .iter()
            .any(|(kind, _)| **kind == NoticeKind::WifiBlocked)
    );
    Ok(())
}

#[test]
fn wifi_turned_off_closes_what_its_networks_opened() -> NetworkResult {
    let home = secured("Home")?;
    let mut console = Console::on_networks(wifi(std::slice::from_ref(&home)))?;
    console.focus_setting(SettingsRow::Network(0));
    console.press(Action::Accept);
    assert!(console.text_subject().is_some());
    let off = Wifi {
        enabled: false,
        ..wifi(&[])
    };
    console.wifi(off);
    assert_eq!(console.text_subject(), None);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Wifi));
    console.wait(ACCEPT_SWALLOW_MS);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Network(Command::SetWifi(true))]
    );
    Ok(())
}

#[test]
fn the_spinner_of_a_join_does_not_flash() -> NetworkResult {
    let cafe = network("Cafe", Security::Open, Some(Signal::Fair))?;
    let mut console = Console::on_networks(wifi(std::slice::from_ref(&cafe)))?;
    console.focus_setting(SettingsRow::Network(0));
    console.press(Action::Accept);
    let command = Command::Join {
        network: cafe.id,
        passphrase: None,
    };
    console.network_event(wireless::Event::Refused(command, Refusal::OutOfRange));
    console.wait(SPINNER_MINIMUM_MS - 1);
    assert_eq!(console.network_dialog(), Some(Confirm::Joining));
    console.wait(1);
    assert_eq!(console.network_dialog(), Some(Confirm::JoinFailed));
    assert_eq!(console.shell.sound(), Some(Sound::Error));
    assert_eq!(console.press(Action::Accept), [], "A was for Cancel");
    Ok(())
}

#[test]
fn a_network_in_use_found_by_its_name_is_not_joined_again() -> NetworkResult {
    let home = known("Home", Some(Signal::Good))?;
    let mut in_use = wifi(std::slice::from_ref(&home));
    in_use.connection = Some(wireless::Connection {
        network: home.id.clone(),
        link: Link::Connected,
    });
    let mut console = Console::on_networks(in_use)?;
    console.focus_setting(SettingsRow::OtherNetwork);
    console.press(Action::Accept);
    console.type_text("Home");
    let found = console.join_event(wireless::Event::Found {
        ssid: home.id.ssid.clone(),
        network: Some(home.id),
    });
    assert_eq!(found, [SCAN]);
    assert_eq!(console.network_dialog(), None);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Network(0)));
    Ok(())
}

#[test]
fn a_network_joined_by_its_name_gets_a_row_and_the_focus() -> NetworkResult {
    let attic = network("Attic", Security::Open, Some(Signal::Good))?;
    let mut console = Console::on_networks(wifi(&[secured("Home")?]))?;
    console.focus_setting(SettingsRow::OtherNetwork);
    console.press(Action::Accept);
    console.type_text("Attic");
    let found = console.join_event(wireless::Event::Found {
        ssid: attic.id.ssid.clone(),
        network: Some(attic.id.clone()),
    });
    assert_eq!(found, [join_command(&attic, None)?]);
    console.is_joined(wifi(&[attic.clone(), secured("Home")?]), &attic);
    assert_eq!(
        console.listed(),
        [
            ("Home".into(), Standing::New),
            ("Attic".into(), Standing::Connected)
        ]
    );
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Network(1)));
    Ok(())
}

#[test]
fn known_networks_out_of_range_do_not_prolong_the_search() -> NetworkResult {
    let mut console = Console::on_networks(wifi(&[known("Home", None)?]))?;
    console.focus_setting(SettingsRow::OtherNetwork);
    assert_eq!(console.shell.network_search(), Some(Search::Searching));
    console.wait(SEARCH_MS);
    assert_eq!(console.shell.network_search(), Some(Search::NothingInRange));
    console.press(Action::Up);
    assert_eq!(console.listed(), [("Home".into(), Standing::OutOfRange)]);
    Ok(())
}

#[test]
fn an_adapter_removed_closes_what_its_networks_opened() -> NetworkResult {
    let home = known("Home", Some(Signal::Good))?;
    let removed = || {
        wireless::Event::State(Some(State {
            wifi: None,
            wired: Some(Wired {
                enabled: false,
                link: WiredLink::Unplugged,
            }),
        }))
    };
    // Its page, then a join, then the question before it is forgotten.
    for presses in [
        &[Action::Accept][..],
        &[Action::Accept, Action::Accept],
        &[Action::Accept, Action::Down, Action::Accept],
    ] {
        let mut console = Console::on_networks(wifi(std::slice::from_ref(&home)))?;
        console.focus_setting(SettingsRow::Network(0));
        for &action in presses {
            console.press(action);
        }
        console.network_event(removed());
        assert_eq!(console.network_dialog(), None, "{presses:?}");
        assert_eq!(console.place(), (Section::Network, Place::Rows));
        let row = console.shell.settings_row();
        assert_eq!(row, Some(SettingsRow::WiredConnection));
    }
    Ok(())
}

#[test]
fn a_wrong_password_under_quick_access_is_asked_again() -> NetworkResult {
    let home = secured("Home")?;
    let in_range = wifi(std::slice::from_ref(&home));
    let mut console = Console::on_networks(in_range.clone())?;
    console.focus_setting(SettingsRow::Network(0));
    console.press(Action::Accept);
    console.type_text(PASSWORD);
    console.press(Action::Quick);
    console.join_fails(in_range, &home, wireless::Failure::WrongPassphrase);
    assert_eq!(console.text_subject(), Some(TextSubject::WrongPassword));
    Ok(())
}

const KEYPAD: &str = "keypad";

fn switch_bluetooth(on: bool) -> Effect {
    bluetooth_command(bluetooth::Command::SetPower(on))
}

fn switch_wifi(on: bool) -> Effect {
    Effect::Network(Command::SetWifi(on))
}

fn keyboard(name: &str) -> bluetooth::Device {
    bluetooth::Device {
        kind: bluetooth::Kind::Keyboard,
        ..gamepad(name)
    }
}

fn headphones(name: &str) -> bluetooth::Device {
    bluetooth::Device {
        kind: bluetooth::Kind::Audio,
        ..trusted(name)
    }
}

fn trusted(name: &str) -> bluetooth::Device {
    bluetooth::Device {
        trusted: true,
        ..gamepad(name)
    }
}

fn pair(name: &str) -> Effect {
    bluetooth_command(bluetooth::Command::Pair(DeviceId(name.into())))
}

fn cancel_pairing(name: &str) -> Effect {
    bluetooth_command(bluetooth::Command::CancelPairing(DeviceId(name.into())))
}

const STOP_SEARCH: Effect = Effect::Bluetooth(bluetooth::Command::StopSearch);

impl Console {
    /// Settings, on the rows of `section`, with a Bluetooth adapter.
    fn with_bluetooth(section: Section) -> Result<Self, InvalidGameId> {
        let mut console = Self::new(1)?;
        console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::On));
        console.open_settings();
        console.open_section(section);
        Ok(console)
    }

    /// The page that pairs, with these devices found.
    fn on_pairing(found: Vec<bluetooth::Device>) -> Result<Self, InvalidGameId> {
        let mut console = Self::with_bluetooth(Section::Controllers)?;
        console.focus_setting(SettingsRow::PairController);
        assert_eq!(
            console.press(Action::Accept),
            [bluetooth_command(bluetooth::Command::StartSearch)]
        );
        console.bluetooth(bluetooth::Event::Found(found));
        Ok(console)
    }

    fn pairing_ends(&mut self, name: &str, result: Result<(), bluetooth::Failure>) -> Vec<Effect> {
        self.bluetooth(bluetooth::Event::PairingEnded {
            device: DeviceId(name.into()),
            result,
        })
    }

    fn found(&self) -> Vec<(&str, Pairable)> {
        let found = self.shell.found_devices();
        found
            .map(|(device, state)| (device.name.as_str(), state))
            .collect()
    }

    fn settings_dialog(&self) -> Option<Confirm> {
        self.shell.settings_dialog()
    }
}

#[test]
fn a_controller_is_paired_from_settings_and_its_row_takes_the_focus() -> TestResult {
    let mut console = Console::on_pairing(vec![gamepad(GAMEPAD), keyboard(KEYPAD)])?;
    assert_eq!(console.place().1, Place::Pairing);
    assert_eq!(console.press(Action::Accept), [pair(GAMEPAD)]);
    assert_eq!(
        console.found(),
        [(GAMEPAD, Pairable::Connecting), (KEYPAD, Pairable::Waits)]
    );
    console.press(Action::Accept);
    let connecting = (&NoticeKind::DeviceConnecting, Subject::Console);
    assert_eq!(console.notice_kinds(), [connecting]);
    console.press(Action::Down);
    console.press(Action::Accept);
    let waits = (&NoticeKind::WaitForDevice, Subject::Console);
    assert_eq!(console.notice_kinds(), [waits]);

    console.bluetooth(bluetooth::Event::Paired(vec![
        trusted("another gamepad"),
        trusted(GAMEPAD),
    ]));
    assert_eq!(console.pairing_ends(GAMEPAD, Ok(())), [STOP_SEARCH]);
    assert_eq!(console.place().1, Place::Rows);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Device(1)));
    Ok(())
}

#[test]
fn a_device_that_cannot_be_paired_can_be_tried_again() -> TestResult {
    let mut console = Console::on_pairing(vec![gamepad(GAMEPAD), keyboard(KEYPAD)])?;
    console.press(Action::Accept);
    console.pairing_ends(GAMEPAD, Err(bluetooth::Failure::NoAnswer));
    assert_eq!(
        console.found(),
        [(GAMEPAD, Pairable::Failed), (KEYPAD, Pairable::Ready)]
    );
    assert_eq!(console.shell.pairing_hint(), Some(PairingHint::TryAgain));
    console.wait(ACCEPT_SWALLOW_MS);
    assert_eq!(console.press(Action::Accept), [pair(GAMEPAD)]);
    assert_eq!(console.shell.pairing_hint(), Some(PairingHint::Searching));
    assert_eq!(
        console.press(Action::Back),
        [cancel_pairing(GAMEPAD), STOP_SEARCH]
    );
    assert_eq!(console.place().1, Place::Rows);
    Ok(())
}

#[test]
fn the_page_that_pairs_tells_when_it_finds_nothing_and_why() -> TestResult {
    let mut console = Console::on_pairing(Vec::new())?;
    assert_eq!(console.shell.pairing_hint(), Some(PairingHint::Searching));
    console.wait(NOTHING_FOUND_MS);
    assert_eq!(
        console.shell.pairing_hint(),
        Some(PairingHint::NothingFound)
    );
    console.bluetooth(bluetooth::Event::Found(vec![gamepad(GAMEPAD)]));
    assert_eq!(console.shell.pairing_hint(), Some(PairingHint::Searching));
    console.bluetooth(bluetooth::Event::SearchFailed(bluetooth::Failure::Blocked));
    assert_eq!(console.shell.pairing_hint(), Some(PairingHint::Blocked));
    console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::Absent));
    assert_eq!(console.place().1, Place::Rows);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Vibration));
    Ok(())
}

#[test]
fn the_focus_of_the_devices_found_follows_its_device() -> TestResult {
    let mut console = Console::on_pairing(vec![gamepad("b"), gamepad("c")])?;
    let found = |console: &mut Console, names: &[&str]| {
        let found = names.iter().map(|name| gamepad(name)).collect();
        console.bluetooth(bluetooth::Event::Found(found));
        console.shell.focused_found()
    };
    assert_eq!(found(&mut console, &["a", "b", "c"]), Some(1));
    assert_eq!(found(&mut console, &["a", "c"]), Some(1));
    // A was for the device that went.
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(found(&mut console, &["a"]), Some(0));
    assert_eq!(found(&mut console, &[]), None);
    Ok(())
}

#[test]
fn a_pairing_asks_for_its_code() -> TestResult {
    let code = || bluetooth::Code::new("042042");
    let asked = |device: bluetooth::Device| match device.kind {
        bluetooth::Kind::Keyboard => bluetooth::Event::ShowCode {
            device,
            code: code(),
        },
        _ => bluetooth::Event::Confirm {
            device,
            code: code(),
        },
    };
    let start = |device: bluetooth::Device| -> Result<Console, InvalidGameId> {
        let mut console = Console::on_pairing(vec![device.clone()])?;
        console.press(Action::Accept);
        console.bluetooth(asked(device));
        console.wait(ACCEPT_SWALLOW_MS);
        Ok(console)
    };

    let mut console = start(gamepad(GAMEPAD))?;
    assert_eq!(console.settings_dialog(), Some(Confirm::CompareCode));
    let shown = console.shell.pairing_code();
    assert_eq!(
        shown.map(|(device, code)| (device.name.as_str(), code.as_str())),
        Some((GAMEPAD, "042042"))
    );
    console.press(Action::Right);
    let confirm = bluetooth::Command::Confirm(DeviceId(GAMEPAD.into()));
    assert_eq!(console.press(Action::Accept), [bluetooth_command(confirm)]);
    assert_eq!(console.settings_dialog(), None);
    assert_eq!(console.found(), [(GAMEPAD, Pairable::Connecting)]);

    let mut console = start(gamepad(GAMEPAD))?;
    assert_eq!(console.press(Action::Accept), [cancel_pairing(GAMEPAD)]);
    console.pairing_ends(GAMEPAD, Err(bluetooth::Failure::Cancelled));
    assert_eq!(console.found(), [(GAMEPAD, Pairable::Ready)]);

    let mut console = start(keyboard(KEYPAD))?;
    assert_eq!(console.settings_dialog(), Some(Confirm::TypeCode));
    console.bluetooth(bluetooth::Event::CodeWithdrawn);
    assert_eq!(console.settings_dialog(), None);
    assert_eq!(console.found(), [(KEYPAD, Pairable::Connecting)]);

    let mut console = start(keyboard(KEYPAD))?;
    assert_eq!(console.press(Action::Back), [cancel_pairing(KEYPAD)]);
    assert_eq!(console.place().1, Place::Pairing);
    Ok(())
}

#[test]
fn the_sound_settings_change_the_volume_as_quick_access_does() -> TestResult {
    let volume = |percent| Volume {
        percent,
        muted: false,
    };
    let mut console = Console::new(3)?;
    console.input(Input::Volume(Some(volume(95))));
    console.open_settings();
    console.open_section(Section::Sound);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Volume));
    assert_eq!(
        console.press(Action::Right),
        [Effect::SetVolume(volume(100))]
    );
    console.input(Input::Volume(Some(volume(100))));
    assert_eq!(
        console.press(Action::Right),
        [Effect::Boundary(Some(Direction::Right))]
    );
    Ok(())
}

#[test]
fn a_new_sound_output_is_told() -> TestResult {
    let mut console = Console::new(1)?;
    console.input(Input::SoundOutput(SoundOutput::Speakers));
    console.wait(SETTLE_MS);
    assert_eq!(console.notice_kinds(), []);
    let headphones = SoundOutput::Device("WH-1000XM5".to_owned());
    console.input(Input::SoundOutput(headphones.clone()));
    console.wait(SETTLE_MS);
    assert_eq!(
        console.notice_kinds(),
        [(&NoticeKind::SoundOn(headphones), Subject::Sound)]
    );
    Ok(())
}

#[test]
fn the_sound_of_a_display_that_comes_back_at_the_wake_is_not_told() -> TestResult {
    let mut console = Console::new(1)?;
    console.input(Input::SoundOutput(SoundOutput::Display(None)));
    console.wait(SETTLE_MS);
    console.input(Input::GoingToSleep);
    console.input(Input::SoundOutput(SoundOutput::Speakers));
    console.wait(10 * SETTLE_MS);
    console.input(Input::Woke);
    console.input(Input::Tick);
    console.input(Input::SoundOutput(SoundOutput::Display(None)));
    console.wait(SETTLE_MS);
    assert_eq!(console.notice_kinds(), []);
    Ok(())
}

#[test]
fn a_paired_device_is_forgotten_from_its_page() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Controllers)?;
    console.bluetooth(bluetooth::Event::Paired(vec![
        trusted("a"),
        trusted("b"),
        gamepad("one that automatic pairing has yet to keep"),
    ]));
    assert_eq!(console.shell.paired_devices().count(), 2);
    console.focus_setting(SettingsRow::Device(1));
    console.press(Action::Accept);
    assert_eq!(console.place().1, Place::Controller(ControllerRow::Forget));
    console.press(Action::Accept);
    assert_eq!(console.settings_dialog(), Some(Confirm::ForgetDevice));
    console.press(Action::Right);
    let forget = bluetooth::Command::Forget(DeviceId("b".into()));
    assert_eq!(console.press(Action::Accept), [bluetooth_command(forget)]);
    assert_eq!(console.place().1, Place::Rows);
    console.bluetooth(bluetooth::Event::ForgetFailed {
        device: DeviceId("b".into()),
        failure: bluetooth::Failure::Other,
    });
    assert!(
        console
            .notice_kinds()
            .contains(&(&NoticeKind::DeviceNotForgotten, Subject::Console))
    );
    Ok(())
}

#[test]
fn the_page_of_a_device_follows_it_and_closes_with_it() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Controllers)?;
    console.bluetooth(bluetooth::Event::Paired(vec![trusted("b")]));
    console.focus_setting(SettingsRow::Device(0));
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.bluetooth(bluetooth::Event::Paired(vec![trusted("a"), trusted("b")]));
    let focused = console.shell.focused_device();
    assert_eq!(focused.map(|device| device.name.as_str()), Some("b"));
    assert_eq!(console.settings_dialog(), Some(Confirm::ForgetDevice));
    console.bluetooth(bluetooth::Event::Paired(vec![trusted("a")]));
    assert_eq!(console.settings_dialog(), None);
    assert_eq!(console.place().1, Place::Rows);
    Ok(())
}

#[test]
fn headphones_are_paired_from_the_sound_section() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Sound)?;
    console.focus_setting(SettingsRow::PairHeadphones);
    console.press(Action::Accept);
    let found = vec![gamepad(GAMEPAD), headphones("b")];
    console.bluetooth(bluetooth::Event::Found(found));
    assert_eq!(console.found(), [("b", Pairable::Ready)]);
    assert_eq!(console.press(Action::Accept), [pair("b")]);
    console.bluetooth(bluetooth::Event::Paired(vec![
        headphones("a"),
        trusted(GAMEPAD),
        headphones("b"),
    ]));
    assert_eq!(console.pairing_ends("b", Ok(())), [STOP_SEARCH]);
    assert_eq!(console.place(), (Section::Sound, Place::Rows));
    let row = console.shell.settings_row();
    assert_eq!(row, Some(SettingsRow::Headphones(1)));
    assert_eq!(console.shell.paired_devices().count(), 1);
    Ok(())
}

#[test]
fn headphones_are_forgotten_from_their_page() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Sound)?;
    console.bluetooth(bluetooth::Event::Paired(vec![headphones("b")]));
    console.focus_setting(SettingsRow::Headphones(0));
    console.press(Action::Accept);
    assert_eq!(console.shell.controller_rows(), [ControllerRow::Forget]);
    console.bluetooth(bluetooth::Event::Paired(vec![
        headphones("a"),
        headphones("b"),
    ]));
    console.press(Action::Accept);
    assert_eq!(console.settings_dialog(), Some(Confirm::ForgetDevice));
    console.press(Action::Right);
    let forget = bluetooth::Command::Forget(DeviceId("b".into()));
    assert_eq!(console.press(Action::Accept), [bluetooth_command(forget)]);
    assert_eq!(console.place(), (Section::Sound, Place::Rows));
    console.bluetooth(bluetooth::Event::Paired(vec![headphones("a")]));
    let row = console.shell.settings_row();
    assert_eq!(row, Some(SettingsRow::Headphones(0)));
    Ok(())
}

#[test]
fn each_section_follows_its_own_device() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Controllers)?;
    let paired = |console: &mut Console, devices| {
        console.bluetooth(bluetooth::Event::Paired(devices));
    };
    paired(&mut console, vec![trusted("pad"), headphones("b")]);
    console.focus_setting(SettingsRow::Device(0));
    console.press(Action::Back);
    console.press(Action::Up);
    console.press(Action::Right);
    console.focus_setting(SettingsRow::Headphones(0));
    console.press(Action::Accept);
    // The controller that went is not the page's.
    paired(&mut console, vec![headphones("a"), headphones("b")]);
    let focused = console.shell.focused_device();
    assert_eq!(focused.map(|device| device.name.as_str()), Some("b"));
    assert_eq!(console.place().1, Place::Controller(ControllerRow::Forget));
    paired(&mut console, vec![headphones("a")]);
    assert_eq!(console.place(), (Section::Sound, Place::Rows));

    // The section behind keeps its row too.
    paired(&mut console, vec![trusted("pad"), headphones("b")]);
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::Headphones(0))
    );
    console.press(Action::Back);
    console.press(Action::Down);
    console.press(Action::Right);
    paired(
        &mut console,
        vec![trusted("pad"), headphones("a"), headphones("b")],
    );
    console.press(Action::Back);
    console.press(Action::Up);
    console.press(Action::Right);
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::Headphones(1))
    );
    Ok(())
}

#[test]
fn a_paired_controller_shows_its_player_number() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Controllers)?;
    console.connect(1, Some(GAMEPAD));
    assert_eq!(console.shell.player_of(&trusted(GAMEPAD)), Some(1));
    assert_eq!(console.shell.player_of(&trusted("another")), None);
    Ok(())
}

impl Console {
    /// Controllers 1 and up to `count` are connected by cable, as players in
    /// the order of their ids, with the rows of Controllers open.
    fn with_players(count: u32) -> Result<Self, InvalidGameId> {
        let mut console = Self::new(1)?;
        for id in 1..=count {
            console.controller(ControllerEvent::Connected { id });
            console.controller(ControllerEvent::Player { id, number: id });
        }
        console.input(Input::Controller(ControllerEvent::Done));
        console.open_settings();
        console.open_section(Section::Controllers);
        Ok(console)
    }

    fn accept_on(&mut self, controller: u32) -> Vec<Effect> {
        let action = Action::Accept;
        let mut effects = self.input(Input::PressedOn { controller, action });
        effects.extend(self.input(Input::Released(action)));
        effects
    }

    /// Opens the test of the controller of the focused row.
    fn open_test(&mut self) -> Vec<Effect> {
        self.press(Action::Accept);
        assert_eq!(self.place().1, Place::Controller(ControllerRow::Test));
        let effects = self.press(Action::Accept);
        assert_eq!(self.place().1, Place::ControllerTest);
        effects
    }

    fn test_button(&mut self, button: TestButton, pressed: bool) -> Vec<Effect> {
        self.input(Input::Test(TestEvent::Button { button, pressed }))
    }

    fn ordered(&self) -> Vec<u32> {
        let taken = self.shell.new_order();
        taken.map(|controller| controller.id).collect()
    }
}

#[test]
fn a_controller_is_listed_once_and_keeps_the_focus_when_it_is_paired() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Controllers)?;
    console.connect(1, Some("b"));
    console.press(Action::Up);
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::Controller(0))
    );
    console.press(Action::Accept);
    assert_eq!(console.shell.controller_rows(), [ControllerRow::Test]);
    console.bluetooth(bluetooth::Event::Paired(vec![trusted("a"), trusted("b")]));
    assert_eq!(console.shell.unpaired_controllers().count(), 0);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::Device(1)));
    assert_eq!(console.place().1, Place::Controller(ControllerRow::Test));
    assert_eq!(
        console.shell.controller_rows(),
        [ControllerRow::Test, ControllerRow::Forget]
    );
    Ok(())
}

#[test]
fn a_paired_controller_that_disconnects_leaves_its_page_open_to_forget_it() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Controllers)?;
    console.bluetooth(bluetooth::Event::Paired(vec![trusted("a")]));
    console.connect(1, Some("a"));
    console.focus_setting(SettingsRow::Device(0));
    assert_eq!(console.open_test(), [Effect::StartTest(1)]);
    assert_eq!(console.disconnect(1), [Effect::StopTest]);
    assert_eq!(console.place().1, Place::Controller(ControllerRow::Forget));
    assert_eq!(console.shell.controller_rows(), [ControllerRow::Forget]);
    Ok(())
}

#[test]
fn the_page_of_a_controller_closes_when_it_goes() -> TestResult {
    let mut console = Console::with_players(2)?;
    console.press(Action::Down);
    assert_eq!(console.open_test(), [Effect::StartTest(2)]);
    console.disconnect(1);
    assert_eq!(console.place().1, Place::ControllerTest);
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::Controller(0))
    );
    assert_eq!(console.disconnect(2), [Effect::StopTest]);
    assert_eq!(console.place().1, Place::Rows);
    Ok(())
}

#[test]
fn the_test_shows_what_the_controller_reports() -> TestResult {
    let mut console = Console::with_players(1)?;
    assert_eq!(console.open_test(), [Effect::StartTest(1)]);
    for button in [TestButton::South, TestButton::DpadUp, TestButton::L3] {
        assert_eq!(console.test_button(button, true), []);
    }
    console.test_button(TestButton::L3, false);
    console.input(Input::Test(TestEvent::Axis {
        axis: TestAxis::L2,
        value: 40,
    }));
    let test = console.shell.controller_test();
    let holds = |button| test.is_some_and(|test| test.holds(button));
    assert!(holds(TestButton::South) && holds(TestButton::DpadUp));
    assert!(!holds(TestButton::L3));
    assert_eq!(test.map(|test| test.axis(TestAxis::L2)), Some(40));
    assert_eq!(console.place().1, Place::ControllerTest);
    Ok(())
}

#[test]
fn a_native_program_is_told_the_settings_of_the_console_and_who_plays() -> TestResult {
    let mut console = Console::with_players(2)?;
    console.input(Input::Language(french()));
    console.input(Input::Marks(ButtonMarks::Nintendo));
    console.input(Input::ConfirmsRight(true));
    console
        .shell
        .profiles
        .set_default_name("Joueur %1".to_owned());
    assert_eq!(
        console.shell.program_settings(),
        ProgramSettings {
            language: "fr",
            interface_size: "standard",
            reduced_motion: false,
            controller: ControllerHints {
                marks: ButtonMarks::Nintendo,
                confirms_right: true,
            },
            player: "Joueur 1".to_owned(),
        }
    );
    Ok(())
}

#[test]
fn a_controller_with_other_buttons_is_told_once() -> TestResult {
    let mut console = Console::new(1)?;
    for (input, told) in [
        (Input::Marks(ButtonMarks::Nintendo), true),
        (Input::Marks(ButtonMarks::Nintendo), false),
        (Input::ConfirmsRight(true), true),
        (Input::ConfirmsRight(true), false),
    ] {
        let effects = console.input(input);
        assert_eq!(effects.contains(&Effect::TellController), told);
    }
    Ok(())
}

#[test]
fn the_button_that_goes_back_on_the_controller_leaves_its_test() -> TestResult {
    for (right, confirms, back) in [
        (false, TestButton::South, TestButton::East),
        (true, TestButton::East, TestButton::South),
    ] {
        let mut console = Console::with_players(1)?;
        console.open_test();
        console.input(Input::Test(TestEvent::ConfirmsRight(right)));
        assert_eq!(console.test_button(confirms, true), []);
        assert_eq!(console.place().1, Place::ControllerTest);
        assert_eq!(console.test_button(back, true), [Effect::StopTest]);
        assert_eq!(console.place().1, Place::Controller(ControllerRow::Test));
    }
    Ok(())
}

#[test]
fn the_test_stops_under_the_menu_and_starts_again() -> TestResult {
    let mut console = Console::with_players(1)?;
    console.open_test();
    console.test_button(TestButton::North, true);
    let effects = console.press(Action::Quick);
    assert!(effects.contains(&Effect::StopTest), "{effects:?}");
    let effects = console.press(Action::Back);
    assert!(effects.contains(&Effect::StartTest(1)), "{effects:?}");
    let test = console.shell.controller_test();
    assert!(test.is_some_and(|test| !test.holds(TestButton::North)));
    Ok(())
}

#[test]
fn a_test_that_the_compositor_ends_says_so() -> TestResult {
    let mut console = Console::with_players(1)?;
    console.open_test();
    console.input(Input::Test(TestEvent::Ended));
    assert_eq!(console.place().1, Place::Controller(ControllerRow::Test));
    let notices = console.notice_kinds();
    assert!(notices.contains(&(&NoticeKind::TestFailed, Subject::Console)));
    console.press(Action::Accept);
    assert_eq!(console.place().1, Place::Controller(ControllerRow::Test));
    Ok(())
}

#[test]
fn a_stick_that_trembles_at_rest_lets_the_screen_go_dark() -> Result<(), Box<dyn std::error::Error>>
{
    let mut console = left_alone()?;
    console.connect(1, None);
    console.open_settings();
    console.open_section(Section::Controllers);
    console.open_test();
    let lit = |console: &mut Console, value| {
        console.input(Input::Test(TestEvent::Axis {
            axis: TestAxis::LeftX,
            value,
        }));
        !console.shell.idle.is_idle()
    };
    while lit(&mut console, 3) {
        let deadline = console.shell.next_deadline_ms();
        console.now = deadline.ok_or("the screen goes dark in the end")?;
        console.input(Input::Tick);
    }
    assert!(lit(&mut console, -100));
    Ok(())
}

#[test]
fn buttons_are_not_tested_over_an_open_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.connect(1, None);
    console.suspend(0, UNIT);
    console.open_settings();
    console.open_section(Section::Controllers);
    console.press(Action::Accept);
    assert_eq!(console.shell.blocked_by(), Some((0, false)));
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.place().1, Place::Controller(ControllerRow::Test));
    let notices = console.notice_kinds();
    assert!(notices.contains(&(&NoticeKind::CloseToTest, Subject::Game(0))));
    Ok(())
}

#[test]
fn a_on_each_controller_puts_the_players_in_order() -> TestResult {
    let mut console = Console::with_players(3)?;
    console.focus_setting(SettingsRow::PlayerOrder);
    console.accept_on(1);
    assert_eq!(console.place().1, Place::PlayerOrder);
    assert_eq!((console.shell.order_len(), console.ordered()), (3, vec![]));
    // A keyboard is no player.
    console.press(Action::Accept);
    let mut press = |controller| {
        let action = Action::Accept;
        let effects = console.input(Input::PressedOn { controller, action });
        let sound = console.shell.sound();
        console.input(Input::Released(action));
        (effects, sound, console.ordered())
    };
    assert_eq!(press(3), (vec![], Some(Sound::Accept), vec![3]));
    assert_eq!(press(3), (vec![], None, vec![3]));
    assert_eq!(press(1), (vec![], Some(Sound::Accept), vec![3, 1]));
    let order = Effect::SetPlayerOrder(vec![3, 1, 2]);
    assert_eq!(press(2), (vec![order], Some(Sound::Accept), vec![]));
    assert_eq!(console.place().1, Place::Rows);
    // The one of a player who had not seen the end.
    console.accept_on(1);
    assert_eq!(console.place().1, Place::Rows);
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::PlayerOrder));
    Ok(())
}

#[test]
fn an_order_left_before_its_end_changes_nothing() -> TestResult {
    let mut console = Console::with_players(2)?;
    console.focus_setting(SettingsRow::PlayerOrder);
    console.accept_on(1);
    console.accept_on(2);
    assert_eq!(console.press(Action::Back), []);
    assert_eq!(console.place().1, Place::Rows);
    console.accept_on(1);
    assert_eq!((console.shell.order_len(), console.ordered()), (2, vec![]));
    console.disconnect(2);
    assert_eq!(console.place().1, Place::Rows);
    assert!(
        !console
            .shell
            .settings_rows()
            .contains(&SettingsRow::PlayerOrder)
    );
    Ok(())
}

#[test]
fn airplane_mode_turns_the_radios_off_and_back_on() -> NetworkResult {
    let mut console = Console::on_networks(wifi(&[]))?;
    console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::On));
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::AirplaneMode)
    );
    assert_eq!(
        console.press(Action::Accept),
        [
            Effect::StoreSettings,
            Effect::StoreSettings,
            switch_wifi(false),
            switch_bluetooth(false)
        ]
    );
    console.wifi(Wifi {
        enabled: false,
        ..wifi(&[])
    });
    assert!(console.shell.airplane_mode());
    assert_eq!(
        console.press(Action::Accept),
        [
            Effect::StoreSettings,
            switch_wifi(true),
            switch_bluetooth(true)
        ]
    );
    Ok(())
}

#[test]
fn a_radio_that_airplane_mode_found_off_stays_off_after_it() -> NetworkResult {
    let off = Wifi {
        enabled: false,
        ..wifi(&[])
    };
    let mut console = Console::on_networks(off.clone())?;
    assert_eq!(console.press(Action::Accept), [Effect::StoreSettings]);
    assert_eq!(console.press(Action::Accept), [Effect::StoreSettings]);

    // A Wi-Fi adapter that comes later turns off with the mode on.
    console.press(Action::Accept);
    let effects = console.wifi(wifi(&[]));
    assert!(effects.contains(&switch_wifi(false)), "{effects:?}");
    assert_eq!(console.wifi(wifi(&[])), [], "it was asked");
    Ok(())
}

#[test]
fn airplane_mode_switched_again_before_wifi_answers_keeps_its_promise() -> NetworkResult {
    let mut console = Console::on_networks(wifi(&[]))?;
    let off = Wifi {
        enabled: false,
        ..wifi(&[])
    };
    console.press(Action::Accept);
    let effects = console.press(Action::Accept);
    assert_eq!(effects, [Effect::StoreSettings, switch_wifi(true)]);
    let effects = console.press(Action::Accept);
    assert!(effects.contains(&switch_wifi(false)), "{effects:?}");
    console.wifi(off);
    let effects = console.press(Action::Accept);
    assert_eq!(effects, [Effect::StoreSettings, switch_wifi(true)]);
    Ok(())
}

#[test]
fn wifi_comes_back_after_airplane_mode_once_it_can_be_asked() -> NetworkResult {
    let mut console = Console::on_networks(wifi(&[]))?;
    console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::On));
    let off = Wifi {
        enabled: false,
        ..wifi(&[])
    };
    console.press(Action::Accept);
    console.wifi(off.clone());
    console.network_event(wireless::Event::State(None));
    let effects = console.press(Action::Accept);
    assert!(!effects.contains(&switch_wifi(true)), "{effects:?}");
    let effects = console.wifi(off.clone());
    assert!(effects.contains(&switch_wifi(true)), "{effects:?}");
    assert_eq!(console.wifi(off), [], "it was asked");
    Ok(())
}

#[test]
fn wifi_turned_off_by_the_player_stays_off_after_airplane_mode() -> NetworkResult {
    let mut console = Console::on_networks(wifi(&[]))?;
    let off = Wifi {
        enabled: false,
        ..wifi(&[])
    };
    console.press(Action::Accept);
    console.wifi(off.clone());
    console.focus_setting(SettingsRow::Wifi);
    console.press(Action::Accept);
    console.wifi(wifi(&[]));
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StoreSettings, switch_wifi(false)]
    );
    console.wifi(off);
    while console.shell.settings_row() != Some(SettingsRow::AirplaneMode) {
        console.press(Action::Up);
    }
    assert_eq!(console.press(Action::Accept), [Effect::StoreSettings]);
    Ok(())
}

#[test]
fn each_radio_turns_back_on_in_airplane_mode() -> NetworkResult {
    let mut console = Console::on_networks(wifi(&[]))?;
    console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::On));
    console.press(Action::Accept);
    let off = Wifi {
        enabled: false,
        ..wifi(&[])
    };
    console.wifi(off.clone());
    console.focus_setting(SettingsRow::Bluetooth);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StoreSettings, switch_bluetooth(true)]
    );
    console.focus_setting(SettingsRow::Wifi);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StoreSettings, switch_wifi(true)]
    );
    let scan = Effect::Network(Command::Scan(true));
    assert_eq!(console.wifi(wifi(&[])), [scan]);
    while console.shell.settings_row() != Some(SettingsRow::AirplaneMode) {
        console.press(Action::Up);
    }
    assert_eq!(console.press(Action::Accept), [Effect::StoreSettings]);
    Ok(())
}

#[test]
fn airplane_mode_leaves_bluetooth_to_the_controller_in_use() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Network)?;
    console.connect(1, Some(GAMEPAD));
    console.controller(ControllerEvent::Active { id: 1 });
    assert_eq!(console.press(Action::Accept), [Effect::StoreSettings]);
    assert!(console.shell.bluetooth_wanted());
    console.focus_setting(SettingsRow::Bluetooth);
    console.press(Action::Accept);
    assert!(console.shell.bluetooth_wanted());
    assert!(
        console
            .notice_kinds()
            .contains(&(&NoticeKind::BluetoothNeeded, Subject::Console))
    );
    Ok(())
}

#[test]
fn bluetooth_comes_back_on_when_nothing_else_can_drive_the_console() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Network)?;
    console.press(Action::Accept);
    assert!(!console.shell.bluetooth_wanted());
    let effects = console.unplug_keyboard();
    assert!(effects.contains(&switch_bluetooth(true)), "{effects:?}");
    assert!(console.shell.airplane_mode());
    Ok(())
}

#[test]
fn airplane_mode_outlives_the_shell() -> TestResult {
    let mut settings = attended();
    settings.preferences.airplane = Some(AirplaneMode {
        wifi: false,
        restores_wifi: true,
        bluetooth: false,
    });
    let mut console = Console::with(ready(Shell::new(settings), library(1)?, players(1)));
    assert_eq!(
        console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::Off)),
        [switch_bluetooth(false)]
    );
    assert_eq!(
        console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::On)),
        [],
        "it was asked"
    );
    Ok(())
}

#[test]
fn no_controller_is_paired_with_bluetooth_off() -> TestResult {
    let mut console = Console::with_bluetooth(Section::Network)?;
    console.bluetooth(bluetooth::Event::Paired(vec![trusted(GAMEPAD)]));
    console.press(Action::Accept);
    console.press(Action::Back);
    console.press(Action::Up);
    console.press(Action::Right);
    console.focus_setting(SettingsRow::PairController);
    console.press(Action::Accept);
    assert_eq!(console.place().1, Place::Rows);
    assert!(
        console
            .notice_kinds()
            .contains(&(&NoticeKind::BluetoothOff, Subject::Console))
    );
    assert!(
        !console.press(Action::Down).is_empty(),
        "no device is listed"
    );
    Ok(())
}

#[test]
fn quick_access_switches_airplane_mode_on_a_handheld() -> TestResult {
    let mut console = Console::new(1)?;
    let offered = |console: &Console| {
        let entries = console.shell.menu_entries();
        entries.contains(&MenuEntry::AirplaneMode)
    };
    console.input(battery(60, Charge::Discharging, Warning::None));
    console.press(Action::Quick);
    assert!(!offered(&console), "no radio");
    console.bluetooth(bluetooth::Event::Adapter(bluetooth::Adapter::On));
    assert!(offered(&console));
    while console.shell.menu_entry() != Some(MenuEntry::AirplaneMode) {
        console.press(Action::Down);
    }
    assert_eq!(
        console.press(Action::Accept),
        [Effect::StoreSettings, switch_bluetooth(false)]
    );
    console.input(Input::Battery(None));
    assert!(!offered(&console), "a console that stays plugged in");
    Ok(())
}

#[test]
fn nothing_surrounds_a_picture_that_fills_the_screen() -> TestResult {
    let mut console = Console::new(3)?;
    console.open_settings();
    console.open_section(Section::Display);
    console.focus_setting(SettingsRow::FillScreen);
    assert!(
        console
            .shell
            .settings_rows()
            .contains(&SettingsRow::Surround)
    );
    console.press(Action::Accept);
    assert!(
        !console
            .shell
            .settings_rows()
            .contains(&SettingsRow::Surround)
    );
    assert_eq!(console.shell.settings_row(), Some(SettingsRow::FillScreen));
    Ok(())
}

const DRIVE: GamesDriveId = GamesDriveId::from_bytes([1; 16]);
/// The game on it, in [`with_a_drive`].
const ON_DRIVE: usize = 19;
const OTHER_DRIVE: GamesDriveId = GamesDriveId::from_bytes([2; 16]);

fn known_drive(id: GamesDriveId, connected: bool) -> GamesDrive {
    GamesDrive {
        id,
        model: "Backup".into(),
        size: 2_000_000_000_000,
        connected,
    }
}

fn games_disk(name: &str) -> Disk {
    Disk {
        name: name.into(),
        model: Some("Backup".into()),
        size: 2_000_000_000_000,
        drive: format!("Backup_{name}"),
    }
}

/// A partition for games on `sda`.
fn partition(id: GamesDriveId, is_removable: bool) -> GamesPartition {
    GamesPartition {
        id,
        at: Some("/run/media/games".into()),
        is_damaged: false,
        disk: "sda".into(),
        is_removable,
    }
}

/// Game `index`, on a drive, whose files are within reach or not.
fn on_drive(index: usize, id: GamesDriveId, in_reach: bool) -> Result<Game, InvalidGameId> {
    let game = game(index)?;
    Ok(Game {
        place: GamesPlace::Drive(id),
        files: game.files.filter(|_| in_reach),
        ..game
    })
}

impl Console {
    fn drive(&mut self, report: DriveReport) -> Vec<Effect> {
        self.input(Input::Storage(storage::Report::Drive(report)))
    }

    /// What udisks2 finds of the drives for games.
    fn find_drives(&mut self, partitions: Vec<GamesPartition>, disks: &[&str]) -> Vec<Effect> {
        self.input(Input::GamesDrives(GamesDrives {
            partitions,
            disks: disks.iter().copied().map(games_disk).collect(),
        }))
    }

    /// [`DRIVE`] is connected, with its game.
    fn connect_drive(&mut self, is_removable: bool) -> TestResult {
        self.drive(DriveReport::Known(vec![known_drive(DRIVE, false)]));
        self.find_drives(vec![partition(DRIVE, is_removable)], &["sda"]);
        self.drive(DriveReport::Known(vec![known_drive(DRIVE, true)]));
        self.drive(DriveReport::Connected {
            id: DRIVE,
            games: vec![on_drive(ON_DRIVE, DRIVE, true)?],
        });
        Ok(())
    }

    /// The drives for games are taken away.
    fn disconnect_drive(&mut self) -> Vec<Effect> {
        let effects = self.find_drives(vec![], &[]);
        self.drive(DriveReport::Known(vec![known_drive(DRIVE, false)]));
        effects
    }

    /// Focuses a row of the Storage section, from its sections.
    fn focus_storage_row(&mut self, row: SettingsRow) {
        self.press(Action::Right);
        while self.shell.settings_row() != Some(row) {
            assert_eq!(self.press(Action::Down), [], "{row:?}");
        }
        assert_eq!(self.shell.settings_row(), Some(row));
    }

    fn settings_confirm(&self) -> Option<Confirm> {
        self.shell.settings_dialog()
    }
}

/// A game on [`DRIVE`], which is not connected, after others on the console.
fn with_a_drive() -> Result<Console, InvalidGameId> {
    let mut library = library(ON_DRIVE + 1)?;
    library.update(&on_drive(ON_DRIVE, DRIVE, false)?);
    Ok(Console::with(ready(
        Shell::new(attended()),
        library,
        players(1),
    )))
}

#[test]
fn a_disk_is_erased_after_a_question_then_takes_the_new_games() -> TestResult {
    let mut console = Console::new(1)?;
    console.find_drives(vec![], &["sda"]);
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::Disk(0));
    console.press(Action::Accept);
    assert_eq!(console.settings_confirm(), Some(Confirm::PrepareDrive));
    assert_eq!(console.shell.asked_disk(), Some(&games_disk("sda")));
    assert_eq!(console.press(Action::Accept), [], "Cancel has the focus");
    assert_eq!(console.settings_confirm(), None);

    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Storage(storage::Command::Prepare(games_disk(
            "sda"
        )))]
    );
    assert!(console.shell.writing());
    assert_eq!(
        console.find_drives(vec![partition(DRIVE, true)], &["sda"]),
        [],
        "its file system may not be finished"
    );
    assert_eq!(
        console.drive(DriveReport::Prepared),
        [Effect::Storage(storage::Command::Add {
            id: DRIVE,
            at: "/run/media/games".into(),
            model: "Backup".into(),
            size: 2_000_000_000_000,
        })]
    );
    assert_eq!(
        console.drive(DriveReport::Known(vec![known_drive(DRIVE, false)])),
        [Effect::Storage(storage::Command::Connect {
            id: DRIVE,
            at: "/run/media/games".into(),
        })]
    );
    console.drive(DriveReport::Known(vec![known_drive(DRIVE, true)]));
    assert_eq!(
        console.drive(DriveReport::Connected {
            id: DRIVE,
            games: vec![],
        }),
        [
            Effect::StoreSettings,
            Effect::ReadFreeSpace,
            Effect::MapNotices,
        ]
    );
    assert_eq!(console.kinds(), [NoticeKind::DriveReady]);
    assert!(!console.shell.writing());
    assert_eq!(console.shell.new_games_place(), GamesPlace::Drive(DRIVE));
    assert_eq!(
        console.shell.settings_row(),
        Some(SettingsRow::GamesDrive(0)),
        "the focus stays on the disk, now a drive"
    );
    assert_eq!(console.shell.preparable_disks(), Vec::<&Disk>::new());
    Ok(())
}

#[test]
fn a_disk_whose_file_system_never_comes_is_not_prepared() -> TestResult {
    let mut console = Console::new(1)?;
    console.find_drives(vec![partition(OTHER_DRIVE, true)], &["sda"]);
    assert!(console.shell.holds_foreign_games(&games_disk("sda")));
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::Disk(0));
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Accept);
    assert_eq!(
        console.drive(DriveReport::Prepared),
        [],
        "the library was asked about what it held before"
    );
    console.wait(30_000);
    assert_eq!(console.kinds(), [NoticeKind::DriveNotPrepared]);
    assert!(!console.shell.writing());
    Ok(())
}

#[test]
fn a_disk_that_goes_is_not_erased() -> TestResult {
    let mut console = Console::new(1)?;
    console.find_drives(vec![], &["sda", "sdb"]);
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::Disk(0));
    console.press(Action::Accept);
    console.press(Action::Right);
    console.find_drives(vec![], &["sdb"]);
    assert_eq!(console.settings_confirm(), None);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.settings_confirm(), None, "A was for the first one");
    Ok(())
}

#[test]
fn a_game_whose_drive_is_away_asks_for_it() -> TestResult {
    let mut console = with_a_drive()?;
    console.drive(DriveReport::Known(vec![known_drive(DRIVE, false)]));
    assert_eq!(
        console.shell.missing_drive(ON_DRIVE),
        Some(&known_drive(DRIVE, false))
    );
    assert!(!console.shell.is_removable(ON_DRIVE));
    console.focus_in_library(ON_DRIVE);
    console.settle();
    console.press(Action::Accept);
    assert_eq!(*console.screen(), home());
    assert_eq!(
        console.notices(),
        [(NoticeKind::ConnectDrive("Backup".into()), ON_DRIVE)]
    );

    console.connect_drive(true)?;
    assert_eq!(console.shell.missing_drive(ON_DRIVE), None);
    console.settle();
    console.press(Action::Accept);
    assert!(matches!(console.screen(), Screen::Launching { .. }));
    Ok(())
}

#[test]
fn a_drive_taken_away_ends_the_game_that_runs_from_it() -> TestResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    console.play(ON_DRIVE, UNIT);
    let effects = console.disconnect_drive();
    assert!(effects.contains(&Effect::Storage(storage::Command::Disconnect(DRIVE))));
    assert!(effects.contains(&Effect::ShowHome));
    assert!(effects.contains(&Effect::StopGame));
    console.end(Exit::Crashed(Termination::Signal(9)));
    assert_eq!(
        console.notices(),
        [(NoticeKind::DriveRemovedInGame, ON_DRIVE)]
    );
    assert_eq!(
        console.shell.missing_drive(ON_DRIVE),
        Some(&known_drive(DRIVE, false)),
        "its tile stays"
    );
    Ok(())
}

#[test]
fn another_game_goes_on_when_a_drive_goes() -> TestResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    console.play(0, UNIT);
    assert_eq!(
        console.disconnect_drive(),
        [Effect::Storage(storage::Command::Disconnect(DRIVE))]
    );
    assert_eq!(*console.screen(), Screen::Playing);
    Ok(())
}

#[test]
fn a_drive_is_ejected_then_forgotten_with_its_games() -> TestResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::GamesDrive(0));
    console.press(Action::Accept);
    let page = |focus| Place::GamesDrive { id: DRIVE, focus };
    assert_eq!(console.place().1, page(DriveFocus::Action));
    assert_eq!(console.shell.drive_action(DRIVE), Some(DriveAction::Eject));
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Storage(storage::Command::Eject {
            id: DRIVE,
            disk: games_disk("sda"),
        })]
    );
    assert_eq!(
        console.find_drives(vec![partition(DRIVE, true)], &["sda"]),
        [],
        "it does not connect again while it is unmounted"
    );
    console.drive(DriveReport::Known(vec![known_drive(DRIVE, false)]));
    let unmounted = GamesPartition {
        at: None,
        ..partition(DRIVE, true)
    };
    console.find_drives(vec![unmounted], &["sda"]);
    console.drive(DriveReport::Ejected);
    assert_eq!(console.kinds(), [NoticeKind::DriveEjected]);

    console.settle();
    assert_eq!(console.shell.drive_action(DRIVE), Some(DriveAction::Forget));
    console.press(Action::Accept);
    assert_eq!(
        console.settings_confirm(),
        Some(Confirm::ForgetDrive { id: DRIVE })
    );
    console.press(Action::Right);
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Storage(storage::Command::Forget(DRIVE))]
    );
    assert_eq!(
        console.shell.library().len(),
        ON_DRIVE + 1,
        "until it is done"
    );
    console.drive(DriveReport::Known(vec![]));
    assert_eq!(console.shell.library().len(), ON_DRIVE);
    assert_eq!(console.place().1, Place::Rows);
    Ok(())
}

#[test]
fn a_transfer_waits_for_the_drive_where_it_goes() -> ImportResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    let mut kept = transfers::tests::asked(&[hearth_library::Carrier::Drive])?;
    kept[0].place = GamesPlace::Drive(DRIVE);
    let id = kept[0].id;
    let start = Effect::Transfer(transfers::Order::Start(id));
    assert_eq!(
        console.input(Input::Transfers(kept)),
        std::slice::from_ref(&start)
    );
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::GamesDrive(0));
    console.press(Action::Accept);
    assert_eq!(console.press(Action::Accept), [Effect::MapNotices]);
    assert!(console.kinds().contains(&NoticeKind::WaitForImport));

    console.disconnect_drive();
    let needs = transfers::Stopped::Needs(hearth_library::Need::GamesDrive);
    console.stop_transfer(id, needs)?;
    let held = Some(hearth_library::Hold::Needs(
        hearth_library::Need::GamesDrive,
    ));
    let entry = console.shell.transfers().get(id).ok_or("no transfer")?;
    assert_eq!(entry.transfer.hold, held);
    console.find_drives(vec![partition(DRIVE, true)], &["sda"]);
    console.drive(DriveReport::Known(vec![known_drive(DRIVE, true)]));
    let effects = console.drive(DriveReport::Connected {
        id: DRIVE,
        games: vec![on_drive(ON_DRIVE, DRIVE, true)?],
    });
    assert!(effects.contains(&start), "{effects:?}");
    Ok(())
}

#[test]
fn the_page_of_a_recipe_follows_the_drive_where_its_program_goes() -> ImportResult {
    let mut console = with_a_drive()?;
    console.shell.preferences.new_games_drive = Some(DRIVE);
    console.connect_drive(true)?;
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&drive_with_recipes()?));
    while console.shell.import().focused_recipe() != Some(1) {
        console.press(Action::Down);
        assert_ne!(console.shell.sound(), Some(Sound::Boundary));
    }
    let effects = console.press(Action::Accept);
    let find = console.recipe_page().find().clone();
    let look = |place| Effect::Recipe(recipes::Command::Look(find.clone(), place));
    let on_drive = GamesPlace::Drive(DRIVE);
    assert_eq!(effects, [look(on_drive), Effect::ReadFreeSpace]);
    let prospect = |place, room| {
        let report = recipes::Report::Prospect(
            find.clone(),
            Some(Prospect {
                place,
                sizes: hearth_library::InstallSizes { copied: 10, room },
                ..Prospect::default()
            }),
        );
        Input::Recipe(report)
    };
    console.import(Report::FreeSpace(vec![
        (GamesPlace::Console, STORAGE_RESERVE + 10),
        (on_drive, 5),
    ]));
    console.input(prospect(on_drive, 10));
    assert_eq!(console.shell.recipe_refusal(), Some(RecipeRefusal::NoRoom));

    let effects = console.disconnect_drive();
    assert!(effects.contains(&look(GamesPlace::Console)), "{effects:?}");
    assert_eq!(console.shell.recipe_refusal(), Some(RecipeRefusal::Busy));
    console.input(prospect(GamesPlace::Console, 10));
    assert_eq!(console.shell.recipe_refusal(), None);
    Ok(())
}

#[test]
fn a_drive_connected_again_is_not_forgotten() -> TestResult {
    let mut console = with_a_drive()?;
    console.drive(DriveReport::Known(vec![known_drive(DRIVE, false)]));
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::GamesDrive(0));
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.press(Action::Right);
    console.connect_drive(true)?;
    assert_eq!(console.settings_confirm(), None);
    assert_eq!(console.press(Action::Accept), []);
    Ok(())
}

#[test]
fn a_drive_whose_game_is_open_is_not_ejected() -> TestResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    console.suspend(ON_DRIVE, UNIT);
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::GamesDrive(0));
    console.press(Action::Accept);
    console.press(Action::Accept);
    assert_eq!(console.notices(), [(NoticeKind::CloseFirst, ON_DRIVE)]);
    assert!(console.shell.drive_connected(DRIVE));
    Ok(())
}

#[test]
fn an_update_takes_room_on_the_drive_of_its_game_which_then_stays() -> ImportResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    let id = game(ON_DRIVE)?.id;
    let found = found_folders(&[("New", None), ("Update", Some(id))])?;
    let [new, update] = [0, 1].map(|at| found.contents.games[at].size());
    console.open_import();
    console.drives(&[1]);
    console.scanned(1, Some(&found));
    let on_drive = GamesPlace::Drive(DRIVE);
    let console_has = STORAGE_RESERVE + new;
    let mut room = |on_console, there| {
        console.import(Report::FreeSpace(vec![
            (GamesPlace::Console, on_console),
            (on_drive, there),
        ]));
        (
            console.shell.selection_room(),
            console.shell.selection_fits(),
        )
    };
    assert_eq!(
        room(console_has, update - 1),
        ((update, Some(update - 1)), false)
    );
    assert_eq!(room(console_has - 1, update), ((new, Some(new - 1)), false));
    assert_eq!(room(console_has, update), ((new, Some(new)), true));

    // The button has just come back.
    console.settle();
    console.press(Action::Accept);
    assert_eq!(console.step(), Some(ImportStep::Copy));
    console.leave_import();
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::GamesDrive(0));
    console.press(Action::Accept);
    console.press(Action::Accept);
    assert_eq!(console.kinds(), [NoticeKind::WaitForImport]);
    assert!(console.shell.drive_connected(DRIVE));
    Ok(())
}

#[test]
fn a_drive_inside_the_console_is_not_ejected() -> TestResult {
    let mut console = with_a_drive()?;
    console.connect_drive(false)?;
    assert_eq!(console.shell.drive_action(DRIVE), None);
    assert_eq!(
        console.shell.drive_page(DRIVE),
        [DriveFocus::Game(ON_DRIVE)]
    );
    Ok(())
}

#[test]
fn a_question_about_a_game_closes_with_its_drive() -> TestResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::GamesDrive(0));
    console.press(Action::Accept);
    console.press(Action::Down);
    console.press(Action::Accept);
    assert_eq!(
        console.settings_confirm(),
        Some(Confirm::RemoveGame { game: ON_DRIVE })
    );
    console.press(Action::Right);
    console.disconnect_drive();
    assert_eq!(console.settings_confirm(), None);
    assert_eq!(console.press(Action::Accept), []);
    assert_eq!(console.shell.library().len(), ON_DRIVE + 1);
    Ok(())
}

#[test]
fn the_games_of_a_drive_take_nothing_of_the_console() -> TestResult {
    let mut library = sized(&[5, 30, 20])?;
    library.update(&Game {
        size: 30,
        ..on_drive(1, DRIVE, true)?
    });
    let shell = ready(Shell::new(attended()), library, players(1));
    let mut console = Console::with(shell);
    console.open_storage(&[]);
    let taken = 100_000_000_000 - STORAGE_RESERVE;
    assert_eq!(console.shell.storage_other(), taken - 25);
    Ok(())
}

#[test]
fn new_games_go_to_the_console_while_their_drive_is_away() -> TestResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    console.open_storage(&[]);
    console.focus_storage_row(SettingsRow::NewGamesPlace);
    assert_eq!(console.press(Action::Right), [Effect::StoreSettings]);
    assert_eq!(console.shell.new_games_place(), GamesPlace::Drive(DRIVE));
    console.disconnect_drive();
    assert_eq!(console.shell.new_games_place(), GamesPlace::Console);
    console.connect_drive(true)?;
    assert_eq!(console.shell.new_games_place(), GamesPlace::Drive(DRIVE));
    Ok(())
}

#[test]
fn a_drive_prepared_by_a_shell_that_ended_is_recorded_by_the_next() -> TestResult {
    let mut console = Console::new(1)?;
    let add = Effect::Storage(storage::Command::Add {
        id: DRIVE,
        at: "/run/media/games".into(),
        model: "Backup".into(),
        size: 2_000_000_000_000,
    });
    let partitions = vec![partition(DRIVE, true)];
    assert_eq!(console.find_drives(partitions.clone(), &["sda"]), [add]);
    assert_eq!(console.find_drives(partitions, &["sda", "sdb"]), []);
    Ok(())
}

#[test]
fn a_drive_that_cannot_be_read_says_so_and_can_be_forgotten() -> TestResult {
    let mut console = with_a_drive()?;
    console.drive(DriveReport::Known(vec![known_drive(DRIVE, false)]));
    let damaged = GamesPartition {
        at: None,
        is_damaged: true,
        ..partition(DRIVE, true)
    };
    console.find_drives(vec![damaged], &["sda"]);
    assert_eq!(console.kinds(), [NoticeKind::GamesDriveUnreadable]);
    assert!(console.shell.drive_damaged(DRIVE));
    assert_eq!(console.shell.drive_action(DRIVE), Some(DriveAction::Forget));
    console.disconnect_drive();
    assert!(!console.shell.drive_damaged(DRIVE));
    console.drive(DriveReport::Unreadable(DRIVE));
    assert!(
        !console.shell.drive_damaged(DRIVE),
        "it went during its check"
    );
    Ok(())
}

#[test]
fn the_open_game_stays_when_the_drive_of_the_next_one_goes() -> TestResult {
    let mut console = with_a_drive()?;
    console.connect_drive(true)?;
    console.suspend(0, UNIT);
    console.focus_in_library(ON_DRIVE);
    console.settle();
    console.press(Action::Accept);
    let switch = Confirm::Switch { to: ON_DRIVE };
    let asked = Screen::Home {
        options: None,
        dialog: Some(Dialog::new(switch)),
    };
    assert_eq!(*console.screen(), asked);
    console.disconnect_drive();
    assert_eq!(*console.screen(), home());

    console.connect_drive(true)?;
    console.settle();
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::StopGame]);
    console.disconnect_drive();
    let effects = console.end(Exit::Normal);
    assert!(!effects.contains(&Effect::StartGame { game: ON_DRIVE }));
    assert_eq!(*console.screen(), home());
    assert_eq!(
        console.notices(),
        [(NoticeKind::ConnectDrive("Backup".into()), ON_DRIVE)]
    );
    Ok(())
}

/// The only finger of the tests about touch.
const FINGER: i32 = 1;

impl Console {
    fn touch(&mut self, touch: Touch) -> Vec<Effect> {
        let mut effects = self.input(Input::Touch(Touch::Landed { finger: FINGER }));
        effects.extend(self.input(Input::Touch(touch)));
        effects
    }

    fn tap(&mut self, list: List, index: usize) -> Vec<Effect> {
        self.settle();
        self.touch(Touch::Tapped {
            finger: FINGER,
            element: Element { list, index },
        })
    }

    fn tap_back(&mut self) -> Vec<Effect> {
        self.touch(Touch::Back { finger: FINGER })
    }

    fn tap_no_controller(&mut self) -> Vec<Effect> {
        self.touch(Touch::Dismissed { finger: FINGER })
    }

    /// A console with a touch screen, and nothing else to drive it.
    fn by_touch_alone(len: usize) -> Result<Self, InvalidGameId> {
        let mut console = Self::new(len)?;
        console.input(Input::TouchScreen(true));
        assert_eq!(console.unplug_keyboard(), []);
        Ok(console)
    }
}

#[test]
fn a_tap_on_a_tile_does_what_accept_does_on_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    assert_eq!(
        console.tap(List::RecentRow, ROW_SLOTS),
        [],
        "the Library tile"
    );
    assert_eq!(console.shell.home().view, HomeView::Library);
    assert_eq!(console.tap_back(), []);
    assert_eq!(console.shell.home().view, HomeView::Recent);

    console.tap(List::RecentRow, ROW_SLOTS);
    assert_eq!(console.tap(List::Library, 20), [], "past the last game");
    let game = console.shell.library().rows()[7];
    assert_eq!(console.tap(List::Library, 7), [Effect::StartGame { game }]);
    assert_eq!(console.shell.home().library_focus, 7);
    Ok(())
}

#[test]
fn a_tap_opens_a_tab_of_the_library() -> TestResult {
    let mut console = library_with_apps(11, 14)?;
    console.input(Input::TouchScreen(true));
    let apps = console.shell.library_tabs().len() - 1;
    console.press(Action::Right);
    console.input(Input::Pressed(Action::Right));
    assert_eq!(console.tap(List::LibraryTabs, apps), []);
    console.wait(1_000);
    assert_eq!(tab(&console), (LibraryTab::Apps, vec![11, 12, 13], 0));
    console.press(Action::Right);
    assert_eq!(console.tap(List::LibraryTabs, apps), []);
    assert_eq!(
        console.shell.home().library_focus,
        1,
        "the open tab keeps its focus"
    );
    assert_eq!(console.tap(List::Library, 3), [], "past the last app");
    assert_eq!(
        console.tap(List::Library, 1),
        [Effect::StartGame { game: 12 }]
    );
    Ok(())
}

#[test]
fn a_tap_opens_the_screens_of_the_buttons_of_home() -> TestResult {
    let opens = |index| -> Result<Screen, InvalidGameId> {
        let mut console = Console::new(3)?;
        console.input(Input::TouchScreen(true));
        console.tap(List::HomeButtons, index);
        assert_eq!(console.shell.power_menu().is_some(), index == 3);
        Ok(*console.screen())
    };
    assert_eq!(opens(0)?, Screen::Profiles { dialog: None });
    assert_eq!(opens(1)?, Screen::Add { dialog: None });
    assert_eq!(opens(2)?, Screen::SETTINGS);
    assert_eq!(opens(3)?, Screen::HOME);
    assert_eq!(opens(4)?, Screen::HOME, "no such button");
    Ok(())
}

#[test]
fn a_finger_reaches_only_the_layer_in_front() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.press(Action::Option);
    assert!(console.shell.options().is_some());
    assert_eq!(console.tap(List::RecentRow, 1), []);
    assert_eq!(console.tap_back(), []);
    assert!(console.shell.options().is_some());
    console.press(Action::Back);

    console.input(Input::PowerKey { pressed: true });
    console.wait(POWER_HOLD_MS);
    console.input(Input::PowerKey { pressed: false });
    assert!(console.shell.power_menu().is_some());
    assert_eq!(console.tap(List::RecentRow, 1), []);
    assert_eq!(
        console.tap(List::PowerRows, 1),
        [Effect::Request(PowerRequest::Restart)],
        "no game is open"
    );
    Ok(())
}

#[test]
fn no_touch_leaves_a_game() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.play(0, UNIT);
    assert_eq!(console.tap_back(), []);
    assert_eq!(console.tap(List::RecentRow, 1), []);
    assert_eq!(console.screen(), &Screen::Playing);

    console.input(Input::PowerKey { pressed: true });
    console.wait(POWER_HOLD_MS);
    console.input(Input::PowerKey { pressed: false });
    let before = console.shell.power_menu();
    assert!(before.is_some());
    assert_eq!(console.tap(List::PowerRows, 2), []);
    assert_eq!(console.tap_back(), []);
    assert_eq!(console.shell.power_menu(), before);
    Ok(())
}

#[test]
fn no_touch_answers_for_a_lost_controller() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.takes_part(1);
    console.takes_part(2);
    console.play(0, UNIT);
    console.wait(GRACE_MS);
    console.disconnect(2);
    assert_eq!(console.lost_players(), [2]);
    assert_eq!(console.tap_back(), []);
    assert_eq!(console.tap_no_controller(), []);
    assert_eq!(console.tap(List::RecentRow, 0), []);
    assert_eq!(console.tap(List::PowerRows, 0), []);
    assert_eq!(console.lost_players(), [2]);
    Ok(())
}

#[test]
fn the_first_tap_on_what_closes_a_game_only_focuses_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.suspend(0, UNIT);
    console.focus_in_library(4);
    console.press(Action::Accept);
    let focus = |console: &Console| match console.screen() {
        Screen::Home { dialog, .. } => dialog.map(|dialog| dialog.focus),
        _ => None,
    };
    assert_eq!(focus(&console), Some(DialogButton::Cancel));
    assert_eq!(console.tap(List::DialogButtons, 1), []);
    assert_eq!(focus(&console), Some(DialogButton::Confirm));

    // A press in between starts over, also on the button that has the focus.
    console.press(Action::Right);
    assert_eq!(console.tap(List::DialogButtons, 1), []);
    assert_eq!(console.tap(List::DialogButtons, 1), [Effect::StopGame]);
    Ok(())
}

#[test]
fn a_finger_can_change_its_mind_in_who_is_playing() -> TestResult {
    let mut console = Console::with_profiles(3, 3)?;
    console.input(Input::TouchScreen(true));
    let game = console.recent()[1];
    assert_eq!(console.tap(List::RecentRow, 1), []);
    assert_eq!(console.shell.who_plays().map(|(game, _)| game), Some(game));
    assert_eq!(console.tap_back(), []);
    assert_eq!(console.shell.who_plays(), None);
    console.tap(List::RecentRow, 1);
    assert_eq!(console.tap(List::WhoPlays, 3), [], "no such profile");
    console.tap(List::WhoPlays, 2);
    assert!(matches!(
        console.screen(),
        Screen::Launching(Launch { game: launched, .. }) if *launched == game
    ));
    Ok(())
}

#[test]
fn only_the_first_finger_acts() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.settle();
    console.input(Input::Touch(Touch::Landed { finger: FINGER }));
    let element = Element {
        list: List::RecentRow,
        index: 1,
    };
    let finger = FINGER + 1;
    assert_eq!(
        console.input(Input::Touch(Touch::Tapped { finger, element })),
        []
    );
    assert_eq!(console.screen(), &Screen::HOME);
    Ok(())
}

#[test]
fn a_finger_that_moved_does_not_tap_until_it_lands_again() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.settle();
    let finger = FINGER;
    let element = Element {
        list: List::RecentRow,
        index: ROW_SLOTS,
    };
    console.input(Input::Touch(Touch::Landed { finger }));
    console.input(Input::Touch(Touch::Moved { finger }));
    console.input(Input::Touch(Touch::Tapped { finger, element }));
    assert_eq!(console.shell.home().view, HomeView::Recent);

    console.touch(Touch::Tapped { finger, element });
    assert_eq!(console.shell.home().view, HomeView::Library);
    Ok(())
}

#[test]
fn the_touch_that_lights_the_screen_does_nothing_else() -> TestResult {
    let mut settings = attended();
    settings.preferences.screen_off = ScreenOff::TwoMinutes;
    let mut console = Console::with(opened(library(20)?, settings));
    console.input(Input::TouchScreen(true));
    console.wait(2 * 60_000);
    assert!(console.shell.idle.is_idle());
    assert_eq!(console.tap(List::RecentRow, 1), []);
    assert!(!console.shell.idle.is_idle());
    assert_eq!(console.screen(), &Screen::HOME);
    assert!(!console.tap(List::RecentRow, 1).is_empty());
    Ok(())
}

#[test]
fn accept_first_shows_a_focus_scrolled_away() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    let away = Touch::Scrolled {
        list: List::RecentRow,
        shows_focus: false,
    };
    console.touch(away);
    assert!(console.shell.focus_hidden());
    assert_eq!(console.press(Action::Accept), []);
    assert!(!console.shell.focus_hidden());
    assert_eq!(console.screen(), &Screen::HOME);

    console.touch(away);
    assert_eq!(console.press(Action::Option), []);
    assert_eq!(
        console.screen(),
        &Screen::HOME,
        "no options of a hidden game"
    );

    console.touch(away);
    console.press(Action::Guide);
    assert!(!console.shell.focus_hidden());

    console.touch(away);
    console.press(Action::Right);
    assert!(!console.shell.focus_hidden());
    assert_eq!(console.shell.home().recent_focus, 1);
    assert!(!console.press(Action::Accept).is_empty());
    Ok(())
}

#[test]
fn a_touch_screen_is_enough_on_home() -> TestResult {
    let mut console = Console::by_touch_alone(20)?;
    assert_eq!(console.wait(60_000), []);
    console.tap(List::RecentRow, ROW_SLOTS);
    assert_eq!(console.shell.home().view, HomeView::Library);
    assert_eq!(console.prompt(), None);

    console.input(Input::TouchScreen(false));
    assert!(console.prompt().is_some());
    Ok(())
}

#[test]
fn what_needs_a_controller_says_so() -> TestResult {
    for (list, index) in [(List::RecentRow, 1), (List::HomeButtons, 2)] {
        let mut console = Console::by_touch_alone(20)?;
        assert_eq!(console.tap(list, index), [LISTEN, Effect::MapNoController]);
        assert!(console.shell.touch_dismisses());
        assert_eq!(
            console.tap_no_controller(),
            [STOP_LISTENING, Effect::UnmapNoController]
        );
        assert_eq!(console.screen(), &Screen::HOME);

        console.tap(list, index);
        let effects = console.connect(1, None);
        assert!(effects.contains(&Effect::UnmapNoController));
        assert_eq!(console.screen(), &Screen::HOME, "nothing started");
        console.press(Action::Down);
    }
    Ok(())
}

#[test]
fn the_last_controller_gone_from_home_is_missed_until_a_tap() -> TestResult {
    let mut console = Console::by_touch_alone(20)?;
    console.connect(1, None);
    assert!(console.disconnect(1).contains(&Effect::MapNoController));
    assert_eq!(
        console.tap_no_controller(),
        [STOP_LISTENING, Effect::UnmapNoController]
    );

    // Over the options of a game, which no finger uses, both close.
    console.connect(1, None);
    console.press(Action::Option);
    assert!(console.disconnect(1).contains(&Effect::MapNoController));
    console.tap_no_controller();
    assert_eq!(console.screen(), &Screen::HOME);
    assert_eq!(console.prompt(), None);
    Ok(())
}

#[test]
fn a_touch_screen_does_not_replace_a_controller_in_a_game_nor_in_settings() -> TestResult {
    let mut playing = Console::new(20)?;
    playing.play(0, UNIT);
    let mut settings = Console::new(20)?;
    settings.tap(List::HomeButtons, 2);
    assert_eq!(settings.screen(), &Screen::SETTINGS);
    for mut console in [playing, settings] {
        let screen = *console.screen();
        console.input(Input::TouchScreen(true));
        assert!(console.unplug_keyboard().contains(&Effect::MapNoController));
        assert!(!console.shell.touch_dismisses());
        console.tap_no_controller();
        assert!(console.prompt().is_some());
        assert_eq!(console.screen(), &screen);
    }
    Ok(())
}

#[test]
fn a_scroll_of_the_library_does_not_hide_the_focus_of_the_row() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.tap(List::RecentRow, ROW_SLOTS);
    let away = Touch::Scrolled {
        list: List::Library,
        shows_focus: false,
    };
    console.touch(away);
    assert!(console.shell.focus_hidden());
    console.tap_back();
    assert!(!console.shell.focus_hidden());
    console.touch(away);
    assert!(!console.shell.focus_hidden(), "the grid stops late");
    console.press(Action::Accept);
    assert_eq!(console.shell.home().view, HomeView::Library);
    Ok(())
}

#[test]
fn a_press_takes_over_from_the_finger() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.settle();
    console.input(Input::Touch(Touch::Landed { finger: FINGER }));
    assert!(console.shell.touch_acts());
    console.press(Action::Right);
    assert!(!console.shell.touch_acts());
    let element = Element {
        list: List::RecentRow,
        index: 3,
    };
    let tapped = Touch::Tapped {
        finger: FINGER,
        element,
    };
    assert_eq!(console.input(Input::Touch(tapped)), []);
    assert_eq!(console.shell.home().recent_focus, 1);
    Ok(())
}

#[test]
fn a_choice_that_closes_a_game_is_armed_only_while_its_layer_shows() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.suspend(0, UNIT);
    let open_menu = |console: &mut Console| {
        console.input(Input::PowerKey { pressed: true });
        console.wait(POWER_HOLD_MS);
        console.input(Input::PowerKey { pressed: false });
        assert!(console.shell.power_menu().is_some());
    };
    open_menu(&mut console);
    assert_eq!(console.tap(List::PowerRows, 2), []);
    console.tap_back();
    open_menu(&mut console);
    assert_eq!(console.tap(List::PowerRows, 2), []);
    // The no-controller layer comes and goes over the menu.
    console.connect(1, None);
    console.unplug_keyboard();
    console.disconnect(1);
    assert!(console.prompt().is_some());
    console.connect(1, None);
    assert_eq!(console.prompt(), None);
    console.wait(ACCEPT_SWALLOW_MS);
    assert_eq!(console.tap(List::PowerRows, 2), []);
    assert_eq!(
        console.tap(List::PowerRows, 2),
        [Effect::Request(PowerRequest::PowerOff)]
    );
    Ok(())
}

#[test]
fn a_finger_down_as_the_console_sleeps_or_stops_does_nothing() -> TestResult {
    for ends in [Input::GoingToSleep, Input::ShuttingDown] {
        let mut console = Console::new(20)?;
        console.input(Input::TouchScreen(true));
        console.settle();
        console.input(Input::Touch(Touch::Landed { finger: FINGER }));
        console.input(ends);
        let screen = *console.screen();
        let element = Element {
            list: List::RecentRow,
            index: 1,
        };
        let tapped = Touch::Tapped {
            finger: FINGER,
            element,
        };
        assert_eq!(console.input(Input::Touch(tapped)), []);
        assert_eq!(console.screen(), &screen);
    }
    Ok(())
}

#[test]
fn a_controller_gone_during_a_launch_is_not_missed() -> TestResult {
    let mut console = Console::by_touch_alone(20)?;
    console.connect(1, None);
    assert!(!console.tap(List::RecentRow, 1).is_empty());
    assert!(matches!(console.screen(), Screen::Launching(_)));
    assert!(!console.disconnect(1).contains(&Effect::MapNoController));
    Ok(())
}

#[test]
fn a_critical_battery_answers_a_finger_over_a_missing_controller() -> TestResult {
    let mut console = Console::new(20)?;
    console.tap(List::HomeButtons, 2);
    console.input(Input::TouchScreen(true));
    console.unplug_keyboard();
    assert!(console.prompt().is_some());
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert!(console.shell.critical_dialog_in_front());
    console.wait(ACCEPT_SWALLOW_MS);
    console.tap_back();
    assert!(!console.shell.critical_dialog_in_front());
    assert!(console.prompt().is_some());
    Ok(())
}

#[test]
fn a_touch_screen_that_goes_takes_its_finger_along() -> TestResult {
    let mut console = Console::by_touch_alone(20)?;
    console.input(Input::Touch(Touch::Landed { finger: FINGER }));
    console.input(Input::TouchScreen(false));
    assert!(!console.shell.touch_acts());
    assert!(console.prompt().is_some());
    assert!(!console.shell.touch_dismisses());
    console.tap_no_controller();
    assert!(console.prompt().is_some());
    Ok(())
}

#[test]
fn a_tap_on_the_no_controller_layer_never_reaches_under_it() -> TestResult {
    let mut console = Console::by_touch_alone(20)?;
    console.tap(List::RecentRow, ROW_SLOTS);
    console.tap(List::Library, 3);
    assert!(console.prompt().is_some());
    console.tap_no_controller();
    assert_eq!(console.prompt(), None);
    console.tap_no_controller();
    assert_eq!(console.shell.home().view, HomeView::Library);

    console.tap(List::Library, 3);
    console.input(Input::Touch(Touch::Landed { finger: FINGER }));
    console.connect(1, None);
    console.input(Input::Touch(Touch::Dismissed { finger: FINGER }));
    assert_eq!(console.shell.home().view, HomeView::Library);
    Ok(())
}

#[test]
fn a_finger_down_as_another_layer_comes_does_nothing_in_it() -> TestResult {
    let mut console = Console::new(20)?;
    console.input(Input::TouchScreen(true));
    console.input(Input::Touch(Touch::Landed { finger: FINGER }));
    console.input(battery(5, Charge::Discharging, Warning::Critical));
    assert!(console.shell.critical_dialog_in_front());
    assert!(!console.shell.touch_acts());
    Ok(())
}

/// Over an app that asks for the keyboard, or not.
fn at_an_app(on_request: bool) -> Result<Console, InvalidGameId> {
    let shell = ready(Shell::new(attended()), library_of_apps(20)?, players(1));
    let mut console = Console::with(shell);
    assert_eq!(console.input(Input::AsksForKeyboard(on_request)), []);
    console.play(0, UNIT);
    Ok(console)
}

impl Console {
    fn types(&self) -> bool {
        self.shell.program_keyboard().is_some()
    }

    fn open_program_keyboard(&mut self) {
        self.press(Action::Quick);
        let effects = self.choose(MenuEntry::Keyboard);
        assert!(effects.contains(&Effect::MapKeyboard), "{effects:?}");
        assert_eq!(*self.screen(), Screen::Playing);
    }
}

#[test]
fn the_keyboard_over_a_program_types_into_it_until_b() -> TestResult {
    let mut console = at_an_app(false)?;
    assert_eq!(console.input(Input::ProgramField(true)), []);
    assert!(!console.types(), "only the player opens it");
    console.open_program_keyboard();
    assert_eq!(
        console.press(Action::Accept),
        [Effect::Type(vec![Typed::Char('g')])]
    );
    assert_eq!(
        console.press(Action::Option),
        [Effect::Type(vec![Typed::Enter])]
    );
    assert_eq!(
        console.press(Action::Action),
        [Effect::Type(vec![Typed::Char(' ')])]
    );
    console.input(Input::ProgramField(false));
    assert!(console.types(), "the player opened it");

    console.press(Action::Quick);
    assert!(!console.shell.menu_entries().contains(&MenuEntry::Keyboard));
    assert!(console.types(), "quick access shows over it");
    console.press(Action::Back);
    assert_eq!(console.press(Action::Back), [Effect::UnmapKeyboard]);
    assert_eq!(*console.screen(), Screen::Playing);
    Ok(())
}

#[test]
fn a_held_key_over_a_program_stops_under_another_layer() -> TestResult {
    let mut console = at_an_app(false)?;
    console.open_program_keyboard();
    let backspace = Typed::Edit(Edit::Backspace);
    let pressed = console.input(Input::Pressed(Action::Context));
    assert_eq!(pressed, [Effect::Type(vec![backspace])]);
    assert!(console.wait(1_000).contains(&Effect::Type(vec![backspace])));
    console.press(Action::Quick);
    let effects = console.wait(5_000);
    let typed = |effect: &Effect| matches!(effect, Effect::Type(_));
    assert!(!effects.iter().any(typed), "{effects:?}");
    Ok(())
}

#[test]
fn an_app_that_asks_opens_the_keyboard_and_closes_it() -> TestResult {
    let mut console = at_an_app(true)?;
    assert_eq!(
        console.input(Input::ProgramField(true)),
        [Effect::MapKeyboard]
    );
    assert_eq!(
        console.input(Input::ProgramField(false)),
        [Effect::UnmapKeyboard]
    );

    // Closed by the player, it stays so until the app asks again.
    console.input(Input::ProgramField(true));
    console.press(Action::Back);
    assert!(!console.types());
    console.wait(5_000);
    assert_eq!(
        console.input(Input::ProgramField(true)),
        [Effect::MapKeyboard]
    );
    Ok(())
}

#[test]
fn a_field_that_only_has_the_focus_back_opens_nothing() -> TestResult {
    let mut console = at_an_app(true)?;
    console.input(Input::ProgramField(true));
    console.press(Action::Back);

    console.press(Action::Quick);
    // The focus leaves the app, whose fields are as they were, then comes back.
    console.input(Input::ProgramField(false));
    console.press(Action::Back);
    console.input(Input::ProgramField(false));
    console.input(Input::ProgramField(true));
    assert!(!console.types());

    // What the player then chooses does.
    console.input(Input::ProgramField(false));
    console.input(Input::ProgramField(true));
    assert!(console.types());
    Ok(())
}

#[test]
fn an_app_that_asks_keeps_the_keyboard_opened_from_quick_access() -> TestResult {
    for has_field in [false, true] {
        let mut console = at_an_app(true)?;
        if has_field {
            console.input(Input::ProgramField(true));
            console.press(Action::Back);
        }
        console.press(Action::Quick);
        console.input(Input::ProgramField(false));
        console.choose(MenuEntry::Keyboard);
        console.input(Input::ProgramField(false));
        assert!(console.types());
        if has_field {
            console.input(Input::ProgramField(true));
            assert!(console.types());
            console.input(Input::ProgramField(false));
            assert!(!console.types());
        }
    }
    Ok(())
}

#[test]
fn an_app_closes_the_keyboard_while_the_picture_is_dimmed() -> TestResult {
    let mut console = at_an_app(true)?;
    console.input(Input::ProgramField(true));
    console.input(Input::InputIdle(true));
    console.wait(2 * MINUTE_MS - DIM_LEAD_MS);
    console.input(Input::ProgramField(false));
    assert!(!console.types());
    Ok(())
}

#[test]
fn the_keyboard_over_a_program_goes_with_it() -> TestResult {
    let mut console = at_an_app(false)?;
    console.open_program_keyboard();
    let effects = console.press(Action::Guide);
    assert!(effects.contains(&Effect::UnmapKeyboard), "{effects:?}");
    assert!(!console.types());

    console.press(Action::Accept);
    assert_eq!(*console.screen(), Screen::Playing);
    assert!(!console.types());
    console.open_program_keyboard();
    assert!(
        console
            .exit(Exit::Normal, UNIT)
            .contains(&Effect::UnmapKeyboard)
    );
    assert!(!console.types());
    Ok(())
}

#[test]
fn only_a_program_is_offered_the_keyboard() -> TestResult {
    let mut console = Console::new(20)?;
    console.play(0, UNIT);
    console.press(Action::Quick);
    assert!(!console.shell.menu_entries().contains(&MenuEntry::Keyboard));
    Ok(())
}

#[test]
fn the_keyboard_moves_to_the_other_side_and_stays_there() -> TestResult {
    let mut console = at_an_app(false)?;
    console.open_program_keyboard();
    let side = |shell: &Shell| {
        let entry = shell.program_keyboard()?;
        entry
            .keys()
            .iter()
            .position(|placed| placed.key == text_entry::Key::Side)
    };
    for _ in 0..40 {
        let at_side = console.shell.program_keyboard().and_then(TextEntry::focus);
        if at_side == side(&console.shell) {
            break;
        }
        let row = console.press(Action::Down);
        if row.contains(&Effect::Boundary(Some(Direction::Down))) {
            console.press(Action::Right);
        }
    }
    console.press(Action::Accept);
    assert!(console.shell.program_keyboard_at_top());
    console.press(Action::Back);
    console.open_program_keyboard();
    assert!(console.shell.program_keyboard_at_top());
    Ok(())
}

/// The transfer of the first game of a drive, whose installer `hold` holds back.
fn held_back(
    found: &Found,
    hold: hearth_library::Hold,
) -> Result<hearth_library::Transfer, Box<dyn std::error::Error>> {
    let mut asked = transfers::tests::asked(&[hearth_library::Carrier::Drive])?;
    let installer = found.contents.games.first().ok_or("no installer")?;
    Ok(hearth_library::Transfer {
        subject: installers::tests::subject(installer),
        hold: Some(hold),
        ..asked.pop().ok_or("no transfer")?
    })
}

const ASKS: hearth_library::Hold = hearth_library::Hold::Needs(hearth_library::Need::Answer);

/// A console on its list of transfers, with one game that asks questions, on a drive.
fn asking() -> Result<(Console, hearth_library::TransferId), Box<dyn std::error::Error>> {
    let found = found(&[Finding::new("One")])?;
    let transfer = held_back(&found, ASKS)?;
    let id = transfer.id;
    let mut console = Console::new(20)?;
    console.drives(&[1]);
    console.scanned(1, Some(&found));
    assert_eq!(console.input(Input::Transfers(vec![transfer])), []);
    for action in [Action::Down, Action::Accept, Action::Up, Action::Accept] {
        console.press(action);
    }
    assert!(console.shell.transfers_open());
    Ok((console, id))
}

impl Console {
    fn transfer_option(&self) -> Option<TransferAction> {
        self.shell.transfer_options().map(|(_, focus)| focus)
    }

    /// Opens the installer of the focused transfer, whose window shows.
    fn open_questions(&mut self, id: hearth_library::TransferId) {
        self.press(Action::Accept);
        self.press(Action::Accept);
        let dialog = Some(Dialog::new(Confirm::OpenInstaller));
        assert_eq!(*self.screen(), Screen::Add { dialog });
        self.press(Action::Right);
        assert_eq!(
            self.press(Action::Accept),
            [Effect::Transfer(Order::Open(id))]
        );
        assert!(self.shell.installer_opening(id));
        let instance = INSTALLER.to_owned();
        self.input(Input::GameStarted { instance });
        self.input(Input::GameMapped(INSTALLER.into()));
        self.input(Input::Foreground(Some(INSTALLER.into())));
        self.settle();
    }
}

const INSTALLER: &str = "hearth-install.service";

#[test]
fn a_game_that_asks_questions_is_answered_and_joins_the_library() -> ImportResult {
    let (mut console, id) = asking()?;
    console.open_questions(id);
    assert_eq!(*console.screen(), Screen::Playing);
    assert_eq!(console.shell.session_installer(), Some(id));
    assert_eq!(console.shell.session_game(), None);

    console.input(Input::InstallerEnded);
    assert_eq!(*console.screen(), home());
    assert_eq!(console.shell.home().view, HomeView::Recent);
    assert_eq!(console.shell.home().recent_focus, 0);
    let phase = |console: &Console| {
        let entry = console.shell.transfers().get(id);
        entry.map(|entry| entry.phase)
    };
    assert_eq!(phase(&console), Some(transfers::Phase::Installing));
    console.transfer(id, Event::Done);
    assert_eq!(phase(&console), None);
    assert!(matches!(
        console.kinds().as_slice(),
        [NoticeKind::TransferAdded(_), ..]
    ));
    Ok(())
}

#[test]
fn home_pauses_the_questions_of_a_game_and_its_entry_resumes_them() -> ImportResult {
    let (mut console, id) = asking()?;
    console.open_questions(id);
    let mut effects = console.press(Action::Guide);
    effects.extend(console.input(Input::Foreground(None)));
    assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
    assert!(console.shell.installer_waits(id));

    console.settle();
    for action in [Action::Down, Action::Accept, Action::Up, Action::Accept] {
        console.press(action);
    }
    console.press(Action::Accept);
    assert_eq!(
        console.transfer_option(),
        Some(TransferAction::Open),
        "{:?}",
        console.shell.add_focus()
    );
    let effects = console.press(Action::Accept);
    let instance = INSTALLER.to_owned();
    assert!(
        effects.contains(&Effect::ShowGame { instance }),
        "{effects:?}"
    );
    assert_eq!(*console.screen(), Screen::Playing);
    Ok(())
}

#[test]
fn a_game_whose_questions_the_player_closed_asks_them_again() -> ImportResult {
    let (mut console, id) = asking()?;
    console.open_questions(id);
    console.press(Action::Quick);
    while console.shell.menu_entry() != Some(MenuEntry::CloseGame) {
        console.press(Action::Down);
    }
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Accept);
    let effects = console.input(Input::Foreground(None));
    assert!(effects.contains(&Effect::StopGame), "{effects:?}");
    console.input(Input::InstallerEnded);
    console.transfer(id, Event::Stopped(TransferStopped::Closed));
    let entry = console.shell.transfers().get(id).ok_or("it stays")?;
    assert_eq!(entry.transfer.hold, Some(ASKS));
    let actions = console.shell.transfer_actions(entry);
    assert_eq!(actions, [TransferAction::Open, TransferAction::Remove]);
    Ok(())
}

#[test]
fn the_questions_of_a_game_wait_for_a_player_who_left_the_list() -> ImportResult {
    let (mut console, id) = asking()?;
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.press(Action::Right);
    console.press(Action::Accept);
    console.press(Action::Guide);
    let instance = INSTALLER.to_owned();
    console.input(Input::GameStarted { instance });
    let effects = console.input(Input::GameMapped(INSTALLER.into()));
    assert!(effects.contains(&Effect::PauseGame), "{effects:?}");
    assert_eq!(*console.screen(), home());
    assert!(console.shell.installer_waits(id));
    assert!(matches!(
        console.kinds().as_slice(),
        [NoticeKind::TransferNeedsPlayer(_), ..]
    ));
    Ok(())
}

#[test]
fn the_questions_of_a_game_end_with_its_drive() -> ImportResult {
    let (mut console, id) = asking()?;
    console.open_questions(id);
    let effects = console.input(Input::Drives(Vec::new()));
    assert!(effects.contains(&Effect::StopGame), "{effects:?}");
    assert_eq!(*console.screen(), home());
    console.input(Input::InstallerEnded);
    assert_eq!(console.kinds(), [NoticeKind::DriveRemoved]);
    console.transfer(id, Event::Stopped(TransferStopped::Closed));
    let entry = console.shell.transfers().get(id).ok_or("it stays")?;
    assert_eq!(
        console.shell.transfer_actions(entry),
        [TransferAction::Remove],
        "without its drive"
    );
    Ok(())
}

#[test]
fn a_game_that_asks_goes_where_new_games_do_and_ends_with_that_drive() -> ImportResult {
    let place = |console: &Console, id| {
        let entry = console.shell.transfers().get(id);
        entry.map(|entry| entry.transfer.place)
    };
    let (mut console, id) = asking()?;
    console.connect_drive(true)?;
    console.shell.preferences.new_games_drive = Some(DRIVE);
    console.open_questions(id);
    assert_eq!(place(&console, id), Some(GamesPlace::Drive(DRIVE)));
    let effects = console.disconnect_drive();
    assert!(effects.contains(&Effect::StopGame), "{effects:?}");
    assert_eq!(*console.screen(), home());
    console.input(Input::InstallerEnded);
    // The USB drive, which stays, has a notice of its own.
    let told = console.kinds();
    assert!(told.contains(&NoticeKind::DriveRemovedInGame), "{told:?}");
    console.transfer(id, Event::Stopped(TransferStopped::Closed));

    let (mut console, id) = asking()?;
    console.connect_drive(true)?;
    console.shell.preferences.new_games_drive = Some(DRIVE);
    console.disconnect_drive();
    console.open_questions(id);
    assert_eq!(place(&console, id), Some(GamesPlace::Console));
    Ok(())
}

#[test]
fn a_game_whose_drive_goes_while_it_is_kept_waits_for_the_player_again() -> ImportResult {
    for kept in [false, true] {
        let (mut console, id) = asking()?;
        console.open_questions(id);
        let run = console.shell.transfer_run(id).ok_or("no run")?;
        console.input(Input::InstallerEnded);
        console.input(Input::Drives(Vec::new()));
        assert_eq!(console.kinds(), [NoticeKind::DriveRemoved]);
        let failure = hearth_library::TransferFailure::UnreadableDrive;
        let event = match kept {
            true => Event::Done,
            false => Event::Stopped(TransferStopped::Failed(failure)),
        };
        console.input(Input::Transfer(id, run, event));
        let hold = console
            .shell
            .transfers()
            .get(id)
            .map(|entry| entry.transfer.hold);
        assert_eq!(hold, (!kept).then_some(Some(ASKS)));
    }
    Ok(())
}

#[test]
fn a_drive_read_again_still_has_the_game_that_asks_questions() -> ImportResult {
    let (mut console, _) = asking()?;
    console.press(Action::Accept);
    console.press(Action::Accept);
    let screen = *console.screen();
    let id = game(console.recent()[0])?.id;
    console.import(Report::Removed { id, kept: None });
    assert!(console.shell.import().running_scan(DriveId(1)).is_some());
    assert_eq!(console.transfer_option(), Some(TransferAction::Open));
    assert_eq!(*console.screen(), screen);
    console.scanned(1, Some(&found(&[])?));
    assert_eq!(console.transfer_option(), Some(TransferAction::Remove));
    assert_eq!(*console.screen(), Screen::Add { dialog: None });
    Ok(())
}

#[test]
fn the_open_game_closes_before_the_questions_of_another() -> ImportResult {
    let (mut console, id) = asking()?;
    console.press(Action::Guide);
    console.input(Input::Foreground(None));
    console.suspend(0, UNIT);
    for action in [Action::Down, Action::Accept, Action::Up, Action::Accept] {
        console.press(action);
    }
    console.press(Action::Accept);
    console.press(Action::Accept);
    console.press(Action::Right);
    assert_eq!(console.press(Action::Accept), [Effect::StopGame]);
    let effects = console.input(Input::GameExited(Exit::Normal));
    assert!(
        effects.contains(&Effect::Transfer(Order::Open(id))),
        "{effects:?}"
    );
    Ok(())
}

#[test]
fn an_import_leaves_a_game_that_asks_questions_to_the_transfers() -> ImportResult {
    let games = found(&[Finding::new("One")])?;
    let mut console = Console::new(3)?;
    console.copy(&games);
    let transfer = held_back(&games, ASKS)?;
    let id = transfer.id;
    console.import(Report::Held(transfer));
    console.import(Report::Finished(report_of(ImportEnd::Completed, 0)?));
    assert_eq!(console.step(), Some(ImportStep::Done));
    let outcome = console.shell.import().outcome().ok_or("it ended")?;
    assert_eq!((outcome.held(), outcome.imported()), (1, 0));
    assert_eq!(console.shell.listed(), [Listed::Transfer(id)]);
    Ok(())
}

#[test]
fn the_next_window_of_a_game_that_asks_comes_back_by_itself() -> ImportResult {
    let (mut console, id) = asking()?;
    console.open_questions(id);
    let gone = || Input::GameGone(INSTALLER.into());
    let mapped = || Input::GameMapped(INSTALLER.into());

    assert_eq!(console.input(gone()), []);
    assert_eq!(*console.screen(), home());
    let instance = INSTALLER.to_owned();
    assert_eq!(console.input(mapped()), [Effect::ShowGame { instance }]);
    assert_eq!(*console.screen(), Screen::Playing);

    console.input(gone());
    console.settle();
    console.press(Action::Down);
    assert_eq!(console.input(mapped()), [Effect::PauseGame]);
    assert_eq!(*console.screen(), home());
    assert!(console.shell.installer_waits(id));

    // Its window closed as HOME was pressed: it is not left paused.
    assert_eq!(console.input(gone()), [Effect::ResumeGame]);
    Ok(())
}

#[test]
fn a_window_does_not_answer_whether_to_stop_installing() -> ImportResult {
    let (mut console, id) = asking()?;
    console.open_questions(id);
    console.input(Input::GameGone(INSTALLER.into()));
    console.settle();
    for action in [Action::Down, Action::Accept, Action::Up, Action::Accept] {
        console.press(action);
    }
    assert!(console.shell.transfers_open());
    console.press(Action::Quick);
    while console.shell.menu_entry() != Some(MenuEntry::CloseGame) {
        console.press(Action::Down);
    }
    console.press(Action::Accept);
    let asked = *console.screen();

    let mapped = console.input(Input::GameMapped(INSTALLER.into()));
    assert_eq!(mapped, [Effect::PauseGame]);
    assert_eq!(*console.screen(), asked);
    Ok(())
}

#[test]
fn a_game_that_installs_without_a_window_can_be_stopped() -> ImportResult {
    let (mut console, id) = asking()?;
    console.open_questions(id);
    console.input(Input::GameGone(INSTALLER.into()));
    console.settle();
    console.press(Action::Quick);
    let entries = console.shell.menu_entries();
    assert!(entries.contains(&MenuEntry::CloseGame), "{entries:?}");
    Ok(())
}
