//! Conformance of the state machine to the navigation graph,
//! `docs/design/navigation.toml` ([ADR 0025](../../../../docs/adr/0025-navigation-graph-tooling.md)).
//!
//! Each state of the shell maps to a node of the graph ([`view`]). A walk
//! visits every state the shell reaches from its start states through the
//! inputs it takes: the buttons, the passage of time, and what the
//! supervisor, the compositor and logind report, each where it can happen.
//! It follows the graph's navigation stack along, and checks every step
//! against it: the node the shell shows exists; A, B and HOME lead where the
//! node's actions, `back` and `home` say, an action counting only while its
//! `when` holds; the entries, buttons, tiles and rows the shell shows are
//! those the node's actions name while one of them holds, but for the
//! [`GAPS`] and [`BUTTON_GAPS`]; a system event leads where an `event:` action
//! of a node on the stack or a global event says; and focus lands on the
//! node's `entry.fresh` on a fresh entry, on its `entry.return` on a return,
//! and stays where it was otherwise. The walk reaches exactly the nodes the
//! shell implements, [`IMPLEMENTED`]. An event the graph does not know is a
//! failure.
//!
//! The walk stops at a number of inputs other than moves, which it takes
//! in any number: the combinations of a session, the order of the recent
//! row and the focus have no practical bound. The displays, which change the
//! rows of the HOME menu, home's system row with the Settings screen it
//! opens, the USB drives with the Import screen, home's profile button with
//! the Profiles screen, the options of a game, and the idle timers, over
//! Profiles and "Who's playing?" too, each have walks of their own.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, SystemTime};

use std::sync::Arc;

use hearth_design::avatars::COLLECTIONS;
use hearth_games::{Exit, InvalidGameId};
use hearth_library::{
    Candidate, DriveContents, ImportEnd, ImportReport, Interruption, MAX_PROFILES, STORAGE_RESERVE,
};

use super::text_entry::{Key, Placed};
use super::*;
use crate::drives::{Drive, DriveId};
use crate::importer::tests::{Finding, found};
use crate::importer::{Found, Report};
use crate::library::tests::library;
use crate::profiles::Player;
use crate::profiles::tests::{players, profile};
use crate::settings::{ScreenOff, SleepAfter};

const GRAPH: &str = include_str!("../../../../docs/design/navigation.toml");
/// A walk that reaches more states than this has lost its bounds.
const MAX_STATES: usize = 500_000;
const COLUMNS: usize = 6;
/// The nodes the walks reach.
const IMPLEMENTED: [&str; 36] = [
    ABOUT,
    ADD_PROFILE,
    "Asleep",
    CONFIRM_CLOSE,
    CONFIRM_SWITCH,
    CONFIRM_SWITCH_PROFILE,
    GAME_DETAILS,
    GAME_OPTIONS,
    "HOME menu",
    HOME_LIBRARY,
    HOME_RECENT,
    IMPORT_CHOOSE,
    IMPORT_COPY,
    IMPORT_DONE,
    IMPORT_DRIVE_REMOVED,
    "Import: No drive",
    "Import: Nothing found",
    IMPORT_READING,
    "Import: Several drives",
    IMPORT_STORAGE_FULL,
    "Import: Unreadable",
    IMPORT_HELP,
    IDLE,
    LAUNCHING,
    LAUNCHING_SPINNER,
    "Playing",
    POWER_MENU,
    PROFILE_PAGE,
    PROFILE_PICTURE,
    PROFILES,
    REMOVE_PROFILE,
    SETTINGS,
    SHUTTING_DOWN,
    STOP_IMPORTING,
    TEXT_ENTRY,
    WHO_PLAYS,
];
/// Elements of the implemented nodes that the shell does not show yet: a
/// node and the `on` value of its actions. One that shows fails the walk
/// until it leaves this list.
const GAPS: [(&str, &str); 26] = [
    (GAME_DETAILS, "row:Remove game"),
    (GAME_OPTIONS, "entry:Remove game"),
    (GAME_OPTIONS, "row:toggle"),
    ("HOME menu", "row:Layout"),
    (SETTINGS, "row:controller"),
    (SETTINGS, "row:Button layout"),
    (SETTINGS, "row:Change player order"),
    (SETTINGS, "row:Pair a controller"),
    (SETTINGS, "row:Pair headphones"),
    (SETTINGS, "row:audio-device"),
    (SETTINGS, "row:Screen arrangement"),
    (SETTINGS, "row:How to prepare a USB drive"),
    (SETTINGS, "row:Language"),
    (SETTINGS, "row:Time zone"),
    (SETTINGS, "row:Date and time"),
    (SETTINGS, "row:System update"),
    (SETTINGS, "row:Factory reset"),
    (SETTINGS, "row:Games on the console"),
    (SETTINGS, "row:Saves without a game"),
    (SETTINGS, "row:Import games"),
    (SETTINGS, "row:network"),
    (SETTINGS, "row:Other network"),
    (ABOUT, "row:Legal notices"),
    (ABOUT, "row:Open-source licences"),
    (IMPORT_CHOOSE, "row:Manage storage"),
    (IMPORT_STORAGE_FULL, "row:Manage storage"),
];

/// The buttons other than A that do nothing yet on an implemented node.
const BUTTON_GAPS: [(&str, &str); 1] = [(HOME_LIBRARY, "Y")];

/// Where a walk starts: the inputs that lead there from home, the node they
/// end on and whether a game is open then.
struct Start {
    path: &'static [Symbol],
    node: &'static str,
    game_open: bool,
}

const AT_HOME: Start = Start {
    path: &[],
    node: HOME_RECENT,
    game_open: false,
};
/// A walk: a library, its start states, and the inputs other than moves from there.
struct Plan {
    games: usize,
    starts: &'static [Start],
    depth: usize,
    /// Whether the console has a panel of its own and an external display
    /// comes and goes.
    displays: bool,
    can_sleep: bool,
    /// Whether the walk goes to home's system row, and to Settings and
    /// Import from it.
    system_row: bool,
    /// Whether USB drives come and go.
    drives: bool,
    /// The profiles of the console at first.
    profiles: usize,
    /// Whether the walk goes to home's profile button, and to Profiles from
    /// it.
    profile_button: bool,
    /// Whether the walk presses ≡.
    options: bool,
    /// The values of the idle timers.
    timers: (ScreenOff, SleepAfter),
}

/// 3 games leave empty slots; one more than the slots brings the Library
/// tile, and with it a library to launch, resume and switch games from.
const PLANS: [Plan; 15] = [
    Plan {
        games: 3,
        starts: &[AT_HOME],
        depth: 11,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: ATTENDED,
    },
    Plan {
        games: ROW_SLOTS + 1,
        starts: &[
            AT_HOME,
            Start {
                path: &SUSPENDED,
                node: HOME_RECENT,
                game_open: true,
            },
            Start {
                path: &LIBRARY,
                node: HOME_LIBRARY,
                game_open: false,
            },
            Start {
                path: &LIBRARY_SUSPENDED,
                node: HOME_LIBRARY,
                game_open: true,
            },
        ],
        depth: 5,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: ATTENDED,
    },
    Plan {
        games: 1,
        starts: &[
            AT_HOME,
            Start {
                path: &SUSPENDED,
                node: HOME_RECENT,
                game_open: true,
            },
        ],
        depth: 6,
        displays: true,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: ATTENDED,
    },
    // The power key opens the power menu instead.
    Plan {
        games: 1,
        starts: &[
            AT_HOME,
            Start {
                path: &SUSPENDED,
                node: HOME_RECENT,
                game_open: true,
            },
        ],
        depth: 6,
        displays: false,
        can_sleep: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: ATTENDED,
    },
    Plan {
        games: 1,
        starts: &[
            Start {
                path: &SETTINGS_OPEN,
                node: SETTINGS,
                game_open: false,
            },
            Start {
                path: &SETTINGS_SUSPENDED,
                node: SETTINGS,
                game_open: true,
            },
        ],
        depth: 5,
        displays: true,
        can_sleep: true,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: ATTENDED,
    },
    Plan {
        games: 1,
        starts: &[
            Start {
                path: &IMPORT_OPEN,
                node: "Import: No drive",
                game_open: false,
            },
            Start {
                path: &IMPORT_COPIES,
                node: IMPORT_COPY,
                game_open: false,
            },
            Start {
                path: &IMPORT_SUSPENDED,
                node: IMPORT_COPY,
                game_open: true,
            },
        ],
        depth: 4,
        displays: false,
        can_sleep: true,
        system_row: true,
        drives: true,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: ATTENDED,
    },
    // "Who's playing?" comes before every game that starts.
    Plan {
        games: 2,
        starts: &[
            AT_HOME,
            Start {
                path: &SUSPENDED_BY_ONE,
                node: HOME_RECENT,
                game_open: true,
            },
        ],
        depth: 6,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 2,
        profile_button: false,
        options: false,
        timers: ATTENDED,
    },
    Plan {
        games: 2,
        starts: &[
            Start {
                path: &PROFILES_OPEN,
                node: PROFILES,
                game_open: false,
            },
            Start {
                path: &PROFILES_SUSPENDED,
                node: PROFILES,
                game_open: true,
            },
        ],
        depth: 5,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: true,
        options: false,
        timers: ATTENDED,
    },
    // One less than a console holds.
    Plan {
        games: 1,
        starts: &[Start {
            path: &PROFILES_OPEN,
            node: PROFILES,
            game_open: false,
        }],
        depth: 4,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: MAX_PROFILES - 1,
        profile_button: true,
        options: false,
        timers: ATTENDED,
    },
    Plan {
        games: ROW_SLOTS + 1,
        starts: &[
            Start {
                path: &OPTIONS,
                node: GAME_OPTIONS,
                game_open: false,
            },
            Start {
                path: &OPTIONS_SUSPENDED,
                node: GAME_OPTIONS,
                game_open: true,
            },
            Start {
                path: &OPTIONS_OTHER_SUSPENDED,
                node: GAME_OPTIONS,
                game_open: true,
            },
            Start {
                path: &LIBRARY_OPTIONS_SUSPENDED,
                node: GAME_OPTIONS,
                game_open: true,
            },
        ],
        depth: 4,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: true,
        timers: ATTENDED,
    },
    // The options of a game with several profiles, one of them waiting to
    // become the current one or not.
    Plan {
        games: 2,
        starts: &[
            Start {
                path: &OPTIONS,
                node: GAME_OPTIONS,
                game_open: false,
            },
            Start {
                path: &OPTIONS_SUSPENDED_BY_ONE,
                node: GAME_OPTIONS,
                game_open: true,
            },
            Start {
                path: &OPTIONS_OTHER_SUSPENDED_BY_ONE,
                node: GAME_OPTIONS,
                game_open: true,
            },
            Start {
                path: &OPTIONS_PROFILE_WAITING,
                node: GAME_OPTIONS,
                game_open: false,
            },
        ],
        depth: 4,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 2,
        profile_button: true,
        options: true,
        timers: ATTENDED,
    },
    // The console left alone, where it can sleep and where it cannot.
    Plan {
        games: 1,
        starts: &IDLE_STARTS,
        depth: 5,
        displays: false,
        can_sleep: true,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: DEFAULT_TIMERS,
    },
    Plan {
        games: 1,
        starts: &IDLE_STARTS,
        depth: 5,
        displays: false,
        can_sleep: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: DEFAULT_TIMERS,
    },
    // Asleep before its screen turns off.
    Plan {
        games: 1,
        starts: &IDLE_STARTS,
        depth: 5,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        timers: (ScreenOff::Never, SleepAfter::TenMinutes),
    },
    // Profiles, a change of profile that waits and "Who's playing?", left
    // alone.
    Plan {
        games: 2,
        starts: &[
            AT_HOME,
            Start {
                path: &SUSPENDED_BY_ONE,
                node: HOME_RECENT,
                game_open: true,
            },
            Start {
                path: &PROFILES_OPEN,
                node: PROFILES,
                game_open: false,
            },
            Start {
                path: &PROFILES_SUSPENDED_BY_ONE,
                node: PROFILES,
                game_open: true,
            },
        ],
        depth: 5,
        displays: false,
        can_sleep: true,
        system_row: false,
        drives: false,
        profiles: 2,
        profile_button: true,
        options: false,
        timers: DEFAULT_TIMERS,
    },
];

/// The timers never fire.
const ATTENDED: (ScreenOff, SleepAfter) = (ScreenOff::Never, SleepAfter::Never);
const DEFAULT_TIMERS: (ScreenOff, SleepAfter) = (ScreenOff::FiveMinutes, SleepAfter::ThirtyMinutes);

const IDLE_STARTS: [Start; 2] = [
    AT_HOME,
    Start {
        path: &SUSPENDED,
        node: HOME_RECENT,
        game_open: true,
    },
];

/// A display of the walk.
struct TestDisplay {
    id: u32,
    connector: &'static str,
    built_in: bool,
}

const PANEL: TestDisplay = TestDisplay {
    id: 1,
    connector: "eDP-1",
    built_in: true,
};
/// It returns under the same id, which keeps the states few.
const EXTERNAL: TestDisplay = TestDisplay {
    id: 2,
    connector: "HDMI-A-1",
    built_in: false,
};

impl TestDisplay {
    fn display(&self) -> Display {
        Display {
            id: self.id,
            connector: self.connector.into(),
            built_in: self.built_in,
            identity: None,
        }
    }

    /// What the compositor says when only this display is enabled.
    fn enabled_alone(&self) -> DisplayEvent {
        DisplayEvent::Configured {
            serial: 0,
            configuration: Configuration {
                enabled: vec![self.id],
                primary: Some(self.id),
            },
        }
    }
}

/// The first game of the row, played, then suspended behind home.
const SUSPENDED: [Symbol; 6] = [
    Symbol::A,
    Symbol::Started,
    Symbol::Mapped,
    Symbol::Home,
    Symbol::Move(Direction::Down),
    Symbol::A,
];
/// As [`SUSPENDED`], the first of several profiles playing.
const SUSPENDED_BY_ONE: [Symbol; 1 + SUSPENDED.len()] = then([Symbol::A], SUSPENDED);
/// Profiles, opened from its button.
const PROFILES_OPEN: [Symbol; 2] = [Symbol::Move(Direction::Up), Symbol::A];
const PROFILES_SUSPENDED: [Symbol; SUSPENDED.len() + PROFILES_OPEN.len()] =
    then(SUSPENDED, PROFILES_OPEN);
/// As [`PROFILES_SUSPENDED`], with several profiles.
const PROFILES_SUSPENDED_BY_ONE: [Symbol; SUSPENDED_BY_ONE.len() + PROFILES_OPEN.len()] =
    then(SUSPENDED_BY_ONE, PROFILES_OPEN);
/// The library, opened from its tile.
const LIBRARY: [Symbol; ROW_SLOTS + 1] = {
    let mut path = [Symbol::Move(Direction::Right); ROW_SLOTS + 1];
    path[ROW_SLOTS] = Symbol::A;
    path
};
const LIBRARY_SUSPENDED: [Symbol; SUSPENDED.len() + LIBRARY.len()] = then(SUSPENDED, LIBRARY);
/// Settings, opened from the system row.
const SETTINGS_OPEN: [Symbol; 3] = [
    Symbol::Move(Direction::Down),
    Symbol::Move(Direction::Right),
    Symbol::A,
];
const SETTINGS_SUSPENDED: [Symbol; SUSPENDED.len() + SETTINGS_OPEN.len()] =
    then(SUSPENDED, SETTINGS_OPEN);
/// Import, opened from the system row.
const IMPORT_OPEN: [Symbol; 2] = [Symbol::Move(Direction::Down), Symbol::A];
/// The copy of the games of a drive, but for one that does not fit.
const IMPORT_COPIES: [Symbol; IMPORT_OPEN.len() + COPY.len()] = then(IMPORT_OPEN, COPY);
const IMPORT_SUSPENDED: [Symbol; SUSPENDED.len() + IMPORT_COPIES.len()] =
    then(SUSPENDED, IMPORT_COPIES);
const COPY: [Symbol; 6] = [
    Symbol::Plug,
    Symbol::Scanned(Scanned::Games),
    Symbol::Move(Direction::Down),
    Symbol::A,
    Symbol::Move(Direction::Up),
    Symbol::A,
];
/// The most drives connected at once.
const DRIVES: usize = 3;
/// How many pictures of profiles the walk goes through: they lead to the same
/// places.
const PICTURES: usize = 2;

/// The options of the first game of the row, then of the second.
const OPTIONS: [Symbol; 1] = [Symbol::Options];
const OPTIONS_SUSPENDED: [Symbol; SUSPENDED.len() + 1] = then(SUSPENDED, OPTIONS);
const OPTIONS_OTHER_SUSPENDED: [Symbol; SUSPENDED.len() + 2] =
    then(SUSPENDED, [Symbol::Move(Direction::Right), Symbol::Options]);
const LIBRARY_OPTIONS_SUSPENDED: [Symbol; LIBRARY_SUSPENDED.len() + 1] =
    then(LIBRARY_SUSPENDED, OPTIONS);
/// As the paths above, the first of several profiles playing.
const OPTIONS_SUSPENDED_BY_ONE: [Symbol; SUSPENDED_BY_ONE.len() + 1] =
    then(SUSPENDED_BY_ONE, OPTIONS);
const OPTIONS_OTHER_SUSPENDED_BY_ONE: [Symbol; SUSPENDED_BY_ONE.len() + 2] = then(
    SUSPENDED_BY_ONE,
    [Symbol::Move(Direction::Right), Symbol::Options],
);
/// The options of the second game of the row, while the first one closes for
/// the second profile.
const OPTIONS_PROFILE_WAITING: [Symbol; PROFILES_SUSPENDED_BY_ONE.len() + 8] = then(
    PROFILES_SUSPENDED_BY_ONE,
    [
        Symbol::Move(Direction::Right),
        Symbol::A,
        Symbol::Move(Direction::Right),
        Symbol::A,
        Symbol::B,
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Right),
        Symbol::Options,
    ],
);

/// The path `second` after the path `first`; `LENGTH` is that of both.
const fn then<const FIRST: usize, const SECOND: usize, const LENGTH: usize>(
    first: [Symbol; FIRST],
    second: [Symbol; SECOND],
) -> [Symbol; LENGTH] {
    let mut path = [Symbol::A; LENGTH];
    let mut index = 0;
    while index < LENGTH {
        path[index] = if index < FIRST {
            first[index]
        } else {
            second[index - FIRST]
        };
        index += 1;
    }
    path
}

const VOLUME: Volume = Volume {
    percent: 50,
    muted: false,
};
const BRIGHTNESS: u8 = 50;

const HOME_RECENT: &str = "Home Recent";
const HOME_LIBRARY: &str = "Home Library";
const LAUNCHING: &str = "Launching";
const LAUNCHING_SPINNER: &str = "Launching (spinner)";
const CONFIRM_SWITCH: &str = "Confirm (switch)";
const CONFIRM_CLOSE: &str = "Confirm (close)";
const POWER_MENU: &str = "Power menu";
const SHUTTING_DOWN: &str = "Shutting down";
const SETTINGS: &str = "Settings";
const GAME_OPTIONS: &str = "Game options";
const GAME_DETAILS: &str = "Game details";
const IDLE: &str = "Idle";
const ABOUT: &str = "About";
const IMPORT_READING: &str = "Import: Reading";
const IMPORT_CHOOSE: &str = "Import: Choose";
const IMPORT_COPY: &str = "Import: Copy";
const IMPORT_DONE: &str = "Import: Done";
const IMPORT_DRIVE_REMOVED: &str = "Import: Drive removed";
const IMPORT_STORAGE_FULL: &str = "Import: Storage full";
const IMPORT_HELP: &str = "Import help";
const STOP_IMPORTING: &str = "Stop importing";
const PROFILES: &str = "Profiles";
const PROFILE_PAGE: &str = "Profile page";
const PROFILE_PICTURE: &str = "Profile picture";
const ADD_PROFILE: &str = "Add a profile";
const REMOVE_PROFILE: &str = "Remove profile";
const CONFIRM_SWITCH_PROFILE: &str = "Confirm (switch profile)";
const TEXT_ENTRY: &str = "Text entry";
const WHO_PLAYS: &str = "Who's playing";

type Error = Box<dyn std::error::Error>;

/// The parts of the graph the walk reads.
struct Graph {
    root: String,
    home_menu: String,
    playing: String,
    nodes: HashMap<String, Node>,
    globals: Vec<Global>,
}

struct Node {
    kind: String,
    /// The flow it is a state of: the states of a flow replace one another.
    flow: Option<String>,
    phases: Vec<String>,
    back: String,
    /// Whether B first leaves an inner level of the node.
    back_inner: bool,
    home: String,
    home_else: Option<String>,
    ends_with_game: bool,
    ended_by_events: bool,
    fresh: String,
    back_to: String,
    actions: Vec<Edge>,
}

struct Edge {
    button: String,
    on: Option<String>,
    when: Vec<Condition>,
    target: Option<String>,
    clears_stack: bool,
    closes_layers: bool,
    /// Whether it asks something of logind.
    request: bool,
}

/// One condition of a `when`.
struct Condition {
    name: String,
    /// Whether it must hold, or not hold (`not `).
    holds: bool,
}

struct Global {
    event: String,
    phases: Vec<String>,
    when: Vec<Condition>,
    target: Option<String>,
    over_menu_if_playing: bool,
    closes_layers: bool,
}

fn string(table: &toml::Table, key: &str) -> Option<String> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
}

fn required(table: &toml::Table, key: &str) -> Result<String, Error> {
    string(table, key).ok_or_else(|| format!("no `{key}` in {table:?}").into())
}

fn flag(table: &toml::Table, key: &str) -> bool {
    table
        .get(key)
        .and_then(toml::Value::as_bool)
        .unwrap_or(false)
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    match value {
        Some(toml::Value::String(one)) => vec![one.clone()],
        Some(toml::Value::Array(many)) => many
            .iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

/// The conditions of a table's `when`; none when it has none.
fn conditions(table: &toml::Table) -> Vec<Condition> {
    string(table, "when")
        .iter()
        .flat_map(|when| when.split(", "))
        .map(|condition| match condition.strip_prefix("not ") {
            Some(name) => Condition {
                name: name.to_owned(),
                holds: false,
            },
            None => Condition {
                name: condition.to_owned(),
                holds: true,
            },
        })
        .collect()
}

fn tables<'a>(table: &'a toml::Table, key: &str) -> impl Iterator<Item = &'a toml::Table> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
}

impl Graph {
    fn parse(text: &str) -> Result<Self, Error> {
        let file: toml::Table = text.parse()?;
        let meta = file
            .get("meta")
            .and_then(toml::Value::as_table)
            .ok_or("no [meta]")?;
        let mut nodes = HashMap::new();
        for node in tables(&file, "node") {
            let entry = node
                .get("entry")
                .and_then(toml::Value::as_table)
                .ok_or("a node without entry")?;
            let mut phases = strings(node.get("phase"));
            if phases.is_empty() {
                phases.push("shell".into());
            }
            let actions = tables(node, "action")
                .map(|action| {
                    Ok(Edge {
                        button: required(action, "button")?,
                        on: string(action, "on"),
                        when: conditions(action),
                        target: string(action, "target"),
                        clears_stack: flag(action, "clears_stack"),
                        closes_layers: flag(action, "closes_layers"),
                        request: action.contains_key("request"),
                    })
                })
                .collect::<Result<_, Error>>()?;
            nodes.insert(
                required(node, "id")?,
                Node {
                    kind: required(node, "kind")?,
                    flow: string(node, "flow"),
                    phases,
                    back: string(node, "back").unwrap_or_default(),
                    back_inner: node.contains_key("back_inner"),
                    home: string(node, "home").unwrap_or_default(),
                    home_else: string(node, "home_else"),
                    ends_with_game: flag(node, "ends_with_game"),
                    ended_by_events: flag(node, "ended_by_events"),
                    fresh: required(entry, "fresh")?,
                    back_to: required(entry, "return")?,
                    actions,
                },
            );
        }
        let globals = tables(&file, "global_event")
            .map(|global| {
                Ok(Global {
                    event: required(global, "event")?,
                    phases: strings(global.get("phases")),
                    when: conditions(global),
                    target: string(global, "target"),
                    over_menu_if_playing: string(global, "over").as_deref()
                        == Some("home-menu-if-playing"),
                    closes_layers: flag(global, "closes_layers"),
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            root: required(meta, "root")?,
            home_menu: required(meta, "home_menu")?,
            playing: required(meta, "playing")?,
            nodes,
            globals,
        })
    }

    fn node(&self, id: &str) -> Result<&Node, String> {
        self.nodes
            .get(id)
            .ok_or_else(|| format!("`{id}` is not a node of the graph"))
    }

    /// Whether a node stays over a node whose event replaces it: the HOME
    /// menu, and the nodes of system events.
    fn stays(&self, id: &str) -> bool {
        id == self.home_menu
            || self
                .globals
                .iter()
                .any(|global| global.target.as_deref() == Some(id))
    }

    fn is_layer(&self, id: &str) -> bool {
        self.is(id, "layer")
    }

    fn is(&self, id: &str, kind: &str) -> bool {
        self.nodes.get(id).is_some_and(|node| node.kind == kind)
    }

    /// Whether a node of `stack` opened on a game of the screen under it.
    fn about_a_game(&self, stack: &[Entry]) -> bool {
        stack.windows(2).any(|pair| {
            self.nodes.get(&pair[0].node).is_some_and(|under| {
                under.actions.iter().any(|edge| {
                    edge.on.as_deref() == Some("game")
                        && edge.target.as_deref() == Some(&pair[1].node)
                })
            })
        })
    }

    /// Shows `target` on top of `stack`, in place of another state of its
    /// flow.
    fn show(&self, stack: &mut Vec<Entry>, target: &str) {
        let flow = |id: &str| self.nodes.get(id).and_then(|node| node.flow.as_ref());
        if flow(target).is_some() && stack.last().and_then(|top| flow(&top.node)) == flow(target) {
            stack.pop();
        }
        if stack.last().is_none_or(|top| top.node != target) {
            stack.push(Entry::new(target));
        }
    }
}

/// A focusable element, as an `on` value names it, and its stable id.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Element {
    kind: &'static str,
    name: Option<&'static str>,
    /// What the graph calls the elements that behave alike, such as the
    /// `value` of `row:value`.
    class: Option<&'static str>,
    /// Whether it is one level into its node, where B goes back out.
    inner: bool,
    /// Whether it stands for the value in effect among the choices.
    current: bool,
    id: String,
}

impl Element {
    fn game(game: usize) -> Self {
        Self {
            kind: "game",
            name: None,
            class: None,
            inner: false,
            current: false,
            id: format!("game:{game}"),
        }
    }

    /// A row of a list, which the graph names by its class.
    fn listed(class: &'static str, id: impl std::fmt::Display) -> Self {
        Self {
            kind: "row",
            name: None,
            class: Some(class),
            inner: false,
            current: false,
            id: format!("{class}:{id}"),
        }
    }

    fn named(kind: &'static str, name: &'static str) -> Self {
        Self {
            kind,
            name: Some(name),
            class: None,
            inner: false,
            current: false,
            id: format!("{kind}:{name}"),
        }
    }

    /// A choice of a value, `current` the one in effect.
    fn choice(id: impl std::fmt::Display, current: bool) -> Self {
        Self {
            current,
            ..Self::listed("choice", id)
        }
    }

    fn section(section: Section) -> Self {
        Self {
            class: Some("section"),
            ..Self::named(
                "row",
                match section {
                    Section::Display => "Display",
                    Section::Controllers => "Controllers",
                    Section::System => "System",
                },
            )
        }
    }

    fn setting(row: SettingsRow) -> Self {
        Self {
            class: match row.kind() {
                RowKind::Value => Some("value"),
                RowKind::Toggle => Some("toggle"),
                RowKind::Page(_) => None,
            },
            inner: true,
            ..Self::named(
                "row",
                match row {
                    SettingsRow::InterfaceSize => "Interface size",
                    SettingsRow::ScreenOff => "Screen off after",
                    SettingsRow::SleepAfter => "Sleep after",
                    SettingsRow::Picture => "Picture",
                    SettingsRow::Surround => "Around the picture",
                    SettingsRow::FillScreen => "Fill the screen",
                    SettingsRow::Screen => "Screen",
                    SettingsRow::ButtonsInGames => "Buttons in games",
                    SettingsRow::Vibration => "Vibration",
                    SettingsRow::ReducedMotion => "Reduced motion",
                    SettingsRow::About => "About",
                },
            )
        }
    }

    /// Whether an action's `on` value accepts the element: the kind alone,
    /// or the kind and the name or the class.
    fn accepted_by(&self, on: &str) -> bool {
        on == self.kind
            || [self.name, self.class]
                .into_iter()
                .flatten()
                .any(|name| on == format!("{}:{name}", self.kind))
    }
}

/// What the shell shows, as the graph names it.
struct View {
    node: &'static str,
    elements: Vec<Element>,
    focus: Option<Element>,
}

/// The node of the graph the shell shows, its elements and its focus.
fn view(shell: &Shell) -> View {
    if shell.sleep == Sleep::Asleep {
        return View {
            node: "Asleep",
            elements: Vec::new(),
            focus: None,
        };
    }
    if shell.idle.is_idle() {
        return View {
            node: IDLE,
            elements: Vec::new(),
            focus: None,
        };
    }
    let dialog = |dialog: &Dialog| {
        let (node, confirm) = match dialog.confirm {
            Confirm::Switch { .. } => (CONFIRM_SWITCH, "Close and play"),
            Confirm::Close => (CONFIRM_CLOSE, "Close"),
            Confirm::StopImport => (STOP_IMPORTING, "Stop"),
            Confirm::SwitchProfile { .. } => (CONFIRM_SWITCH_PROFILE, "Close and switch"),
            Confirm::RemoveProfile => (REMOVE_PROFILE, "Remove"),
        };
        let elements = vec![
            Element::named("button", "Cancel"),
            Element::named("button", confirm),
        ];
        let focus = elements[usize::from(dialog.focus == DialogButton::Confirm)].clone();
        View {
            node,
            elements,
            focus: Some(focus),
        }
    };
    if shell.power_menu().is_some() {
        let row = |row| match row {
            PowerRequest::Sleep => Element::named("row", "Sleep"),
            PowerRequest::Restart => Element::named("row", "Restart"),
            PowerRequest::PowerOff => Element::named("row", "Power off"),
        };
        return View {
            node: POWER_MENU,
            elements: shell.power_rows().into_iter().map(row).collect(),
            focus: shell.power_menu().map(row),
        };
    }
    if let Some((_, entry)) = shell.text_entry().filter(|_| shell.is_typing()) {
        return text_entry_view(entry);
    }
    match &shell.screen {
        Screen::ShuttingDown => View {
            node: SHUTTING_DOWN,
            elements: Vec::new(),
            focus: None,
        },
        Screen::Home {
            dialog: Some(shown),
            ..
        }
        | Screen::Import {
            dialog: Some(shown),
        }
        | Screen::Profiles {
            dialog: Some(shown),
        }
        | Screen::HomeMenu {
            dialog: Some(shown),
            ..
        } => dialog(shown),
        Screen::Home { dialog: None, .. } if let Some((_, focus)) = shell.who_plays() => {
            let elements = profile_choices(shell, shell.profiles().next_index());
            View {
                node: WHO_PLAYS,
                focus: elements.get(focus).cloned(),
                elements,
            }
        }
        Screen::Home {
            options: Some(options),
            dialog: None,
        } => options_view(shell, options),
        Screen::Home {
            options: None,
            dialog: None,
        } => {
            let (node, elements, focus) = home_elements(shell);
            View {
                node,
                focus: elements.get(focus).cloned(),
                elements,
            }
        }
        Screen::Settings => settings_view(shell),
        Screen::Import { dialog: None } => import_view(shell.import()),
        Screen::Profiles { dialog: None } => profiles_view(shell),
        Screen::Launching { game, spinner, .. } => {
            let (_, elements, focus) = home_elements(shell);
            View {
                node: match spinner {
                    Spinner::Waiting { .. } => LAUNCHING,
                    Spinner::Shown => LAUNCHING_SPINNER,
                },
                elements: vec![Element::game(*game)],
                focus: elements.get(focus).cloned(),
            }
        }
        Screen::Playing => View {
            node: "Playing",
            elements: Vec::new(),
            focus: None,
        },
        Screen::HomeMenu { dialog: None, .. } => {
            let entry = |entry| match entry {
                MenuEntry::Resume => Element::named("entry", "Resume"),
                MenuEntry::Home => Element::named("entry", "Home"),
                MenuEntry::CloseGame => Element::named("entry", "Close game"),
                MenuEntry::Volume => Element::named("row", "Volume"),
                MenuEntry::Screen => Element::named("row", "Screen"),
                MenuEntry::Brightness => Element::named("row", "Brightness"),
                MenuEntry::Sleep => Element::named("entry", "Sleep"),
                MenuEntry::Power => Element::named("entry", "Power"),
            };
            View {
                node: "HOME menu",
                elements: shell.menu_entries().into_iter().map(entry).collect(),
                focus: shell.menu_entry().map(entry),
            }
        }
    }
}

/// Text entry, whose keys are its elements. The graph names the one the focus
/// starts on.
fn text_entry_view(entry: &TextEntry) -> View {
    let key = |(index, placed): (usize, &Placed)| Element {
        kind: "key",
        name: None,
        class: (placed.key == Key::Char('g')).then_some("G"),
        inner: false,
        current: false,
        id: format!("key:{index}"),
    };
    let elements: Vec<_> = entry.keys().iter().enumerate().map(key).collect();
    View {
        node: TEXT_ENTRY,
        focus: entry.focus().and_then(|focus| elements.get(focus).cloned()),
        elements,
    }
}

/// The options panel, or the details page over it.
fn options_view(shell: &Shell, options: &Options) -> View {
    if options.details {
        return View {
            node: GAME_DETAILS,
            elements: Vec::new(),
            focus: None,
        };
    }
    let entry = |entry| {
        let name = match entry {
            GameOption::Play if shell.suspended_game() == Some(options.game) => "Resume",
            GameOption::Play => "Play",
            GameOption::Details => "Game details",
            GameOption::Close => "Close game",
        };
        Element::named("entry", name)
    };
    View {
        node: GAME_OPTIONS,
        elements: shell.option_entries().into_iter().map(entry).collect(),
        focus: Some(entry(options.focus)),
    }
}

/// The Settings screen, with the rows of every section: the screen shows
/// those of one at a time.
fn settings_view(shell: &Shell) -> View {
    let screen = shell.settings_screen();
    let focus = match screen.place() {
        Place::Page(Page::About) => {
            return View {
                node: ABOUT,
                elements: Vec::new(),
                focus: None,
            };
        }
        Place::Sections => Some(Element::section(screen.section())),
        Place::Rows => shell.settings_row().map(Element::setting),
    };
    let rows = Section::ALL
        .into_iter()
        .flat_map(|section| section.rows(shell.conditions()));
    View {
        node: SETTINGS,
        elements: Section::ALL
            .into_iter()
            .map(Element::section)
            .chain(rows.map(Element::setting))
            .collect(),
        focus,
    }
}

fn profile_choices(shell: &Shell, marked: usize) -> Vec<Element> {
    shell
        .profiles()
        .listed()
        .enumerate()
        .map(|(index, profile)| Element::choice(profile.id, index == marked))
        .collect()
}

fn profiles_view(shell: &Shell) -> View {
    let profiles = shell.profiles();
    let pictures = |chosen: Option<&str>| {
        COLLECTIONS[profiles.collection()]
            .pictures
            .iter()
            .map(|&name| Element::choice(name, chosen == Some(name)))
            .collect::<Vec<_>>()
    };
    let (node, elements, focus) = match profiles.place() {
        ProfilesPlace::Profiles => {
            let mut elements = profile_choices(shell, profiles.current_index());
            if profiles.add_tile() {
                elements.push(Element::named("tile", "Add a profile"));
            }
            (PROFILES, elements, profiles.focus())
        }
        ProfilesPlace::Page => {
            let rows = shell.profile_rows();
            let focus = rows.iter().position(|&row| row == shell.profile_row());
            let elements = rows.into_iter().map(|row| match row {
                ProfileRow::Name => Element::named("row", "Name"),
                ProfileRow::Picture => Element::named("row", "Picture"),
                ProfileRow::Remove => Element::named("row", "Remove profile"),
            });
            (PROFILE_PAGE, elements.collect(), focus.unwrap_or(0))
        }
        ProfilesPlace::Picture => {
            let chosen = profiles.focused().map(|profile| profile.avatar.as_str());
            (PROFILE_PICTURE, pictures(chosen), profiles.picture())
        }
        ProfilesPlace::New => (ADD_PROFILE, pictures(None), profiles.picture()),
    };
    View {
        node,
        focus: elements.get(focus).cloned(),
        elements,
    }
}

fn import_view(import: &Import) -> View {
    let help = || vec![Element::named("button", "How to prepare the drive")];
    let (node, elements) = match import.step() {
        None | Some(ImportStep::NoDrive) => ("Import: No drive", help()),
        Some(ImportStep::Reading) => (IMPORT_READING, Vec::new()),
        Some(ImportStep::Unreadable) => ("Import: Unreadable", help()),
        Some(ImportStep::NothingFound) => ("Import: Nothing found", help()),
        Some(ImportStep::SeveralDrives) => {
            let drives = import.drives();
            (
                "Import: Several drives",
                drives
                    .map(|drive| Element::listed("drive", drive.id.0))
                    .collect(),
            )
        }
        Some(ImportStep::Choose) => {
            let games = import.found().map_or(0, |found| found.contents.games.len());
            let rows = (0..)
                .take(games)
                .map(|game| Element::listed("toggle", game));
            let button = Element::named("button", "Import <k> games");
            (IMPORT_CHOOSE, std::iter::once(button).chain(rows).collect())
        }
        Some(ImportStep::Copy) => (
            IMPORT_COPY,
            vec![Element::named("button", "Stop importing")],
        ),
        Some(ImportStep::Done) => (IMPORT_DONE, vec![Element::named("button", "Go to home")]),
        Some(ImportStep::DriveRemoved) => (
            IMPORT_DRIVE_REMOVED,
            vec![Element::named("button", "Go to home")],
        ),
        Some(ImportStep::StorageFull) => (
            IMPORT_STORAGE_FULL,
            vec![Element::named("button", "Go to home")],
        ),
        Some(ImportStep::Help) => (IMPORT_HELP, Vec::new()),
    };
    let focus = import
        .focused_drive()
        .or(import.focused_game().map(|game| game + 1))
        .unwrap_or(0);
    View {
        node,
        focus: elements.get(focus).cloned(),
        elements,
    }
}

/// Home's node, its elements and the position of its focus.
fn home_elements(shell: &Shell) -> (&'static str, Vec<Element>, usize) {
    match shell.home.view {
        HomeView::Recent => {
            let row = shell.recent();
            let mut elements: Vec<_> = (0..row.elements())
                .filter_map(|index| row.slot(index).map(|slot| (index, slot)))
                .map(|(index, slot)| match slot {
                    Slot::Game(game) => Element::game(game),
                    Slot::Empty => Element {
                        kind: "slot",
                        name: None,
                        class: None,
                        inner: false,
                        current: false,
                        id: format!("slot:{index}"),
                    },
                    Slot::Library => Element::named("tile", "Library"),
                })
                .collect();
            let focus = match shell.home.system_focus {
                Some(SystemButton::Import) => elements.len(),
                Some(SystemButton::Settings) => elements.len() + 1,
                Some(SystemButton::Profile) => elements.len() + 2,
                None => shell.home.recent_focus,
            };
            elements.extend(["Import", "Settings", "Profile"].map(|button| Element {
                inner: true,
                ..Element::named("button", button)
            }));
            (HOME_RECENT, elements, focus)
        }
        HomeView::Library => (
            HOME_LIBRARY,
            (0..shell.library.len()).map(Element::game).collect(),
            shell.home.library_focus,
        ),
    }
}

/// An entry of the graph's navigation stack, with the focus it had when a
/// node opened over it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Entry {
    node: String,
    focus: Option<String>,
    /// Shown again after the stack was cleared to it: its fresh rule
    /// applies.
    cleared: bool,
}

impl Entry {
    fn new(node: &str) -> Self {
        Self {
            node: node.to_owned(),
            focus: None,
            cleared: false,
        }
    }
}

/// Clears the stack to its root, which shows by its fresh rule.
fn clear(stack: &mut Vec<Entry>) {
    stack.truncate(1);
    if let Some(root) = stack.first_mut() {
        root.focus = None;
        root.cleared = true;
    }
}

/// How the node on top of the stack was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entered {
    Fresh,
    Return,
    /// The node on top did not change, and focus went one level into it or
    /// back out.
    Moved,
    /// The node on top did not change, but for the tab it shows.
    Tab,
    /// The node on top did not change.
    Same,
}

/// A place the graph allows after an input.
#[derive(Debug, Clone)]
struct Outcome {
    stack: Vec<Entry>,
    entered: Entered,
    home_pending: bool,
}

/// What the graph allows after an input, from the stack `stack`.
#[derive(Clone, Copy)]
struct Expect<'a> {
    graph: &'a Graph,
    stack: &'a [Entry],
    home_pending: bool,
    /// The focused element.
    focus: Option<&'a Element>,
    /// The game of the options panel or of the focused tile.
    game: Option<usize>,
    /// The game open, playing or suspended.
    open: Option<usize>,
    /// Whether the unit of `game` runs and is closing.
    closing: bool,
    /// The games of the library.
    games: usize,
    /// Whether an external display is connected beside the console's panel.
    external: bool,
    /// Whether the console's own panel is on, which has a backlight.
    panel: bool,
    can_sleep: bool,
    /// Whether a choice asked something of logind, which has not answered.
    pending: bool,
    /// Whether the focused toggle is on.
    toggled: bool,
    /// The USB drives connected, after a removal those left.
    drives: usize,
    /// Whether the drive that a removal takes is the one the node reads.
    read_drive: bool,
    copying: bool,
    /// The games turned on, and whether they fit.
    selection: (usize, bool),
    /// The profiles of the console.
    profiles: usize,
    /// Whether the focused profile is the current one and a game's unit is
    /// alive.
    profile_in_game: bool,
    /// Whether a change of profile waits to take effect.
    profile_waiting: bool,
}

impl Expect<'_> {
    fn same(&self) -> Outcome {
        Outcome {
            stack: self.stack.to_vec(),
            entered: Entered::Same,
            home_pending: self.home_pending,
        }
    }

    fn moved(&self) -> Outcome {
        Outcome {
            entered: Entered::Moved,
            ..self.same()
        }
    }

    fn top(&self) -> &str {
        self.stack.last().map_or("", |entry| entry.node.as_str())
    }

    fn with(&self, stack: Vec<Entry>, entered: Entered) -> Outcome {
        Outcome {
            stack,
            entered,
            home_pending: false,
        }
    }

    fn on_stack(&self, id: &str) -> bool {
        self.stack.iter().any(|entry| entry.node == id)
    }

    /// Whether the conditions of a `when` hold.
    fn holds(&self, when: &[Condition]) -> Result<bool, String> {
        for condition in when {
            if self.condition(&condition.name)? != condition.holds {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn condition(&self, name: &str) -> Result<bool, String> {
        Ok(match name {
            // The shell has no such phase yet.
            "first-boot" | "installer" => false,
            // Nor a section for the network.
            "text-for-network" => false,
            "several-profiles" => self.profiles > 1,
            "profiles-full" => self.profiles == MAX_PROFILES,
            "profile-current" => self.focus.is_some_and(|focus| focus.current),
            "profile-in-game" => self.profile_in_game,
            "profile-waiting" => self.profile_waiting,
            "write-in-progress" | "copy-running" => self.copying,
            "import-on-stack" => self
                .stack
                .iter()
                .any(|entry| entry.node.starts_with("Import: ")),
            "drive-mounted" => self.drives > 0,
            "several-drives" => self.drives > 1,
            "read-drive" => self.read_drive,
            "nothing-selected" => self.selection.0 == 0,
            "selection-fits" => self.selection.1,
            "no-games" => self.games == 0,
            "request-pending" => self.pending,
            "sleep-available" => self.can_sleep,
            "backlight" => self.panel,
            "home-recent" => self
                .stack
                .iter()
                .rfind(|entry| !self.graph.is_layer(&entry.node))
                .is_some_and(|screen| screen.node == self.graph.root),
            "launching" => self.on_stack(LAUNCHING) || self.on_stack(LAUNCHING_SPINNER),
            "playing" => self.top() == self.graph.playing,
            "game-open" => self.open.is_some(),
            "game-paused" => {
                self.open.is_some()
                    && self.on_stack(&self.graph.playing)
                    && self.top() != self.graph.playing
            }
            "game-suspended" => self.open.is_some() && self.open == self.game,
            "other-game-suspended" => self.open.is_some() && self.open != self.game,
            "game-closing" => self.closing,
            "more-than-row" => self.games > ROW_SLOTS,
            "screen-choice" => self.external,
            "toggled-on" => self.toggled,
            // The shell has no toggle of a radio.
            "switch-blocked" => false,
            // Settings shows no section without one.
            "section-has-focusable-row" => true,
            _ => return Err(format!("the condition `{name}` is not walked yet")),
        })
    }

    /// Whether `view`, the node on top, shows the elements the graph names:
    /// each named element of its actions while one of them holds, and no
    /// other. A pending request holds the choices, which still show.
    fn check_elements(&self, view: &View) -> Result<(), String> {
        let shown = Expect {
            pending: false,
            ..*self
        };
        let node = self.graph.node(view.node)?;
        let mut named = BTreeMap::new();
        for edge in &node.actions {
            let Some(on) = edge.on.as_deref().filter(|on| on.contains(':')) else {
                continue;
            };
            let shows = named.entry(on).or_insert(false);
            if !GAPS.contains(&(view.node, on)) {
                *shows |= shown.holds(&edge.when)?;
            }
        }
        for (on, expected) in &named {
            let shown = view.elements.iter().any(|element| element.accepted_by(on));
            if shown && GAPS.contains(&(view.node, on)) {
                return Err(format!("the shell shows `{on}`: it is not a gap any more"));
            }
            if shown != *expected {
                let (does, should) = if shown {
                    ("shows", "does not")
                } else {
                    ("does not show", "does")
                };
                return Err(format!("the shell {does} `{on}`, the graph {should}"));
            }
        }
        match view.elements.iter().find(|element| {
            element.name.is_some() && !named.keys().any(|on| element.accepted_by(on))
        }) {
            Some(element) => Err(format!("the graph has no `{}` here", element.id)),
            None => Ok(()),
        }
    }

    /// The one action of `edges` whose `when` holds, if any.
    fn acting<'e>(
        &self,
        edges: impl Iterator<Item = &'e Edge>,
    ) -> Result<Option<&'e Edge>, String> {
        let mut acting = None;
        for edge in edges {
            if self.holds(&edge.when)? && acting.replace(edge).is_some() {
                return Err(format!(
                    "`{}` has two actions at once on `{}`",
                    self.top(),
                    edge.button
                ));
            }
        }
        Ok(acting)
    }

    /// Pops the layers on top, but the HOME menu over a paused game when
    /// `keep_menu`.
    fn close_layers(&self, stack: &mut Vec<Entry>, keep_menu: bool) {
        while let Some(top) = stack.last() {
            let paused_menu = top.node == self.graph.home_menu
                && stack.len() >= 2
                && stack[stack.len() - 2].node == self.graph.playing;
            if !self.graph.is_layer(&top.node) || (keep_menu && paused_menu) {
                break;
            }
            stack.pop();
        }
    }

    /// Opens `target` from the top of the stack by an action.
    fn open(&self, edge: &Edge, target: &str) -> Outcome {
        let mut stack = self.stack.to_vec();
        match target {
            "pop" => {
                stack.pop();
                return self.with(stack, Entered::Return);
            }
            "pop-layers" => {
                self.close_layers(&mut stack, false);
                return self.with(stack, Entered::Return);
            }
            _ => {}
        }
        if let Some(node) = target.strip_prefix("pop-to:") {
            while stack.last().is_some_and(|top| top.node != node) {
                stack.pop();
            }
            return self.with(stack, Entered::Return);
        }
        if edge.clears_stack {
            clear(&mut stack);
        } else if edge.closes_layers {
            self.close_layers(&mut stack, target != self.graph.playing);
        }
        self.graph.show(&mut stack, target);
        self.with(stack, Entered::Fresh)
    }

    /// A button that acts on the focused element, or on the whole node: its
    /// action leads to its target, or into the section; with none, nothing
    /// changes.
    fn press(&self, button: &str) -> Result<Outcome, String> {
        let node = self.graph.node(self.top())?;
        if BUTTON_GAPS.contains(&(self.top(), button)) {
            return Ok(self.same());
        }
        let edges = node.actions.iter().filter(|edge| {
            edge.button == button
                && match &edge.on {
                    None => true,
                    Some(on) => self.focus.is_some_and(|focus| focus.accepted_by(on)),
                }
        });
        let Some(edge) = self.acting(edges)? else {
            return Ok(self.same());
        };
        Ok(match edge.target.as_deref() {
            Some(target) => self.open(edge, target),
            None if edge.on.as_deref() == Some("row:section") => self.moved(),
            None if ["L1", "R1"].contains(&button) => Outcome {
                entered: Entered::Tab,
                ..self.same()
            },
            None => self.same(),
        })
    }

    fn back(&self) -> Result<Outcome, String> {
        let node = self.graph.node(self.top())?;
        if self.waits(node) {
            return Ok(self.same());
        }
        if node.back_inner && self.focus.is_some_and(|focus| focus.inner) {
            return Ok(self.moved());
        }
        match node.back.as_str() {
            // A flow has one entry on the stack.
            "pop" | "flow-opener" => {
                let mut stack = self.stack.to_vec();
                stack.pop();
                Ok(self.with(stack, Entered::Return))
            }
            "none" => Ok(self.same()),
            other => Err(format!("`back = {other}` is not walked yet")),
        }
    }

    /// Whether the node on top waits for logind's answer: B and HOME do
    /// nothing meanwhile.
    fn waits(&self, node: &Node) -> bool {
        self.pending && node.actions.iter().any(|edge| edge.request)
    }

    fn home(&self) -> Result<Outcome, String> {
        if self.waits(self.graph.node(self.top())?) {
            return Ok(self.same());
        }
        self.home_on(self.stack.to_vec(), false)
    }

    /// HOME at the top of `stack`; `after_event` when a deferred HOME acts.
    fn home_on(&self, mut stack: Vec<Entry>, after_event: bool) -> Result<Outcome, String> {
        let top = stack
            .last()
            .map(|entry| entry.node.clone())
            .unwrap_or_default();
        let node = self.graph.node(&top)?;
        match node.home.as_str() {
            "menu" => {
                stack.push(Entry::new(&self.graph.home_menu));
                Ok(self.with(stack, Entered::Fresh))
            }
            "close" => {
                stack.pop();
                Ok(self.with(stack, Entered::Return))
            }
            "close-all" => {
                stack.pop();
                if stack
                    .last()
                    .is_some_and(|entry| entry.node == self.graph.home_menu)
                {
                    stack.pop();
                    Ok(self.with(stack, Entered::Return))
                } else if node.home_else.as_deref() == Some("menu") {
                    self.home_on(stack, after_event)
                } else {
                    Err(format!("`{top}` closes all without the HOME menu under it"))
                }
            }
            "deferred" if !after_event => {
                let entered = if stack.len() == self.stack.len() {
                    Entered::Same
                } else {
                    Entered::Return
                };
                Ok(Outcome {
                    home_pending: !self.home_pending,
                    ..self.with(stack, entered)
                })
            }
            "deferred" | "none" => Ok(self.with(stack, Entered::Same)),
            other => Err(format!("`home = {other}` is not walked yet")),
        }
    }

    /// A system event, by its names in the graph: the `event:` action of the
    /// topmost node on the stack that has one, otherwise a global event of
    /// the shell phase; none when the graph does not know the event.
    fn event(&self, names: &[&str]) -> Result<Option<Outcome>, String> {
        for position in (0..self.stack.len()).rev() {
            let node = self.graph.node(&self.stack[position].node)?;
            let edges = node.actions.iter().filter(|edge| {
                edge.button
                    .strip_prefix("event:")
                    .is_some_and(|event| names.contains(&event))
            });
            if let Some(edge) = self.acting(edges)? {
                return self.replace(position, edge).map(Some);
            }
        }
        let top = self.graph.node(self.top())?;
        let mut outcome = None;
        for global in self
            .graph
            .globals
            .iter()
            .filter(|global| names.contains(&global.event.as_str()))
            .filter(|global| global.phases.iter().any(|phase| top.phases.contains(phase)))
        {
            if self.holds(&global.when)? && outcome.replace(self.global(global)).is_some() {
                return Err(format!("two global events `{}` at once", global.event));
            }
        }
        Ok(outcome)
    }

    fn global(&self, global: &Global) -> Outcome {
        let Some(target) = global
            .target
            .as_deref()
            .filter(|target| !self.on_stack(target) && !self.graph.is(target, "overlay"))
        else {
            return self.same();
        };
        let mut stack = self.stack.to_vec();
        if self
            .graph
            .nodes
            .get(self.top())
            .is_some_and(|node| node.ended_by_events)
        {
            stack.pop();
        }
        if global.over_menu_if_playing && self.top() == self.graph.playing {
            stack.push(Entry::new(&self.graph.home_menu));
        }
        if global.closes_layers {
            self.close_layers(&mut stack, true);
        }
        stack.push(Entry::new(target));
        self.with(stack, Entered::Fresh)
    }

    /// Where `happening`, which `symbol` is in the graph, leads.
    fn outcome(&self, happening: Happening, symbol: Symbol) -> Result<Outcome, String> {
        let unknown = |name: &dyn std::fmt::Debug| {
            format!("the graph has no event {name:?} on `{}`", self.top())
        };
        match (happening, symbol) {
            (Happening::Press, Symbol::A) => self.press("A"),
            (Happening::Press, Symbol::Y) => self.press("Y"),
            (Happening::Press, Symbol::B) => self.back(),
            (Happening::Press, Symbol::Home) => self.home(),
            (Happening::Press, Symbol::Options) => self.press("option"),
            (Happening::Press, Symbol::L1) => self.press("L1"),
            (Happening::Press, Symbol::R1) => self.press("R1"),
            (Happening::Press | Happening::Unseen, _) => Ok(self.same()),
            (Happening::Event(names), _) => self.event(names)?.ok_or_else(|| unknown(&names)),
            (Happening::GameEnd(name), _) => self.game_end(&[name])?.ok_or_else(|| unknown(&name)),
        }
    }

    /// As [`Expect::event`], for the end of a game that the player did not
    /// ask for: the dialogs about the game close first, without acting.
    fn game_end(&self, names: &[&str]) -> Result<Option<Outcome>, String> {
        let mut stack = Vec::new();
        for entry in self.stack {
            if !self.graph.node(&entry.node)?.ends_with_game {
                stack.push(entry.clone());
            }
        }
        let under = Expect {
            stack: &stack,
            ..*self
        };
        let dialog_closed = under.top() != self.top();
        Ok(under.event(names)?.map(|outcome| Outcome {
            entered: match outcome.entered {
                Entered::Same if dialog_closed => Entered::Return,
                entered => entered,
            },
            ..outcome
        }))
    }

    /// The node at `position` acts on its event: the layers it opened close,
    /// the HOME menu stays over it, and its target replaces it.
    fn replace(&self, position: usize, edge: &Edge) -> Result<Outcome, String> {
        let mut stack = self.stack[..position].to_vec();
        let kept: Vec<Entry> = if edge.closes_layers {
            self.close_layers(&mut stack, true);
            Vec::new()
        } else {
            // What a node that stays opened stays with it.
            self.stack[position + 1..]
                .iter()
                .skip_while(|entry| !self.graph.stays(&entry.node))
                .cloned()
                .collect()
        };
        let entered = match edge.target.as_deref() {
            None => return Ok(self.same()),
            Some("pop" | "flow-opener") => Entered::Return,
            Some(target) => {
                if edge.clears_stack {
                    clear(&mut stack);
                }
                self.graph.show(&mut stack, target);
                Entered::Fresh
            }
        };
        if !kept.is_empty() {
            // A game that maps under a layer pauses, under the HOME menu.
            if stack
                .last()
                .is_some_and(|top| top.node == self.graph.playing)
                && kept[0].node != self.graph.home_menu
            {
                stack.push(Entry::new(&self.graph.home_menu));
            }
            stack.extend(kept);
            return Ok(Outcome {
                stack,
                entered: Entered::Same,
                home_pending: self.home_pending,
            });
        }
        // A HOME deferred on the node acts once its event leaves it.
        if self.home_pending && position + 1 == self.stack.len() {
            return self.home_on(stack, true);
        }
        Ok(self.with(stack, entered))
    }
}

/// Whether focus follows the rule `rule` of `entry.fresh`.
fn check_fresh(rule: &str, view: &View) -> Result<(), String> {
    let focus = view.focus.as_ref().map(|focus| focus.id.as_str());
    let expected = if rule == "none" {
        None
    } else if rule == "first" {
        view.elements.first().map(|first| first.id.as_str())
    } else if rule == "current-value" {
        let current = view.elements.iter().find(|element| element.current);
        current
            .or(view.elements.first())
            .map(|element| element.id.as_str())
    } else if rule == "primary-action" {
        let button = view
            .elements
            .iter()
            .find(|element| element.kind == "button");
        button.map(|button| button.id.as_str())
    } else if rule == "safe-choice" {
        return match &view.focus {
            Some(Element {
                kind: "button",
                name: Some("Cancel" | "Keep"),
                ..
            }) => Ok(()),
            _ => Err(format!("focus on {focus:?}, not on the safe choice")),
        };
    } else if let Some(alternatives) = rule.strip_prefix("fixed:") {
        let first = alternatives
            .split('|')
            .find_map(|on| view.elements.iter().find(|element| element.accepted_by(on)))
            .map(|element| element.id.as_str());
        match first {
            Some(first) => Some(first),
            // The element that stands in for one the shell does not show yet.
            None if alternatives
                .split('|')
                .any(|on| GAPS.contains(&(view.node, on))) =>
            {
                view.elements.first().map(|element| element.id.as_str())
            }
            None => return Err(format!("fresh entry `{rule}`: no such element shows")),
        }
    } else {
        return Err(format!("the fresh rule `{rule}` is not walked yet"));
    };
    if focus == expected {
        Ok(())
    } else {
        Err(format!(
            "fresh entry `{rule}`: focus on {focus:?}, expected {expected:?}"
        ))
    }
}

/// Whether focus follows the rule `rule` of `entry.return`, `stored` being
/// the focus the node had when a node opened over it.
/// `gone_fresh` tells that the node takes its fresh focus when that element is
/// gone.
fn check_return(
    rule: &str,
    fresh: &str,
    view: &View,
    stored: Option<&str>,
    gone_fresh: bool,
) -> Result<(), String> {
    match rule {
        "opener" | "stable-id" => {
            let focus = view.focus.as_ref().map(|focus| focus.id.as_str());
            match stored {
                Some(id) if view.elements.iter().any(|element| element.id == id) => {
                    if focus == Some(id) {
                        Ok(())
                    } else {
                        Err(format!(
                            "return `{rule}`: focus on {focus:?}, expected {id}"
                        ))
                    }
                }
                Some(_) if gone_fresh => check_fresh(fresh, view),
                // Stable focus applies: not walked.
                _ => Ok(()),
            }
        }
        "fresh" => check_fresh(fresh, view),
        other => Err(format!("the return rule `{other}` is not walked yet")),
    }
}

/// Whether focus went one level into the node, or back out.
fn check_moved(before: &View, after: &View) -> Result<(), String> {
    let inner = |view: &View| view.focus.as_ref().map(|focus| focus.inner);
    if inner(after).is_some_and(|after| Some(!after) == inner(before)) {
        Ok(())
    } else {
        Err(format!(
            "focus went from {:?} to {:?}, not across a level",
            before.focus, after.focus
        ))
    }
}

/// Whether focus is on the first element of another tab, or where it was in
/// the first or the last tab, which stays.
fn check_tab(before: &View, after: &View) -> Result<(), String> {
    let ids = |view: &View| -> Vec<_> {
        let elements = view.elements.iter();
        elements.map(|element| element.id.clone()).collect()
    };
    let (shown, focus) = (ids(after), after.focus.as_ref().map(|focus| &focus.id));
    let expected = if shown == ids(before) {
        before.focus.as_ref().map(|focus| &focus.id)
    } else {
        shown.first()
    };
    if focus == expected {
        Ok(())
    } else {
        Err(format!(
            "focus on {focus:?} after a change of tab, expected {expected:?}"
        ))
    }
}

/// What the outside world knows of the game unit, as far as the walk
/// drives it.
#[derive(Debug, Clone, Default, Hash)]
struct World {
    /// Which of two names the next unit takes: a unit starts only once the
    /// one before it has ended.
    second: bool,
    unit: Option<Unit>,
    /// The foreground the compositor reported last; `None` is home.
    foreground: Option<String>,
    /// The foreground the shell asked for and the compositor has not
    /// reported yet.
    requested: Option<Option<String>>,
    /// Whether an external display is connected beside the console's panel;
    /// none on a console whose displays stay as they are.
    external: Option<bool>,
    /// The configuration of the displays the shell asked for, and the
    /// compositor has not answered yet.
    configured: Option<(u32, Configuration)>,
    /// Whether the console's own panel is on.
    panel: bool,
    can_sleep: bool,
    system_row: bool,
    profile_button: bool,
    /// The USB drives, in the order they were connected; none on a console
    /// that no drive is plugged into.
    drives: Option<Vec<WalkedDrive>>,
    /// The drive an import copies from.
    copying: Option<DriveId>,
    /// Whether the walk presses ≡.
    options: bool,
    /// What the shell asked of logind last, until it answers.
    request: Option<PowerRequest>,
    /// Whether the shell let the system go on while a game ran that it had
    /// not asked to stop.
    let_go_running: bool,
}

/// A drive of the walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct WalkedDrive {
    id: DriveId,
    /// What the last scan of it gave; none until it ends.
    scanned: Option<Scanned>,
    /// Whether it was connected after the removal that the screen tells of.
    returned: bool,
}

/// What a scan gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Scanned {
    Games,
    Empty,
    Unreadable,
}

impl Scanned {
    /// Its event in the graph.
    fn event(self) -> &'static [&'static str] {
        match self {
            Self::Games => &["scan-found"],
            Self::Empty => &["scan-empty"],
            Self::Unreadable => &["scan-unreadable"],
        }
    }
}

#[derive(Debug, Clone, Hash)]
struct Unit {
    name: String,
    game: usize,
    started: bool,
    toplevel: Toplevel,
    /// Whether the game came to the front once.
    shown: bool,
    stop_requested: bool,
    /// Whether the game failed: it is closing, its stop asked for or not.
    failed: bool,
    killed: bool,
    /// Whether a pause or a resume was asked for, and may still fail.
    controlled: bool,
}

impl Unit {
    fn closing(&self) -> bool {
        self.stop_requested || self.failed
    }

    /// Whether a failed stop leaves a game to resume: one the player closed.
    fn resumable(&self) -> bool {
        self.shown && !self.failed && self.toplevel == Toplevel::Mapped
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Toplevel {
    Unmapped,
    Mapped,
    Gone,
}

impl World {
    fn apply(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::StartGame { game } => {
                    self.second = !self.second;
                    self.unit = Some(Unit {
                        name: format!("hearth-game-{}.service", u8::from(self.second)),
                        game: *game,
                        started: false,
                        toplevel: Toplevel::Unmapped,
                        shown: false,
                        stop_requested: false,
                        failed: false,
                        killed: false,
                        controlled: false,
                    });
                }
                Effect::StopGame => {
                    if let Some(unit) = &mut self.unit {
                        unit.stop_requested = true;
                    }
                }
                Effect::KillGame => {
                    if let Some(unit) = &mut self.unit {
                        unit.killed = true;
                    }
                }
                Effect::PauseGame | Effect::ResumeGame => {
                    if let Some(unit) = &mut self.unit {
                        unit.controlled = true;
                    }
                }
                Effect::Request(request) => self.request = Some(*request),
                Effect::ReleaseInhibitor => {
                    self.let_go_running =
                        self.unit.as_ref().is_some_and(|unit| !unit.stop_requested);
                }
                Effect::TakeInhibitor => self.let_go_running = false,
                Effect::ShowHome => self.requested = Some(None),
                Effect::ShowGame { instance } => self.requested = Some(Some(instance.clone())),
                Effect::ConfigureDisplays {
                    serial,
                    enabled,
                    primary,
                } => {
                    let configuration = Configuration {
                        enabled: enabled.clone(),
                        primary: Some(*primary),
                    };
                    self.configured = Some((*serial, configuration));
                }
                Effect::ScanDrive { drive, .. } => {
                    for connected in self.drives.iter_mut().flatten() {
                        if connected.id == *drive {
                            connected.scanned = None;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The game open: its unit runs, it has a toplevel to show, and it is
    /// not closing.
    fn open(&self) -> Option<usize> {
        self.unit
            .as_ref()
            .filter(|unit| unit.started && unit.toplevel == Toplevel::Mapped && !unit.closing())
            .map(|unit| unit.game)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Symbol {
    A,
    B,
    Y,
    Home,
    /// ≡.
    Options,
    L1,
    R1,
    Move(Direction),
    Tick,
    Started,
    Mapped,
    StartFailed,
    Exited,
    /// The game's toplevel goes while its unit runs.
    ToplevelGone,
    /// The compositor shows home without the shell asking.
    HomeUnasked,
    /// The supervisor loses track of the game.
    Lost,
    /// The pause or resume asked for last fails.
    ControlFailed,
    /// The stop asked for fails.
    StopFailed,
    PowerKey,
    /// logind refuses what a choice asked.
    Refused,
    Sleep,
    Wake,
    Shutdown,
    ShutdownCancelled,
    /// The external display connects, or disconnects.
    Display,
    /// A USB drive is mounted.
    Plug,
    /// The USB drive connected first is removed.
    Unplug,
    /// The first scan under way ends.
    Scanned(Scanned),
    CopyDone,
    StorageFull,
}

const SYMBOLS: [Symbol; 35] = [
    Symbol::A,
    Symbol::B,
    Symbol::Y,
    Symbol::Home,
    Symbol::Options,
    Symbol::L1,
    Symbol::R1,
    Symbol::Move(Direction::Up),
    Symbol::Move(Direction::Down),
    Symbol::Move(Direction::Left),
    Symbol::Move(Direction::Right),
    Symbol::Tick,
    Symbol::Started,
    Symbol::Mapped,
    Symbol::StartFailed,
    Symbol::Exited,
    Symbol::ToplevelGone,
    Symbol::HomeUnasked,
    Symbol::Lost,
    Symbol::ControlFailed,
    Symbol::StopFailed,
    Symbol::PowerKey,
    Symbol::Refused,
    Symbol::Sleep,
    Symbol::Wake,
    Symbol::Shutdown,
    Symbol::ShutdownCancelled,
    Symbol::Display,
    Symbol::Plug,
    Symbol::Unplug,
    Symbol::Scanned(Scanned::Games),
    Symbol::Scanned(Scanned::Empty),
    Symbol::Scanned(Scanned::Unreadable),
    Symbol::CopyDone,
    Symbol::StorageFull,
];

/// What a symbol is in the graph.
#[derive(Debug, Clone, Copy, Hash)]
enum Happening {
    /// A button.
    Press,
    /// Nothing: the graph's stack does not change.
    Unseen,
    /// A system event, by its names in the graph.
    Event(&'static [&'static str]),
    /// The end of a game that the player did not ask for, by its name in the
    /// graph.
    GameEnd(&'static str),
}

/// A state of the walk: the shell, the world around it and the graph's
/// stack that follows it.
#[derive(Clone)]
struct State {
    shell: Shell,
    now: u64,
    /// Sessions recorded so far, the clock of `last_played`.
    sessions: u64,
    world: World,
    stack: Vec<Entry>,
    home_pending: bool,
    /// What happened to the game while asleep: it acts on waking.
    asleep: Vec<Happening>,
    /// What the scan of a drive with games finds.
    found: Arc<Found>,
    /// Drives connected so far.
    connections: u32,
    /// The profile current in the library.
    current: ProfileId,
    histories: BTreeMap<ProfileId, HashMap<GameId, Play>>,
    /// What the library did for the last symbol, until the stack follows.
    profile_change: Option<ProfileChange>,
}

/// A change of the profiles that the graph's stack follows.
#[derive(Debug, Clone, Copy)]
enum ProfileChange {
    MadeCurrent,
    Added(ProfileId),
}

impl State {
    /// The world without what does not tell states apart: a drive counts by
    /// its place among those connected.
    fn world_key(&self) -> World {
        let mut world = self.world.clone();
        world.copying = world.copying.and_then(|drive| self.place(drive));
        let removed = self.on_stack(IMPORT_DRIVE_REMOVED);
        for (id, drive) in (0..).map(DriveId).zip(world.drives.iter_mut().flatten()) {
            drive.id = id;
            drive.returned &= removed;
        }
        world
    }

    fn place(&self, drive: DriveId) -> Option<DriveId> {
        let places = (0..).map(DriveId).zip(self.world.drives.iter().flatten());
        places
            .filter(|(_, connected)| connected.id == drive)
            .map(|(place, _)| place)
            .next()
    }

    /// A key that tells states apart, without the clock: every input of the
    /// walk but `Tick` happens at the same time, and `Tick` passes the
    /// deadlines in turn. Notices, which the graph does not follow, are left
    /// out too.
    fn key(&self) -> u64 {
        let Shell {
            library,
            home,
            screen,
            asked_text,
            settings_screen,
            import,
            profiles,
            who_plays,
            // They tell when the idle timers fire, not where anything leads: a
            // state is walked on with the first values that reach it.
            preferences: _,
            menu_entry,
            power_menu,
            pending,
            release_due,
            // The same all along a walk.
            sleep_available: _,
            volume: _,
            brightness: _,
            language: _,
            session,
            mapped,
            foreground,
            recovering,
            recovered,
            awaited,
            menu_until,
            menu_mapped,
            notices_mapped: _,
            spinner_shown,
            notices: _,
            saves: _,
            controllers,
            displays,
            held,
            // Past, once `feed` returns.
            accept_from_ms: _,
            guide_pressed,
            power_pressed,
            sleep,
            idle,
            // Follow from the world and from `State::asleep`.
            asleep_reports: _,
            now_ms: _,
        } = &self.shell;
        let mut hasher = DefaultHasher::new();
        // The order of the games' last plays, not their times.
        let mut played: Vec<_> = (0..library.len())
            .filter_map(|index| Some((library.play(index).last_played?, index)))
            .collect();
        played.sort_unstable();
        for (_, index) in played {
            index.hash(&mut hasher);
        }
        for (id, history) in &self.histories {
            let mut played: Vec<_> = history
                .iter()
                .map(|(game, play)| (play.last_played, game))
                .collect();
            played.sort_unstable();
            (id, played.len()).hash(&mut hasher);
            for (_, game) in played {
                game.hash(&mut hasher);
            }
        }
        for profile in profiles.listed() {
            (profile.id, &profile.avatar).hash(&mut hasher);
        }
        (self.current, profiles.current(), profiles.waiting()).hash(&mut hasher);
        profiles.spinner().hash(&mut hasher);
        // What the screen last showed leads nowhere once it is closed.
        if self.shell.profiles_open() {
            let place = (profiles.place(), profiles.focus());
            let picture = (profiles.collection(), profiles.picture());
            (place, picture, self.shell.profile_row()).hash(&mut hasher);
        }
        who_plays.hash(&mut hasher);
        // Whichever key has the focus and whatever is typed, the text leads to
        // the same places: it counts by whether it is a name to give, and a
        // new one.
        let typed = asked_text.as_ref().map(|asked| {
            let name = asked.entry.text();
            (asked.entry.ready(), profiles.focused_name() != Some(name))
        });
        typed.hash(&mut hasher);
        let mut stack = self.stack.clone();
        for entry in &mut stack {
            entry.focus.take_if(|_| entry.node == TEXT_ENTRY);
        }
        let mut screen = *screen;
        if let Screen::Launching {
            spinner: Spinner::Waiting { at },
            ..
        } = &mut screen
        {
            *at = 0;
        }
        let mut session = session.clone();
        if let Some(session) = &mut session {
            session.stop_at = session.stop_at.map(|_| 0);
            if let Some(AfterStop::Start { by, .. }) = &mut session.stopping {
                *by = 0;
            }
        }
        let sleep = match sleep {
            Sleep::Woken { .. } => Sleep::Woken {
                swallow_until_ms: 0,
            },
            other => *other,
        };
        (home, screen, menu_entry, session, mapped).hash(&mut hasher);
        // The rows the other sections remember do not count: they would
        // multiply the states, and lead nowhere else.
        let settings_focus = self.shell.settings_open().then(|| {
            let row = self.shell.settings_row();
            (settings_screen.section(), settings_screen.place(), row)
        });
        settings_focus.hash(&mut hasher);
        (foreground, recovering, recovered, awaited).hash(&mut hasher);
        (menu_until, menu_mapped, controllers, held).hash(&mut hasher);
        (spinner_shown.map(|shown| shown.game), sleep).hash(&mut hasher);
        (idle.light, idle.sleep_requested).hash(&mut hasher);
        (guide_pressed, power_pressed, power_menu).hash(&mut hasher);
        (pending.map(|pending| pending.request), release_due).hash(&mut hasher);
        (displays.mode(), displays.mode_in_effect()).hash(&mut hasher);
        // The world tells the rest of the import.
        let read = self.read_drive().and_then(|drive| self.place(drive));
        (import.step(), read).hash(&mut hasher);
        (import.focused_drive(), import.focused_game()).hash(&mut hasher);
        for game in 0..self.found.contents.games.len() {
            import.is_included(game).hash(&mut hasher);
        }
        displays.next_deadline_ms().is_some().hash(&mut hasher);
        displays.memory().hash(&mut hasher);
        (self.world_key(), &stack, self.home_pending, &self.asleep).hash(&mut hasher);
        hasher.finish()
    }

    fn on_stack(&self, id: &str) -> bool {
        self.stack.iter().any(|entry| entry.node == id)
    }

    /// What the graph allows from here, `view` being what the shell shows.
    fn expect<'a>(&'a self, graph: &'a Graph, view: &'a View) -> Expect<'a> {
        let import = self.shell.import();
        let game = match self.shell.options() {
            Some(options) => Some(options.game),
            None => self.shell.focused_game(),
        };
        Expect {
            graph,
            stack: &self.stack,
            home_pending: self.home_pending,
            focus: view.focus.as_ref(),
            game,
            open: self.world.open(),
            closing: self
                .world
                .unit
                .as_ref()
                .is_some_and(|unit| unit.closing() && Some(unit.game) == game),
            games: self.shell.library.len(),
            external: self.world.external == Some(true),
            panel: self.world.panel,
            can_sleep: self.world.can_sleep,
            pending: self.shell.request_pending(),
            toggled: self.toggled(),
            drives: self.world.drives.as_ref().map_or(0, Vec::len),
            read_drive: self
                .first_drive()
                .is_some_and(|drive| Some(drive) == self.read_drive()),
            copying: self.world.copying.is_some(),
            selection: (import.selection().0, import.selection_fits()),
            profiles: self.shell.profiles().listed().count(),
            profile_in_game: self.world.unit.is_some()
                && self
                    .shell
                    .profiles()
                    .focused()
                    .is_some_and(|profile| profile.id == self.current),
            profile_waiting: self.shell.profiles().waiting().is_some(),
        }
    }

    fn first_drive(&self) -> Option<DriveId> {
        Some(self.world.drives.as_ref()?.first()?.id)
    }

    /// The drive that the state of the import reads, or copied from.
    fn read_drive(&self) -> Option<DriveId> {
        if self.on_stack(IMPORT_STORAGE_FULL) {
            return self.shell.import().outcome().map(|ended| ended.drive());
        }
        let read = self.shell.import().drive().map(|drive| drive.id);
        read.or(self.world.copying)
    }

    fn toggled(&self) -> bool {
        let import = self.shell.import();
        if let Some(game) = import.focused_game() {
            return import.is_included(game);
        }
        let preferences = self.shell.preferences();
        match self.shell.settings_row() {
            Some(SettingsRow::FillScreen) => preferences.picture.fill_screen,
            Some(SettingsRow::Vibration) => preferences.vibration,
            Some(SettingsRow::ReducedMotion) => preferences.reduced_motion,
            _ => false,
        }
    }

    /// Hands `input` to the shell; the compositor reports at once the
    /// foreground and the displays the shell asks for, and the library what
    /// became of the profiles.
    fn handle(&mut self, input: Input) {
        if let Input::Display(DisplayEvent::Configured { configuration, .. }) = &input {
            self.world.panel = configuration.enabled.contains(&PANEL.id);
        }
        let effects = self.shell.handle(self.now, input);
        self.world.apply(&effects);
        if effects.contains(&Effect::StartImport) {
            self.world.copying = self.shell.import().copying().map(Copying::drive);
        }
        if effects.contains(&Effect::StopImport) {
            self.copy_ends(ImportEnd::Interrupted(Interruption::Stopped));
        }
        for effect in effects {
            if let Effect::Profile(request) = effect {
                let report = self.carry_out(request);
                self.handle(Input::Profile(report));
            }
        }
        if let Some(foreground) = self.world.requested.take() {
            self.report_foreground(foreground);
        }
        if let Some((serial, configuration)) = self.world.configured.take() {
            self.handle(Input::Display(DisplayEvent::Configured {
                serial,
                configuration,
            }));
        }
    }

    /// What the library does of `request`. A new profile takes the id of one
    /// removed, which keeps the states few.
    fn carry_out(&mut self, request: ProfileRequest) -> ProfileReport {
        match request {
            ProfileRequest::Add { avatar } => {
                let mut number = 0;
                while self.histories.contains_key(&profile(number).id) {
                    number += 1;
                }
                let added = hearth_library::Profile {
                    avatar: avatar.to_owned(),
                    ..profile(number)
                };
                self.histories.insert(added.id, HashMap::new());
                self.profile_change = Some(ProfileChange::Added(added.id));
                ProfileReport::Added(added)
            }
            ProfileRequest::SetAvatar { profile, avatar } => {
                ProfileReport::AvatarSet { profile, avatar }
            }
            ProfileRequest::Rename { profile, name } => ProfileReport::Renamed { profile, name },
            ProfileRequest::Remove(removed) => {
                self.histories.remove(&removed);
                let oldest = self.shell.profiles().listed().next();
                let player = oldest
                    .map(|oldest| oldest.id)
                    .filter(|_| removed == self.current)
                    .map(|oldest| self.make_current(oldest));
                ProfileReport::Removed {
                    profile: removed,
                    player,
                }
            }
            ProfileRequest::MakeCurrent(chosen) => {
                self.profile_change = Some(ProfileChange::MadeCurrent);
                ProfileReport::MadeCurrent(self.make_current(chosen))
            }
        }
    }

    fn make_current(&mut self, profile: ProfileId) -> Player {
        self.current = profile;
        Player {
            profile,
            history: self.histories.get(&profile).cloned().unwrap_or_default(),
        }
    }

    /// The external display connects or disconnects: the compositor says so,
    /// then which displays are enabled.
    fn external_display(&mut self, connected: bool) {
        self.world.external = Some(connected);
        self.handle(Input::Display(if connected {
            DisplayEvent::Connected(EXTERNAL.display())
        } else {
            DisplayEvent::Removed(EXTERNAL.id)
        }));
        self.handle(Input::Display(PANEL.enabled_alone()));
    }

    fn report_drives(&mut self) {
        let drives = self.world.drives.iter().flatten().map(|drive| Drive {
            id: drive.id,
            label: None,
            size: 0,
            mounts: vec!["/run/media/drive".into()],
            plugged_in: true,
        });
        let drives = drives.collect();
        self.handle(Input::Drives(drives));
    }

    /// The first scan under way ends as `scanned`.
    fn scan_ends(&mut self, scanned: Scanned) -> Option<Happening> {
        let drives = self.world.drives.as_mut()?;
        let drive = drives.iter_mut().find(|drive| drive.scanned.is_none())?;
        drive.scanned = Some(scanned);
        let id = drive.id;
        let returned = drive.returned;
        let happening = if self.on_stack(IMPORT_READING) && self.read_drive() == Some(id) {
            Happening::Event(scanned.event())
        } else if returned && scanned == Scanned::Games && self.on_stack(IMPORT_DRIVE_REMOVED) {
            Happening::Event(&["drive-present"])
        } else {
            Happening::Unseen
        };
        let found = match scanned {
            Scanned::Games => Some(Arc::clone(&self.found)),
            Scanned::Empty => Some(Arc::new(Found {
                scan: ScanId(0),
                contents: DriveContents::default(),
            })),
            Scanned::Unreadable => None,
        };
        let scan = self.shell.import().running_scan(id)?;
        self.handle(Input::Import(Report::Scanned {
            drive: id,
            scan,
            found,
        }));
        Some(happening)
    }

    /// The copy ends as `end`.
    fn copy_ends(&mut self, end: ImportEnd) {
        self.world.copying = None;
        self.handle(Input::Import(Report::Finished(ImportReport {
            end,
            imported: Vec::new(),
            already_on_console: 0,
            not_imported: Vec::new(),
        })));
    }

    fn report_foreground(&mut self, foreground: Option<String>) {
        self.world.foreground.clone_from(&foreground);
        self.handle(Input::Foreground(foreground));
    }

    fn press(&mut self, action: Action) {
        self.handle(Input::Pressed(action));
        self.handle(Input::Released(action));
    }

    /// The toplevel of the unit `name` goes: the compositor says so, and
    /// shows home if it was in front.
    fn toplevel_gone(&mut self, name: String) {
        let in_front = self.world.foreground.as_ref() == Some(&name);
        self.handle(Input::GameGone(name));
        if in_front {
            self.report_foreground(None);
        }
    }

    /// The unit ended, as `report` says: the supervisor records a session
    /// that came to the front first.
    fn unit_ended(&mut self, unit: Unit, report: Input) {
        self.world.unit = None;
        if let Some((game, play)) = self
            .shell
            .session
            .as_ref()
            .filter(|session| session.shown)
            .and_then(|session| {
                let library = &self.shell.library;
                Some((library.get(session.game)?.id, library.play(session.game)))
            })
        {
            self.sessions += 1;
            let play = Play {
                last_played: Some(
                    SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + self.sessions),
                ),
                ..play
            };
            self.histories
                .entry(self.current)
                .or_default()
                .insert(game, play);
            self.handle(Input::Played { game, play });
        }
        self.handle(report);
        if unit.toplevel == Toplevel::Mapped {
            self.toplevel_gone(unit.name);
        }
    }

    /// What the game's first toplevel is to the graph: the launch's end,
    /// once the shell also knows the unit. A game being stopped never comes
    /// to the front, nor one whose launch was cancelled and stop failed.
    fn launched(&mut self) -> Happening {
        if self.launching() && self.world.open().is_some() {
            if let Some(unit) = &mut self.world.unit {
                unit.shown = true;
            }
            Happening::Event(&["game-mapped"])
        } else {
            Happening::Unseen
        }
    }

    fn launching(&self) -> bool {
        self.on_stack(LAUNCHING) || self.on_stack(LAUNCHING_SPINNER)
    }

    /// What the end of the game is to the graph, `in_front` being its event
    /// in the foreground.
    fn game_end(&self, in_front: &'static str) -> Happening {
        if self.launching() {
            Happening::GameEnd("game-failed")
        } else if self.on_stack("Playing") {
            Happening::GameEnd(in_front)
        } else if self.shell.screen == Screen::ShuttingDown {
            Happening::Unseen
        } else {
            Happening::GameEnd("suspended-game-ended")
        }
    }

    /// Feeds `symbol` to the shell, if it can happen now, and returns what
    /// it is in the graph. The next press comes once A is not swallowed.
    fn feed(&mut self, symbol: Symbol) -> Option<Happening> {
        let happening = self.take(symbol)?;
        if let Some(from) = self.shell.accept_from_ms {
            self.now = self.now.max(from);
        }
        Some(happening)
    }

    fn take(&mut self, symbol: Symbol) -> Option<Happening> {
        let asleep = self.shell.sleep == Sleep::Asleep;
        let node = view(&self.shell).node;
        let on_recent_row = node == HOME_RECENT && self.shell.home.system_focus.is_none();
        let on_last_picture = [PROFILE_PICTURE, ADD_PROFILE].contains(&node)
            && self.shell.profiles.picture() + 1 >= PICTURES;
        let idle = !asleep && self.shell.idle.is_idle();
        match symbol {
            Symbol::Move(Direction::Down) if on_recent_row && !self.world.system_row => {
                return None;
            }
            Symbol::Move(Direction::Up) if on_recent_row && !self.world.profile_button => {
                return None;
            }
            Symbol::Move(Direction::Right) if on_last_picture => return None,
            Symbol::A => self.press(Action::Accept),
            Symbol::B => self.press(Action::Back),
            Symbol::Y => self.press(Action::Action),
            Symbol::Home => self.press(Action::Guide),
            Symbol::Options if node == TEXT_ENTRY => {
                self.press(Action::Option);
                if self.shell.text_entry().is_none() {
                    return Some(Happening::Event(&["text-entered"]));
                }
            }
            Symbol::Options if !self.world.options => return None,
            Symbol::Options => self.press(Action::Option),
            Symbol::L1 => self.press(Action::L1),
            Symbol::R1 => self.press(Action::R1),
            Symbol::Move(direction) => self.press(match direction {
                Direction::Up => Action::Up,
                Direction::Down => Action::Down,
                Direction::Left => Action::Left,
                Direction::Right => Action::Right,
            }),
            Symbol::Tick => {
                self.now = self.now.max(self.shell.next_deadline_ms()?);
                let unanswered = self
                    .shell
                    .pending
                    .is_some_and(|pending| pending.until_ms <= self.now);
                let spinner_due = matches!(
                    self.shell.screen,
                    Screen::Launching {
                        spinner: Spinner::Waiting { at },
                        ..
                    } if at <= self.now
                );
                let wait_over = self.shell.session.as_ref().is_some_and(|session| {
                    matches!(session.stopping, Some(AfterStop::Start { by, .. }) if by <= self.now)
                });
                self.handle(Input::Tick);
                let requested = self.world.request;
                if !self.shell.request_pending() {
                    self.world.request = None;
                }
                return Some(if !asleep && !idle && self.shell.idle.is_idle() {
                    Happening::Event(&["idle"])
                } else if !unanswered && requested.is_some() && self.world.request.is_none() {
                    Happening::Event(&["sleep-timer"])
                } else if unanswered {
                    self.world.request = None;
                    Happening::Event(&["request-refused"])
                } else if spinner_due {
                    Happening::Event(&["one-second"])
                } else if wait_over {
                    Happening::Event(&["game-failed"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::PowerKey => {
                self.handle(Input::PowerKey { pressed: true });
                self.handle(Input::PowerKey { pressed: false });
                // Only a choice waits for the answer.
                if !self.shell.request_pending() {
                    self.world.request = None;
                }
                // Any input only wakes the console, and none acts once it
                // shuts down.
                return Some(if asleep || self.shell.screen == Screen::ShuttingDown {
                    Happening::Unseen
                } else {
                    Happening::Event(&["power-key-short"])
                });
            }
            Symbol::Sleep => {
                // logind does one at a time. The graph has no sleep during a
                // write, which only the lid can start then.
                if asleep
                    || self.shell.screen == Screen::ShuttingDown
                    || self.world.copying.is_some()
                {
                    return None;
                }
                self.world.request = None;
                self.handle(Input::GoingToSleep);
                return Some(Happening::Event(&["prepare-for-sleep"]));
            }
            Symbol::Refused => {
                let request = self.world.request.take()?;
                self.handle(Input::RequestRefused(request));
                return Some(Happening::Event(&["request-refused"]));
            }
            Symbol::Shutdown => {
                if asleep || self.shell.screen == Screen::ShuttingDown {
                    return None;
                }
                self.world.request = None;
                self.handle(Input::ShuttingDown);
                return Some(Happening::Event(&["prepare-for-shutdown"]));
            }
            Symbol::ShutdownCancelled => {
                if self.shell.screen != Screen::ShuttingDown {
                    return None;
                }
                self.handle(Input::ShutdownCancelled);
                return Some(Happening::Event(&["shutdown-cancelled"]));
            }
            Symbol::Display => {
                let connected = self.world.external?;
                self.external_display(!connected);
                return Some(Happening::Unseen);
            }
            // What the drives do while no screen shows is not walked.
            Symbol::Plug
            | Symbol::Unplug
            | Symbol::Scanned(_)
            | Symbol::CopyDone
            | Symbol::StorageFull
                if asleep || self.shell.screen == Screen::ShuttingDown =>
            {
                return None;
            }
            Symbol::Plug => {
                let returned = self.on_stack(IMPORT_DRIVE_REMOVED);
                let drives = self.world.drives.as_mut()?;
                if drives.len() == DRIVES {
                    return None;
                }
                let first = drives.is_empty();
                self.connections += 1;
                drives.push(WalkedDrive {
                    id: DriveId(self.connections),
                    scanned: None,
                    returned,
                });
                self.report_drives();
                return Some(if first && self.on_stack("Import: No drive") {
                    Happening::Event(&["drive-present"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::Unplug => {
                let gone = self.first_drive()?;
                let read = self.read_drive() == Some(gone);
                let drives = self.world.drives.as_mut()?;
                drives.remove(0);
                if read {
                    for drive in drives {
                        drive.returned = false;
                    }
                }
                self.report_drives();
                let copied = self.world.copying == Some(gone);
                if copied {
                    self.copy_ends(ImportEnd::Interrupted(Interruption::DriveRemoved));
                }
                return Some(if copied && !self.on_stack(IMPORT_COPY) {
                    Happening::Event(&["copy-drive-removed"])
                } else {
                    Happening::Event(&["drive-removed"])
                });
            }
            Symbol::Scanned(scanned) => return self.scan_ends(scanned),
            Symbol::CopyDone | Symbol::StorageFull => {
                self.world.copying?;
                let (end, event) = if symbol == Symbol::CopyDone {
                    (ImportEnd::Completed, &["copy-done"])
                } else {
                    (ImportEnd::StorageFull, &["storage-full"])
                };
                self.copy_ends(end);
                return Some(Happening::Event(if self.on_stack(IMPORT_COPY) {
                    event
                } else {
                    &["notice"]
                }));
            }
            Symbol::Wake => {
                if !asleep {
                    return None;
                }
                self.handle(Input::Woke);
                // The press that woke the console is past.
                self.now += WAKE_SWALLOW_MS;
                return Some(Happening::Event(&["wake"]));
            }
            _ => {
                let happening = self.feed_unit(symbol)?;
                return Some(if asleep {
                    self.asleep.push(happening);
                    Happening::Unseen
                } else {
                    happening
                });
            }
        }
        Some(if idle {
            Happening::Event(&["input"])
        } else {
            Happening::Press
        })
    }

    /// As [`State::take`], for what happens to the game unit.
    fn feed_unit(&mut self, symbol: Symbol) -> Option<Happening> {
        let shutting_down = self.shell.screen == Screen::ShuttingDown;
        let failed = self.game_end("game-failed");
        let exited = self.game_end("game-exited");
        let current = self.world.unit.as_mut()?;
        let unit = current.clone();
        let unless_closing = |happening| {
            if unit.closing() {
                Happening::Unseen
            } else {
                happening
            }
        };
        match symbol {
            Symbol::Started if !unit.started => {
                current.started = true;
                let launched = self.launched();
                self.handle(Input::GameStarted {
                    instance: unit.name,
                });
                Some(launched)
            }
            Symbol::Mapped if unit.toplevel == Toplevel::Unmapped => {
                current.toplevel = Toplevel::Mapped;
                let launched = self.launched();
                self.handle(Input::GameMapped(unit.name));
                Some(launched)
            }
            Symbol::StartFailed if !unit.started && unit.toplevel == Toplevel::Unmapped => {
                self.world.unit = None;
                self.handle(Input::GameStartFailed(None));
                Some(unless_closing(failed))
            }
            Symbol::Exited if unit.started => {
                let happening = unless_closing(exited);
                self.unit_ended(unit, Input::GameExited(Exit::Normal));
                Some(happening)
            }
            Symbol::ToplevelGone if unit.started && unit.toplevel == Toplevel::Mapped => {
                current.toplevel = Toplevel::Gone;
                current.failed |= !unit.stop_requested;
                let happening = unless_closing(failed);
                self.toplevel_gone(unit.name);
                Some(happening)
            }
            Symbol::HomeUnasked if self.world.foreground.as_ref() == Some(&unit.name) => {
                current.failed |= !unit.stop_requested;
                let happening = unless_closing(failed);
                self.report_foreground(None);
                Some(happening)
            }
            Symbol::Lost if unit.started => {
                let happening = unless_closing(failed);
                self.unit_ended(unit, Input::GameLost);
                Some(happening)
            }
            Symbol::ControlFailed if unit.controlled => {
                current.controlled = false;
                current.failed |= !unit.stop_requested;
                let happening = unless_closing(failed);
                self.handle(Input::GameEffectFailed);
                Some(happening)
            }
            Symbol::StopFailed if unit.started && unit.stop_requested && !unit.killed => {
                current.stop_requested = !unit.resumable();
                self.handle(Input::GameStopFailed);
                Some(if unit.resumable() && !shutting_down {
                    Happening::Event(&["stop-failed"])
                } else {
                    Happening::Unseen
                })
            }
            _ => None,
        }
    }
}

/// The result of a walk.
struct Walk {
    states: usize,
    nodes: HashSet<&'static str>,
    failures: Vec<String>,
}

/// How the walk reached a state: the state before it, by its index, and the
/// symbol that led on.
type Trace = Vec<Option<(usize, Symbol)>>;

fn path(trace: &Trace, mut state: usize) -> Vec<Symbol> {
    let mut path = Vec::new();
    while let Some((before, symbol)) = trace[state] {
        path.push(symbol);
        state = before;
    }
    path.reverse();
    path
}

/// Walks every state reachable as `plan` says; a drive with games holds
/// `found`.
fn walk(graph: &Graph, plan: &Plan, found: &Arc<Found>) -> Result<Walk, InvalidGameId> {
    let mut settings = Settings::default();
    (
        settings.preferences.screen_off,
        settings.preferences.sleep_after,
    ) = plan.timers;
    let mut shell = Shell::new(library(plan.games)?, players(plan.profiles), settings);
    shell.handle(0, Input::LibraryColumns(COLUMNS));
    // Each tab of the pictures in one row.
    let pictures = COLLECTIONS.map(|collection| collection.pictures.len());
    shell.handle(0, Input::AvatarColumns(pictures.into_iter().sum()));
    shell.handle(0, Input::DefaultName("Player %1".into()));
    shell.handle(0, Input::Foreground(None));
    shell.handle(0, Input::Recovered(None));
    shell.handle(0, Input::SleepAvailable(plan.can_sleep));
    shell.handle(0, Input::Volume(Some(VOLUME)));
    if plan.displays {
        shell.handle(0, Input::Brightness(Some(BRIGHTNESS)));
        shell.handle(0, Input::Display(DisplayEvent::LidClosed(false)));
        shell.handle(0, Input::Display(DisplayEvent::Connected(PANEL.display())));
        shell.handle(0, Input::Display(PANEL.enabled_alone()));
    }
    // All the games of the drive do not fit, one less do.
    let games = found.contents.games.iter();
    let needed: u64 = games.map(Candidate::size).sum();
    let free = Report::FreeSpace(STORAGE_RESERVE + needed - 1);
    shell.handle(0, Input::Import(free));
    let home = State {
        stack: vec![Entry::new(&graph.root)],
        shell,
        now: 0,
        sessions: 0,
        world: World {
            external: plan.displays.then_some(false),
            panel: plan.displays,
            can_sleep: plan.can_sleep,
            system_row: plan.system_row,
            profile_button: plan.profile_button,
            drives: plan.drives.then(Vec::new),
            options: plan.options,
            ..World::default()
        },
        home_pending: false,
        asleep: Vec::new(),
        found: Arc::clone(found),
        connections: 0,
        current: profile(0).id,
        histories: (0..plan.profiles)
            .map(|number| (profile(number).id, HashMap::new()))
            .collect(),
        profile_change: None,
    };
    let first = view(&home.shell);
    let mut result = Walk {
        states: 0,
        nodes: HashSet::from([first.node]),
        failures: Vec::new(),
    };
    let checked = graph.node(first.node).and_then(|node| {
        home.expect(graph, &first).check_elements(&first)?;
        check_fresh(&node.fresh, &first)
    });
    if let Err(error) = checked {
        result.failures.push(format!("at start: {error}"));
    }
    let mut trace: Trace = vec![None];
    let mut queue = VecDeque::new();
    for start in plan.starts {
        let mut state = home.clone();
        let mut index = 0;
        let path = start.path;
        for &symbol in path {
            match step(graph, &state, &view(&state.shell), symbol, &mut result) {
                Ok(Some(next)) => state = next,
                Ok(None) => {
                    result
                        .failures
                        .push(format!("start {path:?}: no {symbol:?}"));
                    break;
                }
                Err(error) => {
                    result.failures.push(format!("start {path:?}: {error}"));
                    break;
                }
            }
            trace.push(Some((index, symbol)));
            index = trace.len() - 1;
        }
        let at = view(&state.shell).node;
        let game_open = state.world.open().is_some();
        if (at, game_open) != (start.node, start.game_open) {
            result.failures.push(format!(
                "start {path:?}: on `{at}`, a game open: {game_open}"
            ));
        }
        let key = state.key();
        queue.push_back((state, key, index, 0));
    }
    // States leave the queue by their number of inputs other than moves,
    // the least first: a state is walked on as far as the depth allows.
    let mut seen = HashSet::new();
    while let Some((state, key, index, inputs)) = queue.pop_front() {
        if !seen.insert(key) {
            continue;
        }
        result.states += 1;
        if result.states > MAX_STATES {
            result
                .failures
                .push(format!("more than {MAX_STATES} states"));
            break;
        }
        let before = view(&state.shell);
        for symbol in SYMBOLS {
            let is_move = matches!(symbol, Symbol::Move(_));
            if inputs == plan.depth && !is_move {
                continue;
            }
            let next = match step(graph, &state, &before, symbol, &mut result) {
                Ok(Some(next)) => next,
                Ok(None) => continue,
                Err(error) => {
                    result
                        .failures
                        .push(format!("{:?}, {symbol:?}: {error}", path(&trace, index)));
                    continue;
                }
            };
            let key = next.key();
            if seen.contains(&key) {
                continue;
            }
            trace.push(Some((index, symbol)));
            let reached = trace.len() - 1;
            if is_move {
                queue.push_front((next, key, reached, inputs));
            } else {
                queue.push_back((next, key, reached, inputs + 1));
            }
        }
    }
    Ok(result)
}

/// Feeds one symbol to the shell in `state`, which shows `before`, checks where it leads against
/// the graph and moves the graph's stack along; none if the symbol cannot
/// happen now.
fn step(
    graph: &Graph,
    state: &State,
    before: &View,
    symbol: Symbol,
    walk: &mut Walk,
) -> Result<Option<State>, String> {
    let mut next = state.clone();
    let Some(happening) = next.feed(symbol) else {
        return Ok(None);
    };
    if next.shell.screen == Screen::ShuttingDown && next.world.let_go_running {
        return Err(format!(
            "{symbol:?}: the shutdown goes on over a running game"
        ));
    }
    let expect = Expect {
        drives: next.world.drives.as_ref().map_or(0, Vec::len),
        ..state.expect(graph, before)
    };
    if expect.top() != before.node {
        return Err(format!(
            "the shell shows `{}`, the graph's stack `{}`",
            before.node,
            expect.top()
        ));
    }
    let mut outcome = expect.outcome(happening, symbol)?;
    let change = next.profile_change.take();
    let mut later: Vec<_> = if symbol == Symbol::Wake {
        std::mem::take(&mut next.asleep)
    } else {
        // The result of a scan that has ended replaces Reading at once.
        outcome
            .stack
            .iter()
            .any(|entry| entry.node == IMPORT_READING)
            .then(|| next.shell.import().drive().map(|drive| drive.id))
            .flatten()
            .and_then(|read| {
                let mut drives = next.world.drives.iter().flatten();
                drives.find(|drive| drive.id == read)?.scanned
            })
            .map(|scanned| Happening::Event(scanned.event()))
            .into_iter()
            .collect()
    };
    // Nothing shows it during a shutdown.
    if let Some(ProfileChange::MadeCurrent) = change
        && next.shell.screen != Screen::ShuttingDown
    {
        later.push(Happening::Event(&["profile-changed"]));
    }
    if let Some(ProfileChange::Added(_)) = change {
        later.push(Happening::Event(&["profile-added"]));
    }
    for happening in later {
        let later = Expect {
            stack: &outcome.stack,
            home_pending: outcome.home_pending,
            ..expect
        }
        .outcome(happening, symbol)?;
        outcome = Outcome {
            entered: match later.entered {
                Entered::Same => outcome.entered,
                entered => entered,
            },
            ..later
        };
    }
    match change {
        // Home takes its fresh focus, but for a launch and under what is about
        // a game.
        Some(ProfileChange::MadeCurrent)
            if !graph.about_a_game(&outcome.stack)
                && !outcome
                    .stack
                    .iter()
                    .any(|entry| entry.node == LAUNCHING_SPINNER) =>
        {
            if let Some(root) = outcome.stack.first_mut() {
                root.cleared = true;
            }
        }
        // Its tile is the stored focus of Profiles.
        Some(ProfileChange::Added(id)) => {
            for entry in &mut outcome.stack {
                if entry.node == PROFILES {
                    entry.focus = Some(Element::choice(id, false).id);
                }
            }
        }
        _ => {}
    }
    let after = view(&next.shell);
    let node = graph.node(after.node)?;
    let mut stack = outcome.stack;
    let top = stack
        .last_mut()
        .filter(|top| top.node == after.node)
        .ok_or_else(|| {
            format!(
                "{symbol:?} on `{}` led to `{}`, not where the graph leads",
                before.node, after.node
            )
        })?;
    // A HOME menu that loses its focused entry with the game shows as if
    // opened anew.
    let gone_fresh = matches!(happening, Happening::GameEnd(_)) && after.node == graph.home_menu;
    match outcome.entered {
        Entered::Fresh => check_fresh(&node.fresh, &after),
        // A HOME menu left by sleep shows as if opened anew.
        Entered::Return if symbol == Symbol::Wake && after.node == graph.home_menu => {
            check_fresh(&node.fresh, &after)
        }
        Entered::Return | Entered::Same if top.cleared => check_fresh(&node.fresh, &after),
        Entered::Return => check_return(
            &node.back_to,
            &node.fresh,
            &after,
            top.focus.as_deref(),
            gone_fresh,
        ),
        Entered::Moved => check_moved(before, &after),
        Entered::Tab => check_tab(before, &after),
        Entered::Same if matches!(symbol, Symbol::Move(_)) => Ok(()),
        Entered::Same => {
            let stored = before.focus.as_ref().map(|focus| focus.id.as_str());
            check_return("stable-id", &node.fresh, &after, stored, gone_fresh)
        }
    }
    .map_err(|error| format!("{symbol:?} to `{}`: {error}", after.node))?;
    top.focus = after.focus.as_ref().map(|focus| focus.id.clone());
    top.cleared = false;
    next.stack = stack;
    next.home_pending = outcome.home_pending;
    next.expect(graph, &after)
        .check_elements(&after)
        .map_err(|error| format!("{symbol:?} to `{}`: {error}", after.node))?;
    walk.nodes.insert(after.node);
    Ok(Some(next))
}

#[test]
fn the_shell_follows_the_navigation_graph() -> Result<(), Error> {
    let graph = Graph::parse(GRAPH)?;
    let drive = [
        Finding::new("New"),
        Finding::new("Newer"),
        Finding::on_console("Known"),
    ];
    let found = found(&drive)?;
    let mut reached = BTreeSet::new();
    let mut failures = Vec::new();
    for (node, on) in GAPS {
        if !graph
            .node(node)?
            .actions
            .iter()
            .any(|edge| edge.on.as_deref() == Some(on))
        {
            failures.push(format!("`{node}` has no `{on}` in the graph"));
        }
    }
    for (node, button) in BUTTON_GAPS {
        let mut actions = graph.node(node)?.actions.iter();
        if !actions.any(|edge| edge.button == button) {
            failures.push(format!("`{node}` has no `{button}` in the graph"));
        }
    }
    let walks = std::thread::scope(|scope| {
        PLANS
            .each_ref()
            .map(|plan| (plan.games, scope.spawn(|| walk(&graph, plan, &found))))
            .map(|(games, walk)| (games, walk.join()))
    });
    for (games, walk) in walks {
        let walk = walk.map_err(|_| "a walk panicked")??;
        println!("{games} games: {} states", walk.states);
        reached.extend(walk.nodes);
        failures.extend(
            walk.failures
                .into_iter()
                .map(|failure| format!("{games} games: {failure}")),
        );
    }
    println!(
        "{} of {} nodes implemented: {}",
        reached.len(),
        graph.nodes.len(),
        reached.iter().copied().collect::<Vec<_>>().join(", ")
    );
    assert_eq!(reached, BTreeSet::from(IMPLEMENTED));
    assert!(
        failures.is_empty(),
        "{} departures from the graph, the first:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    Ok(())
}
