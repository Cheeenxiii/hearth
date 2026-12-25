//! Conformance of the state machine to the navigation graph,
//! `docs/design/navigation.toml` ([ADR 0025](../../../../docs/adr/0025-navigation-graph-tooling.md)).
//!
//! Each state of the shell maps to a node of the graph ([`view`]). A walk
//! visits every state the shell reaches from its start states through the
//! inputs it takes: the buttons, the passage of time, and what the
//! supervisor, the compositor and logind report, each where it can happen.
//! It follows the graph's navigation stack along, and checks every step
//! against it: the node the shell shows exists; A, B, HOME and its hold lead
//! where the node's actions, `back`, `home` and `menu` say, an action counting
//! only while its `when` holds; the entries, buttons, tiles and rows the shell shows are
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
//! rows of quick access, home's system row with the Settings screen it
//! opens, the USB drives with the page "Add" and the Import screen, those
//! that hold an update with the System update stage, home's profile button
//! with the Profiles screen, the options of a game, the versions of a Windows game, the first boot, the
//! installer, a critical battery, the idle timers, over Profiles and "Who's
//! playing?" too, and the controllers that go and come back each have walks of
//! their own.
//!
//! What the graph has and the shell does not is told apart by its kind:
//! elements in [`GAPS`], buttons in [`BUTTON_GAPS`]; whole nodes, such as the
//! controller test, are absent from [`IMPLEMENTED`].

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use hearth_design::avatars::COLLECTIONS;
use hearth_design::text_entry::{Key, Placed};
use hearth_games::Exit;
use hearth_library::{
    Addition, Additions, Candidate, Carrier, DriveContents, GameFiles, GamesDrive, GamesDriveId,
    Hold, ImportEnd, ImportReport, Interruption, KnownProgram, MAX_PROFILES, Need,
    Place as GamesPlace, PreviousVersion, Prospect, STORAGE_RESERVE, Save, Transfer,
    TransferFailure, TransferProgress, Usage,
};
use hearth_wireless::bluetooth::{Adapter, DeviceId, Kind};
use hearth_wireless::network::{
    Connection as Connecting, JoinFailure, Link, Network, NetworkId, Security, Signal, Ssid, Wifi,
    Wired, WiredLink,
};

use super::destination::DestinationPage;
use super::options::{DetailsRow, PreviousRow};
use super::settings::CLOCK_ROWS;
use super::tests::{KEYBOARD, opening_for};
use super::transfers::{Order, Phase};
use super::*;
use crate::clock::{City, Region, time_zones};
use crate::drives::{Drive, DriveId, GamesDrives, GamesPartition};
use crate::importer::tests::{Finding, found, found_folders};
use crate::importer::{Found, Report, VersionCommand};
use crate::installers;
use crate::library::tests::{
    game, library, library_for_windows, library_of_apps, library_with_buttons,
};
use crate::profiles::Player;
use crate::profiles::tests::{players, profile};
use crate::recipes::tests::with_recipes;
use crate::recipes::{self, Find};
use crate::settings::{ScreenOff, SleepAfter, SleepAfterOnTv, UiScale};
use crate::storage::DriveReport;
use crate::updates::{self, Failure};

const GRAPH: &str = include_str!("../../../../docs/design/navigation.toml");
/// A walk that reaches more states than this has lost its bounds.
const MAX_STATES: usize = 600_000;
const COLUMNS: usize = 6;
/// The nodes the walks reach.
const IMPLEMENTED: [&str; 100] = [
    CONTROLLER_PAGE,
    HEADPHONES_PAGE,
    CONTROLLER_TEST,
    PLAYER_ORDER,
    FORGET_DEVICE,
    PAIRING,
    COMPARE_CODE,
    TYPE_CODE,
    NETWORK_PAGE,
    FORGET_NETWORK,
    JOINING,
    JOIN_FAILED,
    ABOUT,
    ADD,
    TRANSFERS,
    TRANSFER_OPTIONS,
    REMOVE_TRANSFER,
    OPEN_INSTALLER,
    ADD_PROFILE,
    LANGUAGE,
    DATE_AND_TIME,
    "Asleep",
    BATTERY_CRITICAL,
    CONTROLLER_LOST,
    BOOT,
    CHANGE_DISC,
    CHOOSE_BUTTON,
    CONFIRM_CLOSE,
    CONFIRM_SWITCH,
    CONFIRM_SWITCH_PROFILE,
    RESET,
    CONFIRM_RESET,
    EDITING,
    FIRST_BOOT_LANGUAGE,
    FIRST_BOOT_CONTROLLER,
    FIRST_BOOT_CLOCK,
    FIRST_BOOT_SIZE,
    FIRST_BOOT_PROFILE,
    FIRST_BOOT_GAMES,
    GAME_BUTTONS,
    GAME_ADDITIONS,
    GO_BACK,
    DELETE_PREVIOUS,
    GAME_DETAILS,
    GAME_OPTIONS,
    "Quick access",
    HOME_LIBRARY,
    HOME_RECENT,
    IMPORT_CHOOSE,
    DESTINATION,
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
    RECIPE,
    RECIPE_FILE,
    REPLACE_PROGRAM,
    IDLE,
    INSTALLER_LANGUAGE,
    INSTALLER_CHOOSE,
    INSTALLER_NO_DRIVE,
    INSTALLER_CONFIRM,
    INSTALLER_INSTALLING,
    INSTALLER_DONE,
    INSTALLER_FAILED,
    LAUNCHING,
    LAUNCHING_SPINNER,
    NO_CONTROLLER,
    "Playing",
    POWER_MENU,
    PROFILE_PAGE,
    PROFILE_PICTURE,
    PROFILES,
    PROGRAM_KEYBOARD,
    REMOVE_GAME,
    REMOVE_PROFILE,
    SETTINGS,
    SHUTTING_DOWN,
    ZONE_REGIONS,
    ZONE_CITIES,
    STOP_IMPORTING,
    STORAGE_GAMES,
    STORAGE_SAVES,
    DELETE_SAVE,
    GAMES_DRIVE,
    FORGET_DRIVE,
    ERASE_DRIVE,
    TEXT_ENTRY,
    WHO_PLAYS,
    UPDATE_NONE,
    UPDATE_FOUND,
    UPDATE_APPLYING,
    UPDATE_READY,
    UPDATE_STOPPED,
];
/// Elements of the implemented nodes that the shell does not show yet: a
/// node and the `on` value of its actions. One that shows fails the walk
/// until it leaves this list.
const GAPS: [(&str, &str); 10] = [
    (GAME_OPTIONS, "row:toggle"),
    ("Quick access", "row:Layout"),
    (SETTINGS, "row:Button layout"),
    (SETTINGS, "row:Screen arrangement"),
    (SETTINGS, "row:How to prepare a USB drive"),
    (SETTINGS, "row:Import games"),
    (ABOUT, "row:Legal notices"),
    (ABOUT, "row:Open-source licences"),
    (IMPORT_CHOOSE, "row:Manage storage"),
    (IMPORT_STORAGE_FULL, "row:Manage storage"),
];
/// Buttons of the implemented nodes that the shell does not take yet.
const BUTTON_GAPS: [(&str, &str); 13] = [
    (LANGUAGE, "L2"),
    (LANGUAGE, "R2"),
    (HOME_LIBRARY, "Y"),
    (HOME_LIBRARY, "L2"),
    (HOME_LIBRARY, "R2"),
    (IMPORT_DONE, "L2"),
    (IMPORT_DONE, "R2"),
    (ZONE_CITIES, "L2"),
    (ZONE_CITIES, "R2"),
    (FIRST_BOOT_LANGUAGE, "L2"),
    (FIRST_BOOT_LANGUAGE, "R2"),
    (INSTALLER_LANGUAGE, "L2"),
    (INSTALLER_LANGUAGE, "R2"),
];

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
    /// The step the first boot starts at, on a console that has not done it.
    first_boot: Option<Step>,
    /// How many disks the installer offers, on a console that started from its
    /// medium.
    installer: Option<usize>,
    starts: &'static [Start],
    /// As many as keep the walk under `MAX_STATES`.
    depth: usize,
    /// Whether the console has a panel of its own and an external display
    /// comes and goes.
    displays: bool,
    can_sleep: bool,
    /// Whether the walk holds the power key, which opens the power menu over
    /// any screen where a press asks for sleep.
    power_key_held: bool,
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
    /// Whether the walk presses ≡; its games have buttons to place then.
    options: bool,
    /// Whether the battery becomes critical and the charger is connected.
    battery: bool,
    /// Whether each drive holds an update, and what it holds is not scanned
    /// for games.
    updates: bool,
    /// The values of the idle timers.
    timers: (ScreenOff, SleepAfterOnTv),
    /// Whether the only controller goes and comes back, and gamepads are
    /// paired meanwhile.
    controllers: bool,
    /// Whether two controllers are connected, and the second one goes and comes
    /// back.
    players: bool,
    /// Whether the console has a port for a cable, which has an update to offer
    /// if the drives do, or else a Wi-Fi adapter too, with networks in range.
    networks: bool,
    /// Whether a cable connects the console, and the network's time comes and
    /// goes.
    network_time: bool,
    /// Whether the console has a Bluetooth adapter, with devices to pair, and a
    /// battery.
    bluetooth: bool,
    /// Whether the games are of several discs.
    discs: bool,
    /// Whether the console lacks what its games need.
    beyond: bool,
    /// Whether there are saves: of the first game, and of one that is not on
    /// the console.
    saves: bool,
    /// Whether the last game is on a drive for games, which comes and goes, with
    /// another drive to prepare.
    games_drive: bool,
    /// Whether they are apps that ask for the keyboard.
    programs: bool,
    /// Whether two downloads are in the list of transfers at first.
    downloads: bool,
    /// Whether the USB drives hold recipes.
    recipes: bool,
    /// Whether the only USB drive holds a game that asks questions before it installs,
    /// which waits in the list of transfers.
    installers: bool,
    /// Whether they are Windows games, the first with an update, and what the USB drives
    /// hold may go into them.
    additions: bool,
}

const INSTALLER: Plan = Plan {
    games: 0,
    first_boot: None,
    installer: Some(2),
    starts: &[Start {
        path: &[],
        node: INSTALLER_LANGUAGE,
        game_open: false,
    }],
    depth: 8,
    displays: true,
    can_sleep: true,
    power_key_held: true,
    system_row: false,
    drives: false,
    profiles: 1,
    profile_button: false,
    options: false,
    battery: false,
    networks: false,
    network_time: false,
    bluetooth: false,
    discs: false,
    beyond: false,
    saves: false,
    games_drive: false,
    programs: false,
    downloads: false,
    recipes: false,
    installers: false,
    additions: false,
    updates: false,
    timers: ATTENDED,
    controllers: false,
    players: false,
};

/// 2 games leave empty slots; one more than the slots brings the Library
/// tile, and with it a library to launch, resume and switch games from.
const PLANS: [Plan; 53] = [
    Plan {
        games: 1,
        installer: None,
        starts: &[
            Start {
                path: &INSTALLER_ASKS,
                node: TRANSFERS,
                game_open: false,
            },
            Start {
                path: &INSTALLER_IN_FRONT,
                node: "Playing",
                game_open: true,
            },
            Start {
                path: &INSTALLER_SUSPENDED,
                node: TRANSFERS,
                game_open: true,
            },
        ],
        depth: 5,
        displays: false,
        power_key_held: false,
        system_row: true,
        drives: true,
        installers: true,
        additions: false,
        ..INSTALLER
    },
    // The updates of a game: its details, and the game that a find goes into.
    Plan {
        games: 2,
        installer: None,
        starts: &[
            Start {
                path: &DETAILS,
                node: GAME_DETAILS,
                game_open: false,
            },
            Start {
                path: &DETAILS_SUSPENDED,
                node: GAME_DETAILS,
                game_open: true,
            },
            Start {
                path: &IMPORT_CHOOSES,
                node: IMPORT_CHOOSE,
                game_open: false,
            },
        ],
        depth: 4,
        displays: false,
        power_key_held: false,
        system_row: true,
        drives: true,
        options: true,
        additions: true,
        ..INSTALLER
    },
    Plan {
        games: 1,
        installer: None,
        starts: &[
            Start {
                path: &RECIPE_READ,
                node: RECIPE,
                game_open: false,
            },
            Start {
                path: &PROGRAM_REPLACED,
                node: REPLACE_PROGRAM,
                game_open: false,
            },
            Start {
                path: &OTHER_FILES,
                node: RECIPE,
                game_open: false,
            },
        ],
        depth: 4,
        displays: false,
        system_row: true,
        drives: true,
        recipes: true,
        ..INSTALLER
    },
    Plan {
        games: 1,
        installer: None,
        starts: &[
            Start {
                path: &TRANSFERS_OPEN,
                node: TRANSFERS,
                game_open: false,
            },
            Start {
                path: &DOWNLOAD_REMOVED,
                node: REMOVE_TRANSFER,
                game_open: false,
            },
        ],
        depth: 5,
        displays: false,
        power_key_held: false,
        system_row: true,
        downloads: true,
        ..INSTALLER
    },
    Plan {
        installer: Some(0),
        ..INSTALLER
    },
    Plan {
        installer: Some(1),
        ..INSTALLER
    },
    INSTALLER,
    Plan {
        games: 2,
        first_boot: None,
        installer: None,
        starts: &[AT_HOME],
        depth: 11,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: ROW_SLOTS + 1,
        first_boot: None,
        installer: None,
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
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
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
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // The power key opens the power menu instead.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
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
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // The power key held opens it where a press asks for sleep.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[
            AT_HOME,
            Start {
                path: &SUSPENDED,
                node: HOME_RECENT,
                game_open: true,
            },
        ],
        depth: 4,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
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
        depth: 4,
        displays: true,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &SETTINGS_REGION,
            node: SETTINGS,
            game_open: false,
        }],
        depth: 6,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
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
        power_key_held: true,
        system_row: true,
        drives: true,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        programs: false,
    },
    // "Who's playing?" comes before every game that starts.
    Plan {
        games: 2,
        first_boot: None,
        installer: None,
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
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 2,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        programs: false,
    },
    Plan {
        games: 2,
        first_boot: None,
        installer: None,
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
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: true,
        options: false,
        battery: false,
        updates: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        programs: false,
    },
    // One less than a console holds.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &PROFILES_OPEN,
            node: PROFILES,
            game_open: false,
        }],
        depth: 4,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: MAX_PROFILES - 1,
        profile_button: true,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[
            Start {
                path: &UPDATE_AWAITED,
                node: UPDATE_NONE,
                game_open: false,
            },
            Start {
                path: &UPDATE_OFFERED,
                node: UPDATE_FOUND,
                game_open: false,
            },
            Start {
                path: &UPDATE_APPLIES,
                node: UPDATE_APPLYING,
                game_open: false,
            },
            Start {
                path: &UPDATE_WAITS,
                node: UPDATE_READY,
                game_open: false,
            },
            Start {
                path: &UPDATE_SUSPENDED,
                node: UPDATE_APPLYING,
                game_open: true,
            },
        ],
        depth: 4,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: true,
        drives: true,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: true,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Over an update online, beside those of the drives.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[
            Start {
                path: &UPDATE_WITH_PORT,
                node: UPDATE_NONE,
                game_open: false,
            },
            Start {
                path: &UPDATE_ONLINE,
                node: UPDATE_FOUND,
                game_open: false,
            },
            Start {
                path: &UPDATE_DOWNLOADS,
                node: UPDATE_APPLYING,
                game_open: false,
            },
        ],
        depth: 4,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: true,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: true,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: true,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: ROW_SLOTS + 1,
        first_boot: None,
        installer: None,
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
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: true,
        battery: false,
        updates: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        programs: false,
    },
    // The options of a game with several profiles, one of them waiting to
    // become the current one or not.
    Plan {
        games: 2,
        first_boot: None,
        installer: None,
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
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 2,
        profile_button: true,
        options: true,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // The console left alone, where it can sleep and where it cannot.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &IDLE_STARTS,
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: DEFAULT_TIMERS,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &IDLE_STARTS,
        depth: 4,
        displays: false,
        can_sleep: false,
        power_key_held: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: DEFAULT_TIMERS,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Asleep before its screen turns off.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &IDLE_STARTS,
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: (ScreenOff::Never, SleepAfterOnTv::OneHour),
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: Some(Step::Language),
        installer: None,
        starts: &[
            Start {
                path: &[],
                node: FIRST_BOOT_LANGUAGE,
                game_open: false,
            },
            Start {
                path: &TO_CLOCK,
                node: FIRST_BOOT_CLOCK,
                game_open: false,
            },
        ],
        depth: 7,
        displays: true,
        can_sleep: true,
        power_key_held: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 0,
        first_boot: Some(Step::Games),
        installer: None,
        starts: &[Start {
            path: &[],
            node: FIRST_BOOT_GAMES,
            game_open: false,
        }],
        depth: 6,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: false,
        drives: true,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // A name to type, and the pictures.
    Plan {
        games: 0,
        first_boot: Some(Step::Profile),
        installer: None,
        starts: &[Start {
            path: &[],
            node: FIRST_BOOT_PROFILE,
            game_open: false,
        }],
        depth: 6,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Resumed: the steps before were not shown in this boot.
    Plan {
        games: 0,
        first_boot: Some(Step::InterfaceSize),
        installer: None,
        starts: &[Start {
            path: &[],
            node: FIRST_BOOT_SIZE,
            game_open: false,
        }],
        depth: 7,
        displays: false,
        can_sleep: false,
        power_key_held: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: DEFAULT_TIMERS,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // The only controller goes and comes back, where the console can sleep and
    // where it cannot.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &IDLE_STARTS,
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: DEFAULT_TIMERS,
        controllers: true,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &IDLE_STARTS,
        depth: 5,
        displays: false,
        can_sleep: false,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: DEFAULT_TIMERS,
        controllers: true,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // A critical battery: where the console can sleep, where it cannot, during
    // a write, and in the first boot.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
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
        can_sleep: true,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: true,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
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
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: true,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &IMPORT_COPIES,
            node: IMPORT_COPY,
            game_open: false,
        }],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: true,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: true,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &IMPORT_SUSPENDED,
            node: IMPORT_COPY,
            game_open: true,
        }],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: true,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: true,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 1,
        first_boot: Some(Step::InterfaceSize),
        installer: None,
        starts: &[Start {
            path: &[],
            node: FIRST_BOOT_SIZE,
            game_open: false,
        }],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: true,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // One too low for an update and for an installation.
    Plan {
        games: 0,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &UPDATE_OFFERED,
            node: UPDATE_FOUND,
            game_open: false,
        }],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: true,
        drives: true,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: true,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        updates: true,
        timers: ATTENDED,
        controllers: false,
        players: false,
        programs: false,
    },
    Plan {
        displays: false,
        battery: true,
        ..INSTALLER
    },
    // With no controller left, where it cannot sleep and dims before the dialog
    // powers it off.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &IDLE_STARTS,
        depth: 5,
        displays: false,
        can_sleep: false,
        power_key_held: true,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: true,
        updates: false,
        timers: (ScreenOff::OneMinute, SleepAfterOnTv::OneHour),
        controllers: true,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // The discs of the game in front.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &PLAYED,
            node: "Playing",
            game_open: true,
        }],
        depth: 6,
        displays: false,
        can_sleep: false,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        games_drive: false,
        bluetooth: false,
        discs: true,
        beyond: false,
        saves: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // An app that asks for the keyboard.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &PLAYED,
            node: "Playing",
            game_open: true,
        }],
        depth: 6,
        displays: false,
        can_sleep: false,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        bluetooth: false,
        discs: false,
        programs: true,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        network_time: false,
        saves: false,
        beyond: false,
        games_drive: false,
    },
    // On a console that lacks what its games need.
    Plan {
        games: ROW_SLOTS + 1,
        first_boot: None,
        installer: None,
        starts: &[
            AT_HOME,
            Start {
                path: &LIBRARY,
                node: HOME_LIBRARY,
                game_open: false,
            },
        ],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: true,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        bluetooth: false,
        discs: false,
        beyond: true,
        network_time: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Over the networks, one to join, one known and one the console cannot
    // join, beside one that does not show its name.
    Plan {
        games: 0,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &SETTINGS_NETWORK,
            node: SETTINGS,
            game_open: false,
        }],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: true,
        network_time: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        bluetooth: false,
        programs: false,
    },
    // Over the controllers and the headphones, some paired and others to pair,
    // with airplane mode to keep Bluetooth off.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[
            Start {
                path: &SETTINGS_CONTROLLERS,
                node: SETTINGS,
                game_open: false,
            },
            Start {
                path: &SETTINGS_SOUND,
                node: SETTINGS,
                game_open: false,
            },
        ],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        bluetooth: true,
        programs: false,
    },
    // Over the controllers of two players, with a game open and without one.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[
            Start {
                path: &SETTINGS_CONTROLLERS,
                node: SETTINGS,
                game_open: false,
            },
            Start {
                path: &SETTINGS_CONTROLLERS_SUSPENDED,
                node: SETTINGS,
                game_open: true,
            },
        ],
        depth: 4,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: true,
        networks: false,
        network_time: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        bluetooth: false,
        programs: false,
    },
    // Over a game that the second of two players leaves and joins again.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &PLAYED,
            node: "Playing",
            game_open: true,
        }],
        depth: 6,
        displays: false,
        can_sleep: false,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: true,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: true,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        games_drive: false,
        beyond: false,
        saves: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Over the clock, which the network's time sets.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &SETTINGS_CLOCK,
            node: DATE_AND_TIME,
            game_open: false,
        }],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: true,
        bluetooth: false,
        discs: false,
        games_drive: false,
        beyond: false,
        saves: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 0,
        first_boot: Some(Step::DateAndTime),
        installer: None,
        starts: &[Start {
            path: &[],
            node: FIRST_BOOT_CLOCK,
            game_open: false,
        }],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: true,
        bluetooth: false,
        discs: false,
        games_drive: false,
        beyond: false,
        saves: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Over airplane mode, with both radios.
    Plan {
        games: 1,
        first_boot: None,
        installer: None,
        starts: &[Start {
            path: &SETTINGS_NETWORK,
            node: SETTINGS,
            game_open: false,
        }],
        depth: 3,
        displays: false,
        can_sleep: true,
        power_key_held: true,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: true,
        network_time: false,
        bluetooth: true,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Over what fills the storage, with a game open and without one.
    Plan {
        games: 2,
        first_boot: None,
        installer: None,
        starts: &[
            Start {
                path: &SETTINGS_STORAGE,
                node: SETTINGS,
                game_open: false,
            },
            Start {
                path: &SETTINGS_STORAGE_SUSPENDED,
                node: SETTINGS,
                game_open: true,
            },
        ],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        saves: true,
        beyond: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Drives for games, one of which comes and goes with a game open or without,
    // from its row in Settings, then from the tile of its game.
    Plan {
        games: 2,
        first_boot: None,
        installer: None,
        starts: &[
            Start {
                path: &SETTINGS_STORAGE,
                node: SETTINGS,
                game_open: false,
            },
            Start {
                path: &SETTINGS_STORAGE_SUSPENDED,
                node: SETTINGS,
                game_open: true,
            },
        ],
        depth: 4,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: true,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: false,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        beyond: false,
        bluetooth: false,
        discs: false,
        saves: false,
        games_drive: true,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    Plan {
        games: 2,
        first_boot: None,
        installer: None,
        starts: &[
            AT_HOME,
            Start {
                path: &SUSPENDED_BY_ONE,
                node: HOME_RECENT,
                game_open: true,
            },
        ],
        depth: 5,
        displays: false,
        can_sleep: true,
        power_key_held: false,
        system_row: false,
        drives: false,
        profiles: 1,
        profile_button: false,
        options: true,
        battery: false,
        updates: false,
        timers: ATTENDED,
        controllers: false,
        players: false,
        networks: false,
        network_time: false,
        beyond: false,
        bluetooth: false,
        discs: false,
        saves: false,
        games_drive: true,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        programs: false,
    },
    // Profiles, a change of profile that waits and "Who's playing?", left
    // alone.
    Plan {
        games: 2,
        first_boot: None,
        installer: None,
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
        power_key_held: true,
        system_row: false,
        drives: false,
        profiles: 2,
        profile_button: true,
        options: false,
        battery: false,
        updates: false,
        networks: false,
        network_time: false,
        bluetooth: false,
        discs: false,
        beyond: false,
        saves: false,
        games_drive: false,
        downloads: false,
        recipes: false,
        installers: false,
        additions: false,
        timers: DEFAULT_TIMERS,
        controllers: false,
        players: false,
        programs: false,
    },
];

/// The timers never fire.
const ATTENDED: (ScreenOff, SleepAfterOnTv) = (ScreenOff::Never, SleepAfterOnTv::Never);
const DEFAULT_TIMERS: (ScreenOff, SleepAfterOnTv) =
    (ScreenOff::FiveMinutes, SleepAfterOnTv::OneHour);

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

/// The first game of the row, played.
const PLAYED: [Symbol; 3] = [Symbol::A, Symbol::Started, Symbol::Mapped];
/// As [`PLAYED`], then suspended behind home.
const SUSPENDED: [Symbol; PLAYED.len() + 1] = then(PLAYED, [Symbol::Home]);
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
/// Its rows of Language and region.
const SETTINGS_REGION: [Symbol; SETTINGS_OPEN.len() + 5] = then(
    SETTINGS_OPEN,
    [
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
    ],
);
/// The page of the clock, on a console with a network.
const SETTINGS_CLOCK: [Symbol; SETTINGS_OPEN.len() + 10] = then(
    SETTINGS_OPEN,
    [
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
    ],
);
/// Its rows of Controllers.
const SETTINGS_CONTROLLERS: [Symbol; SETTINGS_OPEN.len() + 3] = then(
    SETTINGS_OPEN,
    [
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
    ],
);
/// Its rows of Sound, on the one that pairs headphones.
const SETTINGS_SOUND: [Symbol; SETTINGS_OPEN.len() + 3] = then(
    SETTINGS_OPEN,
    [
        Symbol::Move(Direction::Down),
        Symbol::A,
        Symbol::Move(Direction::Down),
    ],
);
const SETTINGS_CONTROLLERS_SUSPENDED: [Symbol; SUSPENDED.len() + SETTINGS_CONTROLLERS.len()] =
    then(SUSPENDED, SETTINGS_CONTROLLERS);
/// Its rows of Network.
const SETTINGS_NETWORK: [Symbol; SETTINGS_OPEN.len() + 4] = then(
    SETTINGS_OPEN,
    [
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
    ],
);
/// Its rows of Storage, on a console without a network.
const SETTINGS_STORAGE: [Symbol; SETTINGS_OPEN.len() + 4] = then(
    SETTINGS_OPEN,
    [
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
    ],
);
const SETTINGS_STORAGE_SUSPENDED: [Symbol; SUSPENDED.len() + SETTINGS_STORAGE.len()] =
    then(SUSPENDED, SETTINGS_STORAGE);
const SETTINGS_SUSPENDED: [Symbol; SUSPENDED.len() + SETTINGS_OPEN.len()] =
    then(SUSPENDED, SETTINGS_OPEN);
/// The list of transfers, opened from the page "Add".
const TRANSFERS_OPEN: [Symbol; 3] = [Symbol::Move(Direction::Down), Symbol::A, Symbol::A];
/// The dialog that removes the first of two downloads, which received something.
const DOWNLOAD_REMOVED: [Symbol; TRANSFERS_OPEN.len() + 4] = then(
    TRANSFERS_OPEN,
    [
        Symbol::Received,
        Symbol::A,
        Symbol::Move(Direction::Down),
        Symbol::A,
    ],
);
/// The list of transfers, once the drive of a game that asks questions is read.
const INSTALLER_ASKS: [Symbol; TRANSFERS_OPEN.len() + 3] = [
    Symbol::Plug,
    Symbol::Scanned(Scanned::Games),
    Symbol::Move(Direction::Down),
    Symbol::A,
    Symbol::Move(Direction::Up),
    Symbol::A,
];
/// Its questions, which the player answers.
const INSTALLER_IN_FRONT: [Symbol; INSTALLER_ASKS.len() + 6] = then(
    INSTALLER_ASKS,
    [
        Symbol::A,
        Symbol::A,
        Symbol::Move(Direction::Right),
        Symbol::A,
        Symbol::Started,
        Symbol::Mapped,
    ],
);
/// The list again, with the questions behind home.
const INSTALLER_SUSPENDED: [Symbol; INSTALLER_IN_FRONT.len() + 5] = then(
    INSTALLER_IN_FRONT,
    [
        Symbol::Home,
        Symbol::Move(Direction::Down),
        Symbol::A,
        Symbol::Move(Direction::Up),
        Symbol::A,
    ],
);
/// The page of the first recipe of a drive that holds a game too.
const RECIPE_READ: [Symbol; IMPORT_OPEN.len() + 6] = then(
    IMPORT_OPEN,
    [
        Symbol::Plug,
        Symbol::Scanned(Scanned::Games),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
        Symbol::Looked,
    ],
);
/// The dialog of the second recipe, whose program is on the console.
const PROGRAM_REPLACED: [Symbol; RECIPE_READ.len() + 5] = then(
    RECIPE_READ,
    [
        Symbol::B,
        Symbol::Move(Direction::Down),
        Symbol::A,
        Symbol::Looked,
        Symbol::A,
    ],
);
/// The page of the second recipe again, from the list of transfers: its program
/// refused the files.
const OTHER_FILES: [Symbol; PROGRAM_REPLACED.len() + 11] = then(
    PROGRAM_REPLACED,
    [
        Symbol::Move(Direction::Right),
        Symbol::A,
        Symbol::ProgramAsked,
        Symbol::TransferNeeds,
        Symbol::B,
        Symbol::Move(Direction::Up),
        Symbol::A,
        Symbol::A,
        Symbol::A,
        Symbol::Looked,
        Symbol::Move(Direction::Down),
    ],
);
/// Import, opened from the page "Add".
const IMPORT_OPEN: [Symbol; 3] = [Symbol::Move(Direction::Down), Symbol::A, Symbol::A];
/// The copy of the games of a drive, but for one that does not fit.
const IMPORT_CHOOSES: [Symbol; IMPORT_OPEN.len() + 2] =
    then(IMPORT_OPEN, [Symbol::Plug, Symbol::Scanned(Scanned::Games)]);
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
/// The stage of the update, which waits for a drive.
const UPDATE_AWAITED: [Symbol; SETTINGS_OPEN.len() + 7] = then(
    SETTINGS_OPEN,
    [
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
        Symbol::A,
    ],
);
const UPDATE_OFFERED: [Symbol; UPDATE_AWAITED.len() + 1] = then(UPDATE_AWAITED, [Symbol::Plug]);
const UPDATE_APPLIES: [Symbol; UPDATE_OFFERED.len() + 1] = then(UPDATE_OFFERED, [Symbol::A]);
const UPDATE_WAITS: [Symbol; UPDATE_APPLIES.len() + 1] =
    then(UPDATE_APPLIES, [Symbol::UpdateReady]);
/// The stage of the update on a console with a port for a cable, which has one
/// more section.
const UPDATE_WITH_PORT: [Symbol; SETTINGS_OPEN.len() + 8] = then(
    SETTINGS_OPEN,
    [
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::Move(Direction::Down),
        Symbol::A,
        Symbol::A,
    ],
);
const UPDATE_ONLINE: [Symbol; UPDATE_WITH_PORT.len() + 2] =
    then(UPDATE_WITH_PORT, [Symbol::Cable, Symbol::OnlineAnswer]);
const UPDATE_DOWNLOADS: [Symbol; UPDATE_ONLINE.len() + 1] = then(UPDATE_ONLINE, [Symbol::A]);
const UPDATE_SUSPENDED: [Symbol; SUSPENDED.len() + UPDATE_APPLIES.len()] =
    then(SUSPENDED, UPDATE_APPLIES);
/// The most drives connected at once.
const DRIVES: usize = 3;
/// How many pictures of profiles the walk goes through: they lead to the same
/// places.
const PICTURES: usize = 2;

/// The options of the first game of the row, then of the second.
const OPTIONS: [Symbol; 1] = [Symbol::Options];
const DETAILS: [Symbol; 3] = [Symbol::Options, Symbol::Move(Direction::Down), Symbol::A];
const DETAILS_SUSPENDED: [Symbol; SUSPENDED.len() + DETAILS.len()] = then(SUSPENDED, DETAILS);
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

/// The first boot up to its date and time.
const TO_CLOCK: [Symbol; 3] = [Symbol::A; 3];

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
/// The version of the update that a drive holds.
const UPDATE: &str = "0.2.0";
/// The controllers of the first boot, by their player numbers.
const CONTROLLERS: [u32; 2] = [1, 2];
/// In a region and at a place there that are not the first.
const TIME_ZONE: &str = "America/Anchorage";
/// How far down the regions and the cities the walk goes.
const ZONE_ROWS: usize = 3;
const DATE: Date = Date {
    year: 2027,
    month: 1,
    day: 31,
};
const TIME: Time = Time {
    hour: 12,
    minute: 30,
};

const HOME_RECENT: &str = "Home Recent";
const HOME_LIBRARY: &str = "Home Library";
const LAUNCHING: &str = "Launching";
const LAUNCHING_SPINNER: &str = "Launching (spinner)";
const CONFIRM_SWITCH: &str = "Confirm (switch)";
const CONFIRM_CLOSE: &str = "Confirm (close)";
const CHANGE_DISC: &str = "Change disc";
const POWER_MENU: &str = "Power menu";
const BATTERY_CRITICAL: &str = "Battery critical";
const CONTROLLER_LOST: &str = "Controller lost";
const BOOT: &str = "Boot";
const SHUTTING_DOWN: &str = "Shutting down";
const NO_CONTROLLER: &str = "No-controller state";
const SETTINGS: &str = "Settings";
const GAME_OPTIONS: &str = "Game options";
const GAME_DETAILS: &str = "Game details";
const GAME_ADDITIONS: &str = "Updates and add-ons";
const GO_BACK: &str = "Go back to the previous version";
const DELETE_PREVIOUS: &str = "Delete the previous version";
const REMOVE_GAME: &str = "Remove game";
const STORAGE_GAMES: &str = "Storage games";
const STORAGE_SAVES: &str = "Storage saves";
const DELETE_SAVE: &str = "Delete save";
/// The drive for games that the console knows, its disk, and the one that a disk
/// becomes.
const KNOWN_DRIVE: GamesDriveId = GamesDriveId::from_bytes([1; 16]);
const DRIVE_DISK: &str = "sda";
const PREPARED_DRIVE: GamesDriveId = GamesDriveId::from_bytes([2; 16]);
const GAMES_DRIVE: &str = "Games drive";
const FORGET_DRIVE: &str = "Forget drive";
const ERASE_DRIVE: &str = "Erase drive";
const GAME_BUTTONS: &str = "Game buttons";
const CHOOSE_BUTTON: &str = "Choose a button";
const IDLE: &str = "Idle";
const ABOUT: &str = "About";
const RESET: &str = "Factory reset (explain)";
const CONFIRM_RESET: &str = "Factory reset (confirm)";
const LANGUAGE: &str = "Language page";
const CONTROLLER_PAGE: &str = "Controller page";
const HEADPHONES_PAGE: &str = "Headphones page";
const CONTROLLER_TEST: &str = "Controller test";
const PLAYER_ORDER: &str = "Change player order";
const FORGET_DEVICE: &str = "Forget device";
const PAIRING: &str = "Pairing";
const COMPARE_CODE: &str = "Pairing (confirm)";
const TYPE_CODE: &str = "Pairing (passkey)";
/// What the row of the controller of a second player opens, and what takes two
/// of them.
const OPENED_BY_SECOND_PLAYER: [&str; 3] = [CONTROLLER_TEST, CONTROLLER_PAGE, PLAYER_ORDER];
const OPENED_BY_PLAYERS: [&str; 1] = [PLAYER_ORDER];
/// What the Library tile opens.
const OPENED_BY_LIBRARY_TILE: [&str; 1] = [HOME_LIBRARY];
/// What the rows of Storage open.
const OPENED_BY_GAMES: [&str; 1] = [STORAGE_GAMES];
const OPENED_BY_SAVES: [&str; 1] = [STORAGE_SAVES];
/// The dialogs about what a drive for games holds, or what it is.
const ABOUT_DRIVES: [&str; 5] = [
    REMOVE_GAME,
    CONFIRM_SWITCH,
    WHO_PLAYS,
    FORGET_DRIVE,
    ERASE_DRIVE,
];
/// What the rows of the devices, and of the networks, open.
const OPENED_BY_DEVICES: [&str; 3] = [CONTROLLER_PAGE, HEADPHONES_PAGE, PAIRING];
const OPENED_BY_NETWORKS: [&str; 4] = [NETWORK_PAGE, JOINING, JOIN_FAILED, TEXT_ENTRY];
const NETWORK_PAGE: &str = "Network page";
const FORGET_NETWORK: &str = "Forget network";
const JOINING: &str = "Joining network";
const JOIN_FAILED: &str = "Join failed";
const TEXT_ENTRY: &str = "Text entry";
const PROGRAM_KEYBOARD: &str = "Keyboard over a program";
const DATE_AND_TIME: &str = "Date and time page";
const FIRST_BOOT_LANGUAGE: &str = "First boot: Language";
const FIRST_BOOT_CONTROLLER: &str = "First boot: Controller";
const FIRST_BOOT_CLOCK: &str = "First boot: Date and time";
const FIRST_BOOT_SIZE: &str = "First boot: Interface size";
const FIRST_BOOT_PROFILE: &str = "First boot: Your profile";
const FIRST_BOOT_GAMES: &str = "First boot: Your games";
const ZONE_REGIONS: &str = "Time zone: regions";
const ZONE_CITIES: &str = "Time zone: cities";
const EDITING: &str = "Editing (date/time field)";

const SHELL_PHASE: &str = "shell";
const FIRST_BOOT_PHASE: &str = "first-boot";
const INSTALLER_PHASE: &str = "installer";
const INSTALLER_LANGUAGE: &str = "Installer: Language";
const INSTALLER_CHOOSE: &str = "Installer: Choose";
const INSTALLER_NO_DRIVE: &str = "Installer: No drive";
const INSTALLER_CONFIRM: &str = "Installer: Confirm";
const INSTALLER_INSTALLING: &str = "Installer: Installing";
const INSTALLER_DONE: &str = "Installer: Done";
const INSTALLER_FAILED: &str = "Installer: Failed";
const ADD: &str = "Add";
const TRANSFERS: &str = "Transfers";
const TRANSFER_OPTIONS: &str = "Transfer options";
const REMOVE_TRANSFER: &str = "Remove transfer";
const OPEN_INSTALLER: &str = "Open installer";
const IMPORT_READING: &str = "Import: Reading";
const IMPORT_CHOOSE: &str = "Import: Choose";
const DESTINATION: &str = "Game of a find";
const IMPORT_COPY: &str = "Import: Copy";
const IMPORT_DONE: &str = "Import: Done";
const IMPORT_DRIVE_REMOVED: &str = "Import: Drive removed";
const IMPORT_STORAGE_FULL: &str = "Import: Storage full";
const IMPORT_HELP: &str = "Import help";
const RECIPE: &str = "Recipe";
const RECIPE_FILE: &str = "Recipe file";
const REPLACE_PROGRAM: &str = "Replace program";
const STOP_IMPORTING: &str = "Stop importing";
const PROFILES: &str = "Profiles";
const PROFILE_PAGE: &str = "Profile page";
const PROFILE_PICTURE: &str = "Profile picture";
const ADD_PROFILE: &str = "Add a profile";
const REMOVE_PROFILE: &str = "Delete profile";
const CONFIRM_SWITCH_PROFILE: &str = "Confirm (switch profile)";
const WHO_PLAYS: &str = "Who's playing";
const UPDATE_NONE: &str = "Update (none)";
const UPDATE_FOUND: &str = "Update (found)";
const UPDATE_APPLYING: &str = "Update (applying)";
const UPDATE_READY: &str = "Update (ready)";
const UPDATE_STOPPED: &str = "Update (stopped)";

type Error = Box<dyn std::error::Error>;

/// The parts of the graph the walk reads.
struct Graph {
    root: String,
    quick_access: String,
    playing: String,
    over_game: Vec<String>,
    nodes: HashMap<String, Node>,
    globals: Vec<Global>,
}

struct Node {
    kind: String,
    phases: Vec<String>,
    back: String,
    /// Whether B first leaves an inner level of the node.
    back_inner: bool,
    /// None on a node that is not in the shell phase.
    home: Option<String>,
    menu: String,
    menu_else: Option<String>,
    ends_with_game: bool,
    /// Whether an event that opens a node over it closes it first.
    ended_by_events: bool,
    /// The only events that open a node over it; none when every one does.
    admits: Option<Vec<String>>,
    /// The flow it is a state of, and the step it shows there.
    flow: Option<String>,
    step: Option<i64>,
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
                phases.push(SHELL_PHASE.into());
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
                    phases,
                    back: string(node, "back").unwrap_or_default(),
                    back_inner: node.contains_key("back_inner"),
                    home: string(node, "home"),
                    menu: string(node, "menu").unwrap_or_default(),
                    menu_else: string(node, "menu_else"),
                    ends_with_game: flag(node, "ends_with_game"),
                    ended_by_events: flag(node, "ended_by_events"),
                    admits: node.get("admits").map(|admits| strings(Some(admits))),
                    flow: string(node, "flow"),
                    step: node.get("step").and_then(toml::Value::as_integer),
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
                        == Some("quick-access-if-playing"),
                    closes_layers: flag(global, "closes_layers"),
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            root: required(meta, "root")?,
            quick_access: required(meta, "quick_access")?,
            playing: required(meta, "playing")?,
            over_game: strings(meta.get("over_game")),
            nodes,
            globals,
        })
    }

    fn node(&self, id: &str) -> Result<&Node, String> {
        self.nodes
            .get(id)
            .ok_or_else(|| format!("`{id}` is not a node of the graph"))
    }

    /// Whether a node stays over a node whose event replaces it: quick
    /// access, and the nodes of system events.
    fn stays(&self, id: &str) -> bool {
        id == self.quick_access
            || self
                .globals
                .iter()
                .any(|global| global.target.as_deref() == Some(id))
    }

    /// Whether a game launches on the node: HOME then asks for it to stay
    /// behind home.
    fn is_launch(&self, id: &str) -> bool {
        self.nodes
            .get(id)
            .is_some_and(|node| node.home.as_deref() == Some("launch"))
    }

    /// Whether two nodes are states of one flow, which replace one another.
    fn same_flow(&self, one: &str, other: &str) -> bool {
        let flow = |id| self.nodes.get(id).and_then(|node| node.flow.as_ref());
        flow(one).is_some_and(|one| flow(other) == Some(one))
    }

    /// The state of the flow of `node` that shows the step before its own.
    fn previous_step(&self, node: &Node) -> Option<&str> {
        let before = node.step? - 1;
        self.nodes
            .iter()
            .find(|(_, other)| other.flow == node.flow && other.step == Some(before))
            .map(|(id, _)| id.as_str())
    }

    /// Whether B leads from a step to the one before in the flow of `id`.
    fn steps_back(&self, id: &str) -> bool {
        self.nodes
            .iter()
            .any(|(other, node)| node.back == "previous-step" && self.same_flow(id, other))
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

    /// Whether `layer` opens over quick access when the game shows.
    fn opens_over_menu(&self, layer: &str) -> bool {
        self.globals
            .iter()
            .any(|global| global.over_menu_if_playing && global.target.as_deref() == Some(layer))
    }

    /// Shows `target` on top of `stack`, in place of another state of its
    /// flow, which stays behind it when B leads back there.
    fn show(&self, stack: &mut Vec<Entry>, target: &str) {
        let mut entry = Entry::new(target);
        let left = stack.pop_if(|top| self.same_flow(&top.node, target));
        if let Some(mut left) = left.filter(|_| self.steps_back(target)) {
            entry.passed = std::mem::take(&mut left.passed);
            if self
                .nodes
                .get(&left.node)
                .is_some_and(|node| node.fresh != "none")
            {
                entry.passed.push(left);
            }
            // A step shown again is not behind itself.
            if let Some(again) = entry.passed.iter().position(|step| step.node == target) {
                entry.passed.truncate(again);
            }
        }
        if stack.last().is_none_or(|top| top.node != target) {
            stack.push(entry);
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
    /// Whether it holds the current value of its node.
    current: bool,
    /// Whether it leads to a drive with new games, while none is copied from.
    new_games: bool,
    id: String,
}

impl Element {
    fn unnamed(kind: &'static str, id: impl std::fmt::Debug) -> Self {
        Self {
            kind,
            name: None,
            class: None,
            inner: false,
            current: false,
            new_games: false,
            id: format!("{kind}:{id:?}"),
        }
    }

    fn game(game: usize) -> Self {
        Self::unnamed("game", game)
    }

    /// A row of a list, which the graph names by its class.
    fn listed(class: &'static str, id: impl std::fmt::Debug, current: bool) -> Self {
        Self {
            class: Some(class),
            current,
            ..Self::unnamed("row", id)
        }
    }

    fn controller(id: u32) -> Self {
        Self::listed("controller", id, false)
    }

    fn language(shell: &Shell, language: Language) -> Self {
        let current = language == shell.language();
        Self::listed("language", language.locale(), current)
    }

    fn edited(edited: Edited) -> Self {
        let name = match edited {
            Edited::Date => "Date",
            Edited::Time => "Time",
        };
        Self {
            class: Some("field"),
            ..Self::named("row", name)
        }
    }

    fn clock_row(row: ClockRow) -> Self {
        match row {
            ClockRow::TimeZone => Self::named("row", "Time zone"),
            ClockRow::Date => Self::edited(Edited::Date),
            ClockRow::Time => Self::edited(Edited::Time),
            ClockRow::TimeFormat => Self::named("row", "Time format"),
            ClockRow::Next => Self::named("button", "Next"),
        }
    }

    fn named(kind: &'static str, name: &'static str) -> Self {
        Self {
            name: Some(name),
            id: format!("{kind}:{name}"),
            ..Self::unnamed(kind, name)
        }
    }

    /// A choice of a value, `current` the one in effect.
    fn choice(id: impl std::fmt::Debug, current: bool) -> Self {
        Self::listed("choice", id, current)
    }

    fn section(section: Section) -> Self {
        Self {
            class: Some("section"),
            ..Self::named(
                "row",
                match section {
                    Section::Display => "Display",
                    Section::Sound => "Sound",
                    Section::Controllers => "Controllers",
                    Section::Network => "Network",
                    Section::Storage => "Storage",
                    Section::Region => "Language and region",
                    Section::System => "System",
                },
            )
        }
    }

    /// The row of a network, which keeps its name wherever it is listed.
    fn network(shell: &Shell, index: usize) -> Self {
        let network = shell.networks().nth(index).map(|(network, _)| &network.id);
        Self {
            inner: true,
            ..Self::listed("network", network, false)
        }
    }

    /// The row of a device paired, which keeps its name wherever it is listed.
    fn paired(device: Option<&bluetooth::Device>) -> Self {
        let class = match device.map(|device| device.kind) {
            Some(Kind::Audio) => "audio-device",
            _ => "controller",
        };
        Self {
            inner: true,
            ..Self::listed(class, device.map(|device| &device.id), false)
        }
    }

    fn found(device: &bluetooth::Device) -> Self {
        let class = match device.kind {
            Kind::Keyboard => "keyboard",
            Kind::Audio => "audio-device",
            _ if device.id == display_gamepad().id => "device-with-display",
            _ => "gamepad",
        };
        Self::listed(class, &device.id, false)
    }

    fn setting(shell: &Shell, row: SettingsRow) -> Self {
        match row {
            SettingsRow::Network(index) => return Self::network(shell, index),
            SettingsRow::Controller(index) => {
                let controller = shell.unpaired_controllers().nth(index);
                return Self {
                    inner: true,
                    ..Self::listed("controller", controller.map(|it| it.id), false)
                };
            }
            SettingsRow::GamesDrive(index) => {
                let id = shell.games_drives().get(index).map(|drive| drive.id);
                return Self {
                    inner: true,
                    ..Self::listed("games-drive", id, false)
                };
            }
            SettingsRow::Disk(index) => {
                let disks = shell.preparable_disks();
                let name = disks.get(index).map(|disk| &disk.name);
                return Self {
                    inner: true,
                    ..Self::listed("disk", name, false)
                };
            }
            SettingsRow::Device(index) => return Self::paired(shell.paired_devices().nth(index)),
            SettingsRow::Headphones(index) => {
                return Self::paired(shell.paired_headphones().nth(index));
            }
            _ => {}
        }
        Self {
            class: match row.kind() {
                RowKind::Value => Some("value"),
                RowKind::Toggle => Some("toggle"),
                RowKind::Network => Some("network"),
                RowKind::Page(_)
                | RowKind::TimeZones
                | RowKind::SystemUpdate
                | RowKind::OtherNetwork
                | RowKind::Device
                | RowKind::PlayerOrder
                | RowKind::Pairing
                | RowKind::StorageGames
                | RowKind::KeptSaves
                | RowKind::GamesDrive
                | RowKind::Disk
                | RowKind::ReadOnly => None,
            },
            inner: true,
            ..Self::named(
                "row",
                match row {
                    SettingsRow::InterfaceSize => "Interface size",
                    SettingsRow::ScreenOff => "Screen off after",
                    SettingsRow::SleepAfter => "Sleep after on this screen",
                    SettingsRow::SleepAfterOnTv => "Sleep after on a TV",
                    SettingsRow::Volume => "Volume",
                    SettingsRow::Picture => "Picture",
                    SettingsRow::Surround => "Around the picture",
                    SettingsRow::FillScreen => "Fill the screen",
                    SettingsRow::Screen => "Screen",
                    SettingsRow::ConfirmButton => "Confirm button",
                    SettingsRow::ButtonsInGames => "Buttons in games",
                    SettingsRow::InterfaceSounds => "Interface sounds",
                    SettingsRow::Vibration => "Vibration",
                    SettingsRow::PairHeadphones => "Pair headphones",
                    SettingsRow::Headphones(_) => "audio-device",
                    SettingsRow::PairController => "Pair a controller",
                    SettingsRow::PlayerOrder => "Change player order",
                    SettingsRow::Controller(_) | SettingsRow::Device(_) => "controller",
                    SettingsRow::AirplaneMode => "Airplane mode",
                    SettingsRow::Bluetooth => "Bluetooth",
                    SettingsRow::WiredConnection => "Wired connection",
                    SettingsRow::Wifi => "Wi-Fi",
                    SettingsRow::Network(_) => "network",
                    SettingsRow::OtherNetwork => "Other network",
                    SettingsRow::GamesOnConsole => "Games on the console",
                    SettingsRow::Saves => "Saves",
                    SettingsRow::KeptSaves => "Saves without a game",
                    SettingsRow::SystemData => "System and other data",
                    SettingsRow::FreeSpace => "Free space",
                    SettingsRow::NewGamesPlace => "New games go to",
                    SettingsRow::GamesDrive(_) => "games-drive",
                    SettingsRow::Disk(_) => "disk",
                    SettingsRow::Language => "Language",
                    SettingsRow::KeyboardLayout => "Keyboard layout",
                    SettingsRow::TimeZone => "Time zone",
                    SettingsRow::DateAndTime => "Date and time",
                    SettingsRow::TimeFormat => "Time format",
                    SettingsRow::ReducedMotion => "Reduced motion",
                    SettingsRow::SystemUpdate => "System update",
                    SettingsRow::LookForUpdates => "Look for updates",
                    SettingsRow::About => "About",
                    SettingsRow::FactoryReset => "Factory reset",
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
            Confirm::Close => (CONFIRM_CLOSE, "Close game"),
            Confirm::RemoveGame { .. } => (REMOVE_GAME, "Remove"),
            Confirm::GoBack { .. } => (GO_BACK, "Go back"),
            Confirm::DeletePrevious { .. } => (DELETE_PREVIOUS, "Delete"),
            Confirm::DeleteSave => (DELETE_SAVE, "Delete"),
            Confirm::ForgetDrive { .. } => (FORGET_DRIVE, "Forget"),
            Confirm::PrepareDrive => (ERASE_DRIVE, "Erase"),
            Confirm::StopImport => (STOP_IMPORTING, "Stop"),
            Confirm::ReplaceProgram => (REPLACE_PROGRAM, "Install"),
            Confirm::RemoveTransfer => (REMOVE_TRANSFER, "Remove"),
            Confirm::OpenInstaller => (OPEN_INSTALLER, "Install"),
            Confirm::SwitchProfile { .. } => (CONFIRM_SWITCH_PROFILE, "Close and switch"),
            Confirm::RemoveProfile => (REMOVE_PROFILE, "Delete"),
            Confirm::Erase => (CONFIRM_RESET, "Erase"),
            Confirm::Install => (INSTALLER_CONFIRM, "Erase and install"),
            Confirm::ForgetNetwork => (FORGET_NETWORK, "Forget"),
            Confirm::Joining => (JOINING, ""),
            Confirm::JoinFailed => (JOIN_FAILED, "Try again"),
            Confirm::ForgetDevice => (FORGET_DEVICE, "Forget"),
            Confirm::CompareCode => (COMPARE_CODE, "Pair"),
            Confirm::TypeCode => (TYPE_CODE, ""),
        };
        let button = |button: &DialogButton| {
            let name = match button {
                DialogButton::Confirm => confirm,
                DialogButton::Cancel if dialog.confirm == Confirm::JoinFailed => "Cancel",
                DialogButton::Cancel => "Cancel",
            };
            Element::named("button", name)
        };
        View {
            node,
            elements: dialog.confirm.buttons().iter().map(button).collect(),
            focus: Some(button(&dialog.focus)),
        }
    };
    if let Some(dialog) = shell
        .critical_dialog()
        .filter(|_| shell.critical_dialog_in_front())
    {
        return critical_view(shell, dialog);
    }
    if shell.lost_dialog_in_front() {
        let go_on = || Element::named("button", "Continue without it");
        return View {
            node: CONTROLLER_LOST,
            elements: vec![go_on()],
            focus: Some(go_on()),
        };
    }
    if shell.no_controller().is_some() {
        return View {
            node: NO_CONTROLLER,
            elements: Vec::new(),
            focus: None,
        };
    }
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
    if let (Some(discs), Some(focus)) = (shell.discs(), shell.disc_menu()) {
        let elements: Vec<_> = discs
            .numbers
            .iter()
            .enumerate()
            .map(|(place, number)| Element::choice(number, place == discs.current))
            .collect();
        return View {
            node: CHANGE_DISC,
            focus: elements.get(focus).cloned(),
            elements,
        };
    }
    if let Some((_, entry)) = shell.text_entry().filter(|_| shell.is_typing()) {
        return text_entry_view(TEXT_ENTRY, entry);
    }
    match &shell.screen {
        Screen::Starting => View {
            node: BOOT,
            elements: Vec::new(),
            focus: None,
        },
        Screen::ShuttingDown => View {
            node: SHUTTING_DOWN,
            elements: Vec::new(),
            focus: None,
        },
        Screen::Home {
            dialog: Some(shown),
            ..
        }
        | Screen::Installer {
            dialog: Some(shown),
        }
        | Screen::Add {
            dialog: Some(shown),
        }
        | Screen::Import {
            dialog: Some(shown),
        }
        | Screen::Settings {
            dialog: Some(shown),
        }
        | Screen::Profiles {
            dialog: Some(shown),
        }
        | Screen::QuickAccess {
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
        Screen::Settings { dialog: None } => settings_view(shell),
        Screen::FirstBoot => first_boot_view(shell),
        Screen::Installer { dialog: None } => installer_view(shell),
        Screen::Add { dialog: None } => add_view(shell),
        Screen::Import { dialog: None } => import_view(shell.import()),
        Screen::Profiles { dialog: None } => profiles_view(shell),
        Screen::Launching(Launch { game, spinner, .. }) => {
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
        Screen::Playing => shell.program_keyboard().map_or(
            View {
                node: "Playing",
                elements: Vec::new(),
                focus: None,
            },
            |entry| text_entry_view(PROGRAM_KEYBOARD, entry),
        ),
        Screen::QuickAccess { dialog: None, .. } => {
            let entry = |entry| match entry {
                MenuEntry::Volume => Element::named("row", "Volume"),
                MenuEntry::Screen => Element::named("row", "Screen"),
                MenuEntry::Brightness => Element::named("row", "Brightness"),
                MenuEntry::AirplaneMode => Element {
                    class: Some("toggle"),
                    ..Element::named("row", "Airplane mode")
                },
                MenuEntry::Keyboard => Element::named("entry", "Keyboard"),
                MenuEntry::ChangeDisc => Element::named("entry", "Change disc"),
                MenuEntry::CloseGame => Element::named("entry", "Close game"),
                MenuEntry::Sleep => Element::named("entry", "Sleep"),
                MenuEntry::Power => Element::named("entry", "Power"),
            };
            View {
                node: "Quick access",
                elements: shell.menu_entries().into_iter().map(entry).collect(),
                focus: shell.menu_entry().map(entry),
            }
        }
    }
}

/// Text entry, whose keys are its elements. The graph names the one the focus
/// starts on.
fn text_entry_view(node: &'static str, entry: &TextEntry) -> View {
    let key = |(index, placed): (usize, &Placed)| Element {
        class: (placed.key == Key::Char('g')).then_some("G"),
        ..Element::unnamed("key", index)
    };
    let elements: Vec<_> = entry.keys().iter().enumerate().map(key).collect();
    View {
        node,
        focus: entry.focus().and_then(|focus| elements.get(focus).cloned()),
        elements,
    }
}

fn critical_view(shell: &Shell, dialog: CriticalDialog) -> View {
    let dismiss = match dialog.request {
        None => "OK",
        Some(_) if shell.game_held() => "Keep playing",
        Some(_) => "Cancel",
    };
    let button = |button| {
        let name = match button {
            CriticalButton::Power(PowerRequest::Sleep) => "Sleep",
            CriticalButton::Power(PowerRequest::Restart) => "Restart",
            CriticalButton::Power(PowerRequest::PowerOff) => "Power off",
            CriticalButton::Dismiss => dismiss,
        };
        Element::named("button", name)
    };
    View {
        node: BATTERY_CRITICAL,
        focus: Some(button(dialog.focus)),
        elements: dialog.buttons().map(button).collect(),
    }
}

/// The options panel, or a page over it.
fn options_view(shell: &Shell, options: &Options) -> View {
    match options.page {
        Some(GamePage::Details(focus)) => {
            let row = |row| {
                let name = match row {
                    DetailsRow::Additions => "Updates",
                    DetailsRow::Remove => "Remove game",
                };
                Element::named("row", name)
            };
            return View {
                node: GAME_DETAILS,
                elements: shell
                    .details_rows(options.game)
                    .into_iter()
                    .map(row)
                    .collect(),
                focus: shell.details_focus(options.game, focus).map(row),
            };
        }
        Some(GamePage::Additions(page)) => {
            let row = |row: &PreviousRow| {
                let name = match row {
                    PreviousRow::GoBack => "Go back to it",
                    PreviousRow::Delete => "Delete it",
                };
                Element::named("row", name)
            };
            let rows = shell.previous_rows(options.game);
            return View {
                node: GAME_ADDITIONS,
                elements: rows.iter().map(row).collect(),
                focus: rows.contains(&page.focus).then(|| row(&page.focus)),
            };
        }
        Some(GamePage::Buttons(ButtonsPage {
            focus: ButtonsFocus::Button(position),
            choice: Some(choice),
        })) => {
            let places = shell.placed_buttons();
            let choices: Vec<_> = places.iter().flat_map(ButtonPlaces::iter).collect();
            let row =
                |&(button, place): &_| Element::listed("game-button", button, place == position);
            return View {
                node: CHOOSE_BUTTON,
                elements: choices.iter().map(row).collect(),
                focus: choices
                    .iter()
                    .find(|(button, _)| *button == choice.focus)
                    .map(row),
            };
        }
        Some(GamePage::Buttons(page)) => {
            let element = |focus| match focus {
                ButtonsFocus::Layout => Element {
                    class: Some("value"),
                    ..Element::named("row", "Button layout")
                },
                ButtonsFocus::Button(position) => {
                    Element::listed("controller-button", position, false)
                }
            };
            let buttons = ButtonsPage::positions().map(|(it, _)| ButtonsFocus::Button(it));
            return View {
                node: GAME_BUTTONS,
                elements: std::iter::once(ButtonsFocus::Layout)
                    .chain(buttons)
                    .map(element)
                    .collect(),
                focus: Some(element(page.focus)),
            };
        }
        None => {}
    }
    let entry = |entry| {
        let name = match entry {
            GameOption::Play if shell.suspended_game() == Some(options.game) => "Resume",
            GameOption::Play => "Play",
            GameOption::Details => "Game details",
            GameOption::Buttons => "Buttons",
            GameOption::Close => "Close game",
            GameOption::Remove => "Remove game",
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
    if let Some(view) = clock_view(shell) {
        return view;
    }
    let screen = shell.settings_screen();
    let focus = match screen.place() {
        Place::Language(focused) => {
            let row = |language| Element::language(shell, language);
            return View {
                node: LANGUAGE,
                elements: Language::all().map(row).collect(),
                focus: Some(row(focused)),
            };
        }
        Place::DateAndTime(focused) => {
            return View {
                node: DATE_AND_TIME,
                elements: CLOCK_ROWS.map(Element::edited).into(),
                focus: Some(Element::edited(focused)),
            };
        }
        Place::About => {
            return View {
                node: ABOUT,
                elements: Vec::new(),
                focus: None,
            };
        }
        Place::FactoryReset(focused) => {
            let button = |button| {
                Element::named(
                    "button",
                    match button {
                        ResetButton::Back => "Back",
                        ResetButton::Erase => "Erase everything",
                    },
                )
            };
            return View {
                node: RESET,
                elements: ResetButton::ALL.into_iter().map(button).collect(),
                focus: Some(button(focused)),
            };
        }
        Place::Network(focused) => {
            let connected = shell
                .focused_network()
                .is_some_and(|(_, standing)| standing == Standing::Connected);
            let row = |row| {
                let name = match row {
                    NetworkRow::Connection if connected => "Disconnect",
                    NetworkRow::Connection => "Connect",
                    NetworkRow::Forget => "Forget this network",
                };
                Element::named("row", name)
            };
            return View {
                node: NETWORK_PAGE,
                elements: NetworkRow::ALL.into_iter().map(row).collect(),
                focus: Some(row(focused)),
            };
        }
        Place::Controller(focused) => {
            let row = |row| {
                let name = match row {
                    ControllerRow::Test => "Test buttons",
                    ControllerRow::Forget => "Forget this device",
                };
                Element::named("row", name)
            };
            return View {
                node: match shell.settings_screen().section() {
                    Section::Sound => HEADPHONES_PAGE,
                    _ => CONTROLLER_PAGE,
                },
                elements: shell.controller_rows().into_iter().map(row).collect(),
                focus: Some(row(focused)),
            };
        }
        Place::ControllerTest | Place::PlayerOrder => {
            return View {
                node: if shell.settings_screen().place() == Place::PlayerOrder {
                    PLAYER_ORDER
                } else {
                    CONTROLLER_TEST
                },
                elements: Vec::new(),
                focus: None,
            };
        }
        Place::StorageGames(focused) => {
            let row = |game| Element::listed("game", game, false);
            return View {
                node: STORAGE_GAMES,
                elements: shell.storage_games().into_iter().map(row).collect(),
                focus: Some(row(focused)),
            };
        }
        Place::KeptSaves(focused) => {
            let elements: Vec<_> = shell
                .kept_saves()
                .iter()
                .map(|save| Element::listed("save", (save.profile, save.game), false))
                .collect();
            return View {
                node: STORAGE_SAVES,
                focus: elements.get(focused).cloned(),
                elements,
            };
        }
        Place::GamesDrive { id, focus } => {
            let row = |focus: &DriveFocus| match (focus, shell.drive_action(id)) {
                (DriveFocus::Game(game), _) => Element::listed("game", game, false),
                (DriveFocus::Action, Some(DriveAction::Eject)) => Element::named("row", "Eject"),
                (DriveFocus::Action, _) => Element::named("row", "Forget this drive"),
            };
            return View {
                node: GAMES_DRIVE,
                elements: shell.drive_page(id).iter().map(row).collect(),
                focus: Some(row(&focus)),
            };
        }
        Place::Pairing => {
            let elements: Vec<_> = shell
                .found_devices()
                .map(|(device, _)| Element::found(device))
                .collect();
            return View {
                node: PAIRING,
                focus: shell
                    .focused_found()
                    .and_then(|index| elements.get(index).cloned()),
                elements,
            };
        }
        Place::UpdateStage { step, focus } => {
            let (node, main) = match step {
                UpdateStep::Waiting => (UPDATE_NONE, ""),
                UpdateStep::Found(_) => (UPDATE_FOUND, "Update"),
                UpdateStep::Applying => (UPDATE_APPLYING, ""),
                UpdateStep::Ready => (UPDATE_READY, "Restart"),
                UpdateStep::Stopped => (UPDATE_STOPPED, "OK"),
            };
            let button = |button: &UpdateButton| {
                Element::named(
                    "button",
                    match button {
                        UpdateButton::Main => main,
                        UpdateButton::Later => "Later",
                    },
                )
            };
            let buttons = step.buttons();
            return View {
                node,
                elements: buttons.iter().map(button).collect(),
                focus: buttons.contains(&focus).then(|| button(&focus)),
            };
        }
        Place::Sections => Some(Element::section(screen.section())),
        Place::Rows => shell.settings_row().map(|row| Element::setting(shell, row)),
    };
    let sections = Section::shown(shell.conditions());
    let rows = sections
        .iter()
        .flat_map(|section| section.focusable_rows(shell.conditions()));
    View {
        node: SETTINGS,
        elements: sections
            .iter()
            .copied()
            .map(Element::section)
            .chain(rows.map(|row| Element::setting(shell, row)))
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
                ProfileRow::Remove => Element::named("row", "Delete profile"),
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

/// What the first boot and Settings open over the clock's rows: the editor
/// of a date or a time, or the lists of the time zones.
fn clock_view(shell: &Shell) -> Option<View> {
    if let Some(editor) = shell.editor() {
        let fields: &[Field] = match editor.edited {
            Edited::Date => &[Field::Day, Field::Month, Field::Year],
            Edited::Time => &[Field::Hour, Field::Minute],
        };
        let field = |field| Element::unnamed("field", field);
        return Some(View {
            node: EDITING,
            elements: fields.iter().map(field).collect(),
            focus: Some(field(&editor.field)),
        });
    }
    shell.zone_lists().map(|lists| zones_view(shell, lists))
}

/// The first boot, its step or what is open over it; none of its nodes once
/// it is done.
fn first_boot_view(shell: &Shell) -> View {
    if let Some(view) = clock_view(shell) {
        return view;
    }
    let Some(first_boot) = shell.first_boot() else {
        return View {
            node: "no step of the first boot",
            elements: Vec::new(),
            focus: None,
        };
    };
    if first_boot.help() {
        return View {
            node: IMPORT_HELP,
            elements: Vec::new(),
            focus: None,
        };
    }
    if shell.first_boot_pictures() {
        return profiles_view(shell);
    }
    let (node, elements, focus) = match first_boot.step() {
        Step::Language => {
            let row = |language| Element::language(shell, language);
            (
                FIRST_BOOT_LANGUAGE,
                Language::all().map(row).collect(),
                Some(row(first_boot.language())),
            )
        }
        Step::Controller => {
            let controllers = shell.controllers();
            (
                FIRST_BOOT_CONTROLLER,
                controllers
                    .ids()
                    .into_iter()
                    .map(Element::controller)
                    .collect(),
                first_boot.controller(controllers).map(Element::controller),
            )
        }
        Step::DateAndTime => (
            FIRST_BOOT_CLOCK,
            ClockRow::ALL.map(Element::clock_row).into(),
            Some(Element::clock_row(first_boot.clock_row())),
        ),
        Step::InterfaceSize => {
            let row = |scale: UiScale| {
                Element::listed("size", scale, scale == shell.preferences().ui_scale)
            };
            (
                FIRST_BOOT_SIZE,
                UiScale::ALL.map(row).into(),
                Some(row(first_boot.ui_scale())),
            )
        }
        Step::Profile => {
            let element = |element| match element {
                ProfileElement::Name => Element::named("row", "Name"),
                ProfileElement::Picture => Element::named("row", "Picture"),
                ProfileElement::Next => Element::named("button", "Next"),
            };
            (
                FIRST_BOOT_PROFILE,
                ProfileElement::ALL.map(element).into(),
                Some(element(first_boot.profile_element())),
            )
        }
        Step::Games => {
            let games = shell.import().new_games();
            let button = |button| {
                let name = match button {
                    GamesButton::PrepareDrive => "How to prepare the drive",
                    GamesButton::Import => "Import <n> games",
                    GamesButton::Home => "Go to home",
                };
                Element::named("button", name)
            };
            (
                FIRST_BOOT_GAMES,
                GamesButton::shown(games)
                    .iter()
                    .copied()
                    .map(button)
                    .collect(),
                Some(button(first_boot.games_button(games))),
            )
        }
    };
    View {
        node,
        elements,
        focus,
    }
}

fn installer_view(shell: &Shell) -> View {
    let Some(installer) = shell.installer() else {
        return View {
            node: "no step of the installer",
            elements: Vec::new(),
            focus: None,
        };
    };
    let element = |element| match element {
        installer::Element::Language(language) => {
            let current = language == shell.language();
            Element::listed("language", language.locale(), current)
        }
        installer::Element::Disk(index) => Element::listed("drive", index, false),
        installer::Element::Install => Element::named("button", "Install"),
        installer::Element::TryAgain => Element::named("button", "Try again"),
        installer::Element::PowerOff => Element::named("button", "Power off"),
    };
    View {
        node: match installer.step() {
            installer::Step::Language => INSTALLER_LANGUAGE,
            installer::Step::Disk if installer.disks().is_empty() => INSTALLER_NO_DRIVE,
            installer::Step::Disk => INSTALLER_CHOOSE,
            installer::Step::Installing { .. } => INSTALLER_INSTALLING,
            installer::Step::Done => INSTALLER_DONE,
            installer::Step::Failed => INSTALLER_FAILED,
        },
        elements: installer.elements().into_iter().map(element).collect(),
        focus: installer.focus().map(element),
    }
}

/// The list on top of those a time zone is chosen from.
fn zones_view(shell: &Shell, lists: &ZoneLists) -> View {
    let (node, elements, focus): (_, Vec<_>, _) = match lists.city() {
        None => {
            let current = shell.time_zone().split('/').next();
            let row = |region: Region| {
                let current = current == Some(format!("{region:?}").as_str());
                Element::listed("region", region, current)
            };
            (
                ZONE_REGIONS,
                lists.regions().map(row).collect(),
                lists.region(),
            )
        }
        Some(focus) => {
            let row = |city: &City| Element::listed("city", &city.id, city.id == shell.time_zone());
            (ZONE_CITIES, lists.cities().iter().map(row).collect(), focus)
        }
    };
    View {
        node,
        focus: elements.get(focus).cloned(),
        elements,
    }
}

/// The options of a transfer, while they are open.
fn transfer_options_view(shell: &Shell) -> Option<View> {
    let (entry, focus) = shell.transfer_options()?;
    let option = |action| {
        Element::named(
            "entry",
            match (action, entry.transfer.hold) {
                (TransferAction::Pause, _) => "Pause",
                (TransferAction::GoOn, Some(Hold::Failed(_))) => "Try again",
                (TransferAction::GoOn, Some(Hold::Needs(_))) => "Continue",
                (TransferAction::Open, _) if entry.phase == Phase::Open => "Resume",
                (TransferAction::Open, Some(Hold::Needs(_))) => "Answer",
                (TransferAction::Open, _) => "Open",
                (TransferAction::GoOn, _) => "Resume",
                (TransferAction::Remove, _) => "Remove",
            },
        )
    };
    let actions = shell.transfer_actions(entry).iter();
    Some(View {
        node: TRANSFER_OPTIONS,
        elements: actions.copied().map(option).collect(),
        focus: Some(option(focus)),
    })
}

/// The page "Add", or its list of transfers.
fn add_view(shell: &Shell) -> View {
    if let Some(options) = transfer_options_view(shell) {
        return options;
    }
    if let Some(focus) = shell.listed_focus() {
        let transfer = |listed| match listed {
            Listed::Import => Element::listed("transfer", 0, false),
            Listed::Transfer(id) => Element::listed("download", id, false),
        };
        return View {
            node: TRANSFERS,
            elements: shell.listed().into_iter().map(transfer).collect(),
            focus: Some(transfer(focus)),
        };
    }
    let row = |row: &AddRow| match row {
        AddRow::Transfers => Element::named("row", "Transfers"),
        AddRow::UsbDrive => Element {
            new_games: shell.import().copying().is_none() && shell.import().new_games() > 0,
            ..Element::named("row", "USB drive")
        },
    };
    View {
        node: ADD,
        elements: shell.add_rows().iter().map(row).collect(),
        focus: shell.add_focus().as_ref().map(row),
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
                    .map(|drive| Element::listed("drive", drive.id.0, false))
                    .collect(),
            )
        }
        Some(ImportStep::Choose) => {
            let games = import.found().map_or(0, |found| found.contents.games.len());
            let rows = (0..)
                .take(games)
                .map(|game| Element::listed("toggle", game, false));
            let button = Element::named("button", "Import <k> games");
            let button = (games > 0).then_some(button);
            let recipes = import
                .found()
                .map_or(0, |found| found.contents.recipes.len());
            let recipes = (0..recipes).map(|recipe| Element::listed("recipe", recipe, false));
            let rows = button.into_iter().chain(rows).chain(recipes);
            (IMPORT_CHOOSE, rows.collect())
        }
        Some(ImportStep::Destination) => return destination_view(import),
        Some(ImportStep::Recipe | ImportStep::RecipeFile) => return recipe_view(import),
        Some(ImportStep::Copy) => (
            IMPORT_COPY,
            vec![Element::named("button", "Stop importing")],
        ),
        Some(ImportStep::Done) => (IMPORT_DONE, vec![Element::named("button", "OK")]),
        Some(ImportStep::DriveRemoved) => {
            (IMPORT_DRIVE_REMOVED, vec![Element::named("button", "OK")])
        }
        Some(ImportStep::StorageFull) => {
            (IMPORT_STORAGE_FULL, vec![Element::named("button", "OK")])
        }
        Some(ImportStep::Help) => (IMPORT_HELP, Vec::new()),
    };
    let focus = import
        .focused_drive()
        .or(import.focused_game().map(|game| game + 1))
        .or(import.focused_recipe().map(|recipe| {
            let games = import.found().map_or(0, |found| found.contents.games.len());
            recipe + games + usize::from(games > 0)
        }))
        .unwrap_or(0);
    View {
        node,
        focus: elements.get(focus).cloned(),
        elements,
    }
}

/// The list of the games that a find may go into.
fn destination_view(import: &Import) -> View {
    let page = import.destination();
    let goes_into = page.and_then(|page| import.goes_into(page.find()));
    let games = page.map_or(&[][..], DestinationPage::games).iter();
    let elements: Vec<_> = games
        .map(|&game| Element::listed("game", game, game == goes_into))
        .collect();
    View {
        node: DESTINATION,
        focus: page.and_then(|page| elements.get(page.focus()).cloned()),
        elements,
    }
}

/// The page of a recipe, or the list of what can be supplied for one of its
/// files.
fn recipe_view(import: &Import) -> View {
    let choosing = import.recipe().and_then(RecipePage::choosing);
    let (node, elements, focus) = match (import.recipe(), choosing) {
        (Some(page), Some((file, focus))) => {
            let chosen = page.chosen(file);
            let supplies: Vec<_> = (0..page.supplies(file).len())
                .map(|supply| Element::listed("supply", supply, chosen == Some(supply)))
                .collect();
            (RECIPE_FILE, supplies, focus)
        }
        (page, _) => {
            let files = page
                .and_then(RecipePage::found)
                .map_or(0, |found| found.recipe.files.len());
            let install = Element::named("button", "Install");
            let files = (0..files).map(|file| Element::listed("file", file, false));
            let focus = match page.and_then(RecipePage::focus) {
                Some(RecipeRow::File(file)) => file + 1,
                Some(RecipeRow::Install) | None => 0,
            };
            (
                RECIPE,
                std::iter::once(install).chain(files).collect(),
                focus,
            )
        }
    };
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
                    Slot::Empty => Element::unnamed("slot", index),
                    Slot::Library => Element::named("tile", "Library"),
                })
                .collect();
            let focus = match shell.home.system_focus {
                Some(SystemButton::Add) => elements.len(),
                Some(SystemButton::Settings) => elements.len() + 1,
                Some(SystemButton::Power) => elements.len() + 2,
                Some(SystemButton::Profile) => elements.len() + 3,
                None => shell.home.recent_focus,
            };
            elements.extend(
                ["Add", "Settings", "Power", "Profile"].map(|button| Element {
                    inner: true,
                    ..Element::named("button", button)
                }),
            );
            (HOME_RECENT, elements, focus)
        }
        HomeView::Library => (
            HOME_LIBRARY,
            shell.in_tab().into_iter().map(Element::game).collect(),
            shell.home.library_focus,
        ),
    }
}

/// An entry of the graph's navigation stack, with the focus it had when a
/// node opened over it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Entry {
    node: String,
    focus: Option<Focused>,
    /// Shown again after the stack was cleared to it: its fresh rule
    /// applies.
    cleared: bool,
    /// The states of its flow that led to it, which B returns to.
    passed: Vec<Entry>,
}

impl Entry {
    fn new(node: &str) -> Self {
        Self {
            node: node.to_owned(),
            focus: None,
            cleared: false,
            passed: Vec::new(),
        }
    }
}

/// The element that had the focus of a node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Focused {
    id: String,
    /// Whether it was the primary action.
    primary: bool,
}

impl Focused {
    fn of(view: &View) -> Option<Self> {
        let id = view.focus.as_ref()?.id.clone();
        let primary = check_fresh("primary-action", view).is_ok();
        Some(Self { id, primary })
    }
}

/// Clears the stack to `root`, which shows by its fresh rule.
fn clear(stack: &mut Vec<Entry>, root: &str) {
    stack.clear();
    stack.push(Entry {
        cleared: true,
        ..Entry::new(root)
    });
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
    /// The node on top did not change: the row of the controller that pressed
    /// A has the focus and shows that it responds.
    Checked,
    /// The node on top did not change.
    Same,
}

/// A place the graph allows after an input.
#[derive(Debug, Clone)]
struct Outcome {
    stack: Vec<Entry>,
    entered: Entered,
    /// Whether the game being launched stays behind home once it maps.
    behind_home: bool,
}

/// What the conditions about the drives for games say.
#[derive(Debug, Clone, Copy)]
struct GamesDriveConditions {
    /// Whether the console's own storage holds no game.
    own_storage_empty: bool,
    known: bool,
    /// Whether the drive of the page is.
    connected: bool,
    /// Whether it holds games.
    used: bool,
    /// Whether the drive of the game is not connected.
    away: bool,
    /// Whether one can be prepared.
    disk: bool,
}

/// What the graph allows after an input, from the stack `stack`.
#[derive(Clone, Copy)]
struct Expect<'a> {
    graph: &'a Graph,
    stack: &'a [Entry],
    behind_home: bool,
    /// The focused element.
    focus: Option<&'a Element>,
    /// The game of the options panel or of the focused tile.
    game: Option<usize>,
    /// The program open, playing or suspended.
    open: Option<Program>,
    /// Whether the unit of `game` runs and is closing.
    closing: bool,
    /// Whether the buttons of `game` can be moved.
    buttons_placed: bool,
    runs: bool,
    /// Whether `game` has a layout of the buttons of its own.
    values_changed: bool,
    /// The games of the library.
    games: usize,
    /// Whether there are saves of games that are not on the console.
    orphan_saves: bool,
    games_drives: GamesDriveConditions,
    /// Whether the section of Settings shown has a row that takes the focus.
    focusable_section: bool,
    /// Whether the open game has several discs.
    discs: bool,
    /// Whether it is an app that asks for the keyboard.
    programs: bool,
    /// Whether it is a Windows game.
    for_windows: bool,
    /// Whether the keyboard is open over it.
    program_keyboard: bool,
    /// Whether an external display is connected beside the console's panel.
    external: bool,
    /// Whether the console's own panel is on, which has a backlight.
    panel: bool,
    can_sleep: bool,
    /// Whether a choice asked something of logind, which has not answered.
    pending: bool,
    /// Whether the focused toggle is on.
    toggled: bool,
    /// Whether the focused controller has shown that it responds.
    confirmed: bool,
    /// The controller that pressed the button.
    presser: u32,
    /// Whether nothing drives the interface.
    alone: bool,
    /// The USB drives connected, after a removal those left.
    drives: usize,
    /// Whether the drive that a removal takes is the one the node reads.
    read_drive: bool,
    /// Whether the update offered comes from the network.
    read_network: bool,
    /// Whether a drive holds games.
    drive_with_games: bool,
    copying: bool,
    downloads: DownloadConditions,
    recipe: RecipeConditions,
    /// Whether a connected drive holds an update.
    update_found: bool,
    updating: bool,
    /// The disks that the installer offers.
    disks: usize,
    installing: bool,
    /// Whether the battery is too low for an update or an installation.
    battery_low: bool,
    update_ready: bool,
    update_stopped: bool,
    /// The games included, and whether they fit.
    selection: (usize, bool),
    /// Whether something was added to `game`.
    has_additions: bool,
    /// Whether it can go back to its previous version.
    can_go_back: bool,
    /// Whether the focused game of the drive may go into one of the console.
    may_go_into_a_game: bool,
    /// The profiles of the console.
    profiles: usize,
    /// Whether the focused profile is the current one and a game's unit is
    /// alive.
    profile_in_game: bool,
    /// Whether a change of profile waits to take effect.
    profile_waiting: bool,
    /// Whether text entry asks for the password or the name of a network.
    text_for_network: bool,
    network_time: bool,
    networks: NetworkConditions,
    bluetooth: BluetoothConditions,
    controllers: ControllerConditions,
}

/// What the graph asks of the list of transfers.
#[derive(Clone, Copy)]
struct DownloadConditions {
    listed: bool,
    pausable: bool,
    paused: bool,
    needs_player: bool,
    failed: bool,
    received: bool,
    recipe_connected: bool,
    /// Whether its installer can be opened, to answer it or after a failure, and
    /// whether it is, behind home.
    asks: bool,
    not_installed: bool,
    installing: bool,
    open: bool,
    /// Whether one is copied from a drive.
    reads_drive: bool,
}

/// What it asks of the recipes of the drive that Import reads, and of the page of
/// one.
#[derive(Clone, Copy)]
struct RecipeConditions {
    games_found: bool,
    recipes_found: bool,
    installable: bool,
    known: bool,
    asks: bool,
    offered: bool,
}

/// What the graph asks of the controllers.
#[derive(Clone, Copy)]
struct ControllerConditions {
    listed: bool,
    several: bool,
    /// Whether the controller of the page is connected.
    connected: bool,
    /// Whether the device of the page is paired.
    paired: bool,
}

/// What the graph asks of Bluetooth and of airplane mode.
#[derive(Clone, Copy)]
struct BluetoothConditions {
    adapter: bool,
    /// Whether airplane mode keeps it off.
    off: bool,
    connecting: bool,
    /// Whether the page that pairs is for headphones.
    pairs_headphones: bool,
    headphones_listed: bool,
    airplane_mode_offered: bool,
}

/// What the graph asks of the networks.
#[derive(Clone, Copy)]
struct NetworkConditions {
    /// Whether the section lists them: the rows of the other sections show
    /// all along.
    listed: bool,
    /// Whether the focused toggle cannot be switched.
    blocked: bool,
    /// That of the focused row or of the page, or else one the console knows.
    usable: bool,
    known: bool,
    secured: bool,
    connected: bool,
    name_missing: bool,
}

impl Expect<'_> {
    fn same(&self) -> Outcome {
        Outcome {
            stack: self.stack.to_vec(),
            entered: Entered::Same,
            behind_home: self.behind_home,
        }
    }

    fn moved(&self) -> Outcome {
        Outcome {
            entered: Entered::Moved,
            ..self.same()
        }
    }

    /// The phase of the system: the first boot or the installer until the
    /// stack is cleared of it.
    fn phase(&self) -> &'static str {
        let mut nodes = self
            .stack
            .iter()
            .filter_map(|entry| self.graph.nodes.get(&entry.node));
        nodes
            .find_map(|node| {
                [FIRST_BOOT_PHASE, INSTALLER_PHASE]
                    .into_iter()
                    .find(|&phase| node.phases == [phase])
            })
            .unwrap_or(SHELL_PHASE)
    }

    fn top(&self) -> &str {
        self.stack.last().map_or("", |entry| entry.node.as_str())
    }

    /// What HOME asked of a launch goes with the launch.
    fn with(&self, stack: Vec<Entry>, entered: Entered) -> Outcome {
        Outcome {
            behind_home: self.behind_home
                && stack.iter().any(|entry| self.graph.is_launch(&entry.node)),
            stack,
            entered,
        }
    }

    fn on_stack(&self, id: &str) -> bool {
        self.stack.iter().any(|entry| entry.node == id)
    }

    /// Whether what is open is a game that asks questions before it installs.
    fn installer_open(&self) -> bool {
        matches!(self.open, Some(Program::Installer(_)))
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
            "first-boot" => self.phase() == FIRST_BOOT_PHASE,
            "installer" => self.phase() == INSTALLER_PHASE,
            "no-internal-drive" => self.disks == 0,
            // The walks change no disk.
            "chosen-drive-gone" => false,
            "text-for-network" => self.text_for_network,
            "several-profiles" => self.profiles > 1,
            "profiles-full" => self.profiles == MAX_PROFILES,
            "profile-current" => self.focus.is_some_and(|focus| focus.current),
            "profile-in-game" => self.profile_in_game,
            "profile-waiting" => self.profile_waiting,
            "drive-with-games" => self.drive_with_games,
            // The languages fit on a screen.
            "long-list" => false,
            "no-controller" => self.alone,
            "critical-battery-open" => self.on_stack(BATTERY_CRITICAL),
            "write-in-progress" => {
                self.copying || self.updating || self.installing || self.downloads.reads_drive
            }
            "copy-running" => self.copying,
            "transfers-listed" => self.copying || self.downloads.listed,
            "downloads-listed" => self.downloads.listed,
            "download-pausable" => self.downloads.pausable,
            "download-paused" => self.downloads.paused,
            "download-needs-player" => self.downloads.needs_player,
            "recipe-connected" => self.downloads.recipe_connected,
            "games-found" => self.recipe.games_found,
            "recipes-found" => self.recipe.recipes_found,
            "recipe-installable" => self.recipe.installable,
            "program-known" => self.recipe.known,
            "files-asked" => self.recipe.asks,
            "supplies-offered" => self.recipe.offered,
            "download-failed" => self.downloads.failed,
            "download-asks" => self.downloads.asks,
            "download-not-installed" => self.downloads.not_installed,
            "download-installing" => self.downloads.installing,
            "download-open" => self.downloads.open,
            "download-received" => self.downloads.received,
            "update-found" => self.update_found,
            // Each of the drives left holds one.
            "other-update" => self.update_found && self.drives > 0,
            "update-running" => self.updating,
            "update-ready" => self.update_ready,
            "update-stopped" => self.update_stopped,
            "battery-low" => self.battery_low,
            "import-on-stack" => self
                .stack
                .iter()
                .any(|entry| entry.node.starts_with("Import: ")),
            "drive-mounted" => self.drives > 0,
            "several-drives" => self.drives.max(self.disks) > 1,
            "read-drive" => self.read_drive,
            "read-network" => self.read_network,
            "nothing-selected" => self.selection.0 == 0,
            "selection-fits" => self.selection.1,
            "no-games" => self.games == 0,
            "orphan-saves" => self.orphan_saves,
            "own-storage-empty" => self.games_drives.own_storage_empty,
            "games-drive-known" => self.games_drives.known,
            "games-drive-connected" => self.games_drives.connected,
            "games-drive-used" => self.games_drives.used,
            "game-drive-away" => self.games_drives.away,
            "disk-to-prepare" => self.games_drives.disk,
            "request-pending" => self.pending,
            "sleep-available" => self.can_sleep && self.phase() == SHELL_PHASE,
            "backlight" => self.panel,
            "launching" => self.on_stack(LAUNCHING) || self.on_stack(LAUNCHING_SPINNER),
            "playing" => self.top() == self.graph.playing,
            "game-open" => self.open.is_some(),
            "game-in-front" => self.open.is_some() && self.on_stack(&self.graph.playing),
            "game-suspended" => self.open.is_some() && self.open == self.game.map(Program::Game),
            "other-game-suspended" => {
                self.open.is_some() && self.open != self.game.map(Program::Game)
            }
            "game-closing" => self.closing,
            "additions-listed" => self.has_additions,
            "previous-version" => self.can_go_back,
            "destinations-offered" => self.may_go_into_a_game,
            "buttons-placed" => self.buttons_placed,
            "game-runs" => self.runs,
            "values-changed" => self.values_changed,
            "more-than-row" => self.games > ROW_SLOTS,
            "screen-choice" => self.external,
            "several-discs" => self.discs,
            "takes-keyboard" => self.programs || self.for_windows || self.installer_open(),
            "asks-for-keyboard" => self.programs,
            "program-keyboard-open" => self.program_keyboard,
            "disc-in-drive" => self.focus.is_some_and(|focus| focus.current),
            "toggled-on" => self.toggled,
            "focused-row-confirmed" => self.confirmed,
            "presser-focused" => self
                .focus
                .is_some_and(|focus| focus.id == Element::controller(self.presser).id),
            "network-time" => self.network_time,
            "switch-blocked" => self.networks.blocked,
            "wifi-on" => self.networks.listed,
            "bluetooth-adapter" => self.bluetooth.adapter,
            "bluetooth-off" => self.bluetooth.off,
            "controllers-listed" => self.controllers.listed,
            "several-controllers" => self.controllers.several,
            "controller-connected" => self.controllers.connected,
            "device-paired" => self.controllers.paired,
            "connecting" => self.bluetooth.connecting,
            "pairs-headphones" => self.bluetooth.pairs_headphones,
            "headphones-listed" => self.bluetooth.headphones_listed,
            "airplane-mode-offered" => self.bluetooth.airplane_mode_offered,
            "network-usable" => self.networks.usable,
            "network-known" => self.networks.known,
            "network-secured" => self.networks.secured,
            "network-connected" => self.networks.connected,
            "network-name-missing" => self.networks.name_missing,
            "section-has-focusable-row" => self.focusable_section,
            _ => return Err(format!("the condition `{name}` is not walked yet")),
        })
    }

    /// Whether `view`, the node on top, shows the elements the graph names:
    /// each named element of its actions while one of them holds, and no
    /// other, unless A acts on the whole node. A pending request holds the
    /// choices, and a section may have nothing to choose: they still show.
    fn check_elements(&self, view: &View) -> Result<(), String> {
        let shown = Expect {
            pending: false,
            focusable_section: true,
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
        let acts_on_any = |edge: &Edge| edge.button == "A" && edge.on.is_none();
        if node.actions.iter().any(acts_on_any) {
            return Ok(());
        }
        match view.elements.iter().find(|element| {
            element.name.or(element.class).is_some()
                && !named.keys().any(|on| element.accepted_by(on))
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

    /// Pops the layers on top.
    fn close_layers(&self, stack: &mut Vec<Entry>) {
        while stack
            .last()
            .is_some_and(|top| self.graph.is_layer(&top.node))
        {
            stack.pop();
        }
    }

    /// Opens `target` from the top of the stack by an action.
    fn open(&self, edge: &Edge, target: &str) -> Outcome {
        let mut stack = self.stack.to_vec();
        match target {
            "pop" | "flow-opener" => {
                stack.pop();
                return self.with(stack, Entered::Return);
            }
            "pop-layers" => {
                self.close_layers(&mut stack);
                return self.with(stack, Entered::Return);
            }
            _ => {}
        }
        if let Some(ids) = target.strip_prefix("pop-to:") {
            while stack
                .last()
                .is_some_and(|top| ids.split('|').all(|id| id != top.node))
            {
                stack.pop();
            }
            return self.with(stack, Entered::Return);
        }
        if edge.clears_stack {
            clear(&mut stack, &self.graph.root);
        } else if edge.closes_layers {
            self.close_layers(&mut stack);
        }
        self.graph.show(&mut stack, target);
        self.with(stack, Entered::Fresh)
    }

    /// A button that acts on the focused element, or on the whole node: its
    /// action leads to its target, or into the section; with none, nothing
    /// changes.
    fn press(&self, button: &str) -> Result<Outcome, String> {
        let node = self.graph.node(self.top())?;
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
            None if edge.on.as_deref() == Some("row:controller") => Outcome {
                entered: Entered::Checked,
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
            "previous-step" => {
                let mut stack = self.stack.to_vec();
                let mut passed = stack.pop().map(|left| left.passed).unwrap_or_default();
                let (entry, entered) = match passed.pop() {
                    Some(entry) => {
                        let steps = (self.graph.node(&entry.node)?.step, node.step);
                        if !matches!(steps, (Some(from), Some(to)) if from == to || from + 1 == to)
                        {
                            return Err(format!("`{}` led to `{}`", entry.node, self.top()));
                        }
                        (Entry { passed, ..entry }, Entered::Return)
                    }
                    // Not shown in this boot.
                    None => {
                        let previous = self.graph.previous_step(node);
                        let previous = previous
                            .ok_or_else(|| format!("no step comes before `{}`", self.top()))?;
                        (Entry::new(previous), Entered::Fresh)
                    }
                };
                stack.push(entry);
                Ok(self.with(stack, entered))
            }
            "none" => Ok(self.same()),
            other => Err(format!("`back = {other}` is not walked yet")),
        }
    }

    /// Whether the node on top waits for logind's answer: B, HOME and its hold
    /// do nothing meanwhile.
    fn waits(&self, node: &Node) -> bool {
        self.pending && node.actions.iter().any(|edge| edge.request)
    }

    /// A press of HOME.
    fn home(&self) -> Result<Outcome, String> {
        let node = self.graph.node(self.top())?;
        if self.waits(node) || self.phase() != SHELL_PHASE {
            return Ok(self.same());
        }
        let mut stack = self.stack.to_vec();
        match node.home.as_deref() {
            Some("clear") => {
                let launch = stack
                    .iter()
                    .position(|entry| self.graph.is_launch(&entry.node));
                if let Some(launch) = launch {
                    stack.truncate(launch + 1);
                    return Ok(Outcome {
                        stack,
                        entered: Entered::Return,
                        behind_home: true,
                    });
                }
                clear(&mut stack, &self.graph.root);
                Ok(self.with(stack, Entered::Fresh))
            }
            Some("launch") => Ok(Outcome {
                behind_home: true,
                ..self.same()
            }),
            Some("none") | None => Ok(self.same()),
            Some(other) => Err(format!("`home = {other}` is not walked yet")),
        }
    }

    /// A hold of HOME, or `quick`.
    fn menu(&self) -> Result<Outcome, String> {
        if self.waits(self.graph.node(self.top())?) {
            return Ok(self.same());
        }
        self.menu_on(self.stack.to_vec())
    }

    /// A hold of HOME at the top of `stack`.
    fn menu_on(&self, mut stack: Vec<Entry>) -> Result<Outcome, String> {
        let top = stack
            .last()
            .map(|entry| entry.node.clone())
            .unwrap_or_default();
        let node = self.graph.node(&top)?;
        match node.menu.as_str() {
            "open" => {
                stack.push(Entry::new(&self.graph.quick_access));
                Ok(self.with(stack, Entered::Fresh))
            }
            "replace" => {
                stack.pop();
                self.menu_on(stack)
            }
            "close" => {
                stack.pop();
                Ok(self.with(stack, Entered::Return))
            }
            "close-all" => {
                stack.pop();
                if stack
                    .last()
                    .is_some_and(|entry| entry.node == self.graph.quick_access)
                {
                    stack.pop();
                    Ok(self.with(stack, Entered::Return))
                } else if node.menu_else.as_deref() == Some("open") {
                    self.menu_on(stack)
                } else {
                    Err(format!("`{top}` closes all without quick access under it"))
                }
            }
            "none" => Ok(self.same()),
            other => Err(format!("`menu = {other}` is not walked yet")),
        }
    }

    /// A system event, by its names in the graph: the `event:` action of the
    /// topmost node on the stack that has one, otherwise a global event of
    /// the phase; none when the graph does not know the event.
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
        // A node of several phases takes the current one.
        let phase = self.phase();
        let phases = match top.phases.iter().find(|of| *of == phase) {
            Some(current) => std::slice::from_ref(current),
            None => &top.phases,
        };
        let mut outcome = None;
        for global in self
            .graph
            .globals
            .iter()
            .filter(|global| names.contains(&global.event.as_str()))
            .filter(|global| global.phases.iter().any(|phase| phases.contains(phase)))
        {
            if self.holds(&global.when)? && outcome.replace(self.global(global)?).is_some() {
                return Err(format!("two global events `{}` at once", global.event));
            }
        }
        Ok(outcome)
    }

    fn global(&self, global: &Global) -> Result<Outcome, String> {
        let Some(target) = global
            .target
            .as_deref()
            .filter(|target| !self.on_stack(target) && !self.graph.is(target, "overlay"))
        else {
            return Ok(self.same());
        };
        let admits = self.graph.node(self.top())?.admits.as_ref();
        if admits.is_some_and(|admits| !admits.contains(&global.event)) {
            return Ok(self.same());
        }
        let mut stack = self.stack.to_vec();
        if self.graph.node(self.top())?.ended_by_events
            && self.graph.node(target)?.kind != "overlay"
        {
            stack.pop();
        }
        if global.over_menu_if_playing && self.graph.over_game.iter().any(|id| id == self.top()) {
            stack.push(Entry::new(&self.graph.quick_access));
        }
        if global.closes_layers {
            self.close_layers(&mut stack);
        }
        stack.push(Entry::new(target));
        Ok(self.with(stack, Entered::Fresh))
    }

    /// Where `happening`, which `symbol` is in the graph, leads.
    fn outcome(&self, happening: Happening, symbol: Symbol) -> Result<Outcome, String> {
        let unknown = |name: &dyn std::fmt::Debug| {
            format!("the graph has no event {name:?} on `{}`", self.top())
        };
        match (happening, symbol) {
            (Happening::Press, Symbol::A | Symbol::OtherA) => self.press("A"),
            (Happening::Press, Symbol::B) => self.back(),
            (Happening::Press, Symbol::Home) => self.home(),
            (Happening::Press, Symbol::Hold | Symbol::Quick) => self.menu(),
            (Happening::Press, Symbol::Options) => self.press("option"),
            (Happening::Press, Symbol::Y) => self.press("Y"),
            (Happening::Press, Symbol::L1) => self.press("L1"),
            (Happening::Press, Symbol::R1) => self.press("R1"),
            (Happening::Press | Happening::Unseen, _) => Ok(self.same()),
            (Happening::Event(names), _) => self.event(names)?.ok_or_else(|| unknown(&names)),
            (Happening::OpenersGone(opened), _) => self.openers_gone(opened),
            (Happening::GameEnd(name), _) => self.game_end(&[name])?.ok_or_else(|| unknown(&name)),
        }
    }

    /// Every page and layer that closes with its opener does, if one of
    /// `opened` is there.
    fn openers_gone(&self, opened: &[&str]) -> Result<Outcome, String> {
        let mut outcome = self.same();
        loop {
            let mut nodes = outcome.stack.iter().map(|entry| entry.node.as_str());
            if !nodes.any(|node| opened.contains(&node)) {
                return Ok(outcome);
            }
            let left = Expect {
                stack: &outcome.stack,
                ..*self
            };
            match left.event(&["opener-gone"])? {
                Some(next) => outcome = next,
                None => return Ok(outcome),
            }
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
    /// quick access stays over it, and its target replaces it.
    fn replace(&self, position: usize, edge: &Edge) -> Result<Outcome, String> {
        let mut stack = self.stack[..position].to_vec();
        let kept: Vec<Entry> = if edge.closes_layers {
            self.close_layers(&mut stack);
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
            Some(target) if target.starts_with("pop-to:") => {
                let id = target.trim_start_matches("pop-to:");
                while stack.last().is_some_and(|top| top.node != id) {
                    stack.pop();
                }
                Entered::Return
            }
            Some(target) => {
                if edge.clears_stack {
                    clear(&mut stack, &self.graph.root);
                }
                // After HOME, the game stays behind home.
                if !(self.behind_home && target == self.graph.playing) {
                    let left = &self.stack[position];
                    if self.graph.steps_back(target) && self.graph.same_flow(&left.node, target) {
                        stack.push(left.clone());
                    }
                    self.graph.show(&mut stack, target);
                }
                Entered::Fresh
            }
        };
        if !kept.is_empty() {
            let layer = &kept[0].node;
            // A game that maps under a layer shows under quick access, if it
            // can open there; one already there does under the layers that open
            // over that menu.
            let under_menu = if matches!(entered, Entered::Fresh) {
                *layer != self.graph.quick_access && self.graph.node(layer)?.menu != "none"
            } else {
                self.graph.opens_over_menu(layer)
            };
            if under_menu
                && stack
                    .last()
                    .is_some_and(|top| top.node == self.graph.playing)
            {
                stack.push(Entry::new(&self.graph.quick_access));
            }
            stack.extend(kept);
            return Ok(self.with(stack, Entered::Same));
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
        view.elements
            .iter()
            .find(|element| element.current)
            .or(view.elements.first())
            .map(|element| element.id.as_str())
    } else if rule == "usb-drive-if-new-games" {
        let drive = view.elements.iter().find(|element| element.new_games);
        drive
            .or(view.elements.first())
            .map(|element| element.id.as_str())
    } else if rule == "primary-action" {
        let buttons = || {
            view.elements
                .iter()
                .filter(|element| element.kind == "button")
        };
        let named = |name: &str| buttons().find(|button| button.name == Some(name));
        named("Import <n> games")
            .or(named("Go to home"))
            .or(buttons().next())
            .map(|button| button.id.as_str())
    } else if rule == "safe-choice" {
        let offers_sleep = view
            .elements
            .iter()
            .any(|element| element.name == Some("Sleep"));
        return match &view.focus {
            Some(Element {
                kind: "button",
                name: Some("Back" | "Keep"),
                ..
            }) => Ok(()),
            Some(Element {
                kind: "button",
                name: Some("Sleep"),
                ..
            }) => Ok(()),
            Some(Element {
                kind: "button",
                name: Some("Cancel" | "Keep playing" | "OK"),
                ..
            }) if !offers_sleep => Ok(()),
            _ => Err(format!("focus on {focus:?}, not on the safe choice")),
        };
    } else if let Some(on) = rule.strip_prefix("fixed:") {
        let fixed = view.elements.iter().find(|element| element.accepted_by(on));
        match fixed.map(|element| element.id.as_str()) {
            Some(fixed) => Some(fixed),
            // The element that stands in for one the shell does not show yet.
            None if GAPS.contains(&(view.node, on)) => {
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
    stored: Option<&Focused>,
    gone_fresh: bool,
) -> Result<(), String> {
    match rule {
        "opener" | "stable-id" => {
            let focus = view.focus.as_ref().map(|focus| focus.id.as_str());
            match stored {
                Some(Focused { id, primary })
                    if view.elements.iter().any(|element| element.id == *id) =>
                {
                    // Another primary action may show: it takes the focus of the
                    // one before.
                    let follows =
                        *primary && fresh == "primary-action" && check_fresh(fresh, view).is_ok();
                    if focus == Some(id) || follows {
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
        "current-value" => check_fresh(rule, view),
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

/// What the shell asked and the console answers at once.
#[derive(Debug, Clone, Hash)]
enum Question {
    TimeZones,
    Clock,
    /// The time zone set, which timedated reports.
    TimeZone(String),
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
    /// Whether the games are of several discs.
    discs: bool,
    /// Whether they are apps that ask for the keyboard.
    programs: bool,
    /// Whether the app in front has a field for text.
    field: bool,
    /// Whether an external display is connected beside the console's panel;
    /// none on a console whose displays stay as they are.
    external: Option<bool>,
    /// Whether an installer lost its window in front, with no press since.
    installer_comes_back: bool,
    /// The configuration of the displays the shell asked for, and the
    /// compositor has not answered yet.
    configured: Option<(u32, Configuration)>,
    /// Whether the console's own panel is on.
    panel: bool,
    can_sleep: bool,
    power_key_held: bool,
    system_row: bool,
    profile_button: bool,
    /// The USB drives, in the order they were connected; none on a console
    /// that no drive is plugged into.
    drives: Option<Vec<WalkedDrive>>,
    /// The drive an import copies from.
    copying: Option<DriveId>,
    /// Whether the walk presses ≡.
    options: bool,
    /// Whether the battery is critical; none on a console whose battery the
    /// walk leaves alone.
    battery_critical: Option<bool>,
    /// Whether the player closed the dialog of this critical battery.
    battery_answered: bool,
    /// Whether each drive holds an update.
    updates: bool,
    /// Whether the only drive holds a game that asks questions before it installs.
    installers: bool,
    /// Whether an update is looked for online.
    looks_online: bool,
    /// Where the update applied comes from.
    updating: Option<Origin>,
    update_ready: bool,
    /// What the shell asked of the system last, until it answers.
    request: Option<Asked>,
    /// Whether the shell let the system go on while a game ran that it had
    /// not asked to stop.
    let_go_running: bool,
    question: Option<Question>,
    /// The controller connected, on a console whose controllers go and come
    /// back.
    controller: Option<Option<u32>>,
    /// Whether the second of two controllers is connected, on a console that has
    /// them.
    players: Option<bool>,
    /// Whether the second one went during the game in front, and nobody has
    /// answered the dialog about it yet.
    lost: bool,
    /// What NetworkManager tells, on a console with the hardware for it.
    network: Option<wireless::State>,
    /// Whether the network's time sets the clock; none on a console that no
    /// cable connects.
    network_time: Option<bool>,
    /// The name of the network that is looked for.
    finding: Option<Ssid>,
    /// What BlueZ tells, on a console with an adapter for it.
    bluetooth: Option<Radio>,
    saves: Vec<(ProfileId, GameId)>,
    /// The recipe whose page waits for what the console has of it.
    looking: Option<Find>,
    /// The recipe whose program was asked for, until its transfer is added.
    asked: Option<Find>,
    /// The Windows games that something was added to, with whether each still has its
    /// previous version; none on a console without such games.
    added: Option<BTreeMap<GameId, bool>>,
    /// On a console with a drive for games.
    places: Option<Places>,
}

/// The drives for games of the walk, and those that could be.
#[derive(Debug, Clone, Hash)]
struct Places {
    /// Those that the library knows, and whether it reaches their games.
    known: Vec<(GamesDriveId, bool)>,
    found: Vec<WalkedPartition>,
    /// By their names.
    disks: Vec<&'static str>,
}

#[derive(Debug, Clone, Copy, Hash)]
struct WalkedPartition {
    id: GamesDriveId,
    disk: &'static str,
    mounted: bool,
}

/// The Bluetooth of the walk.
#[derive(Debug, Clone, Hash)]
struct Radio {
    /// Whether the adapter is there.
    adapter: bool,
    paired: BTreeSet<DeviceId>,
    pairing: Option<DeviceId>,
}

/// A drive of the walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct WalkedDrive {
    id: DriveId,
    /// What the last scan of it gave; none until it ends.
    scanned: Option<Scanned>,
    /// What the one before gave, until then.
    before: Option<Scanned>,
    /// Whether it was connected after the removal that the screen tells of.
    returned: bool,
}

impl WalkedDrive {
    /// What the last scan that read it gave.
    fn last_scanned(&self) -> Option<Scanned> {
        self.scanned
            .or(self.before)
            .filter(|&scanned| scanned != Scanned::Unreadable)
    }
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
    program: Program,
    started: bool,
    toplevel: Toplevel,
    /// Whether the game's launch is over, in front or behind home.
    launched: bool,
    stop_requested: bool,
    /// Whether the game failed: it is closing, its stop asked for or not.
    failed: bool,
    killed: bool,
    /// Whether a pause or a resume was asked for, and may still fail.
    controlled: bool,
    paused: bool,
    /// Whether it was asked to pause while paused, or to resume while running.
    controlled_twice: bool,
}

impl Unit {
    fn closing(&self) -> bool {
        self.stop_requested || self.failed
    }

    /// Whether the shell knows of a window of the unit.
    fn shows(&self) -> bool {
        self.started && self.toplevel == Toplevel::Mapped
    }

    fn is_installer(&self) -> bool {
        matches!(self.program, Program::Installer(_))
    }

    /// Whether a failed stop leaves a game to resume: one the player closed.
    fn resumable(&self) -> bool {
        !self.is_installer() && self.launched && !self.failed && self.toplevel == Toplevel::Mapped
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Toplevel {
    Unmapped,
    Mapped,
    Gone,
}

impl World {
    fn start(&mut self, program: Program) {
        self.second = !self.second;
        self.unit = Some(Unit {
            name: format!("hearth-game-{}.service", u8::from(self.second)),
            program,
            started: false,
            toplevel: Toplevel::Unmapped,
            launched: false,
            stop_requested: false,
            failed: false,
            killed: false,
            controlled: false,
            paused: false,
            controlled_twice: false,
        });
    }

    fn apply(&mut self, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::StartGame { game } => self.start(Program::Game(*game)),
                Effect::Transfer(Order::Open(id)) => self.start(Program::Installer(*id)),
                Effect::StopGame => {
                    if let Some(unit) = &mut self.unit {
                        unit.stop_requested = true;
                        // A stop thaws the unit.
                        unit.paused = false;
                    }
                }
                Effect::KillGame => {
                    if let Some(unit) = &mut self.unit {
                        unit.killed = true;
                    }
                }
                Effect::PauseGame | Effect::ResumeGame => {
                    if let Some(unit) = &mut self.unit {
                        let pause = matches!(effect, Effect::PauseGame);
                        unit.controlled = true;
                        unit.controlled_twice |= unit.paused == pause;
                        unit.paused = pause;
                    }
                }
                Effect::Request(request) => self.request = Some(Asked::Power(*request)),
                Effect::RequestReset => self.request = Some(Asked::Reset),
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
                Effect::LookForUpdateOnline => self.looks_online = true,
                Effect::ApplyUpdate(update) => {
                    self.updating = Some(match update.source {
                        updates::Source::Drive { drive, .. } => Origin::Drive(drive),
                        updates::Source::Online => Origin::Online,
                    });
                }
                Effect::Recipe(recipes::Command::Look(find, _)) => {
                    self.looking = Some(find.clone())
                }
                Effect::Recipe(recipes::Command::Ask { find, .. }) => {
                    self.asked = Some(find.clone());
                }
                Effect::ReadTimeZones => self.question = Some(Question::TimeZones),
                Effect::ReadClock => self.question = Some(Question::Clock),
                Effect::SetClock(ClockCommand::SetTimeZone(id)) => {
                    self.question = Some(Question::TimeZone(id.clone()));
                }
                Effect::ScanDrive { drive, .. } => {
                    for connected in self.drives.iter_mut().flatten() {
                        if connected.id == *drive {
                            connected.before = connected.last_scanned();
                            connected.scanned = None;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The program open: its unit runs, it has a toplevel to show, and it is
    /// not closing. An installer goes on without one.
    fn open(&self) -> Option<Program> {
        self.unit
            .as_ref()
            .filter(|unit| (unit.shows() || unit.is_installer()) && !unit.closing())
            .map(|unit| unit.program)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Symbol {
    A,
    /// A of the second controller, where it matters who presses.
    OtherA,
    B,
    /// HOME, released at once.
    Home,
    /// HOME, held until it opens or closes the menu.
    Hold,
    Quick,
    /// ≡.
    Options,
    /// Y, where the shell takes it.
    Y,
    /// The next two, where it takes them.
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
    /// The power key, held until it opens the power menu.
    PowerKeyHeld,
    /// logind refuses what a choice asked, or systemd the factory reset.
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
    UpdateReady,
    UpdateStopped,
    /// A cable connects the console to a network, or no longer does.
    Cable,
    /// The look for an update online finds one.
    OnlineAnswer,
    Installed,
    InstallFailed,
    /// The only controller goes.
    ControllerGone,
    /// It comes back.
    ControllerBack,
    /// The controller of the second player goes, or comes back.
    SecondPlayer,
    /// Nothing drives the interface, and a gamepad in pairing mode is found.
    GamepadFound,
    /// The gamepad being paired is connected and pressed.
    GamepadAnswers,
    PairFailed,
    /// The device being paired is.
    Paired,
    /// The Bluetooth adapter goes, or comes back.
    Adapter,
    /// The player types a text that the entry takes, and ends it.
    Text,
    /// The app in front enables a field for text, or leaves it.
    Field,
    /// The join under way ends well, or the name looked for is found.
    Joined,
    WrongPassword,
    JoinFailed,
    /// A switch of the device turns its radios off, or back on.
    RadioSwitch,
    /// The network's time arrives, or no longer does.
    NetworkTime,
    /// The drive for games goes, or comes back.
    GamesDrive,
    /// The battery becomes critical, or the charger is connected.
    Battery,
    /// The download that has its turn receives something, is installed, needs the
    /// player, fails or ends.
    Received,
    Installing,
    TransferNeeds,
    TransferFailed,
    TransferDone,
    /// What the console has for the recipe of the page is read.
    Looked,
    /// The transfer of the program asked for is added.
    ProgramAsked,
}

impl Symbol {
    fn is_button(self) -> bool {
        matches!(
            self,
            Self::A
                | Self::OtherA
                | Self::B
                | Self::Home
                | Self::Hold
                | Self::Quick
                | Self::Options
                | Self::Y
                | Self::L1
                | Self::R1
                | Self::Move(_)
        )
    }
}

const SYMBOLS: [Symbol; 69] = [
    Symbol::A,
    Symbol::OtherA,
    Symbol::B,
    Symbol::Home,
    Symbol::Hold,
    Symbol::Quick,
    Symbol::Options,
    Symbol::Y,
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
    Symbol::PowerKeyHeld,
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
    Symbol::UpdateReady,
    Symbol::UpdateStopped,
    Symbol::Cable,
    Symbol::OnlineAnswer,
    Symbol::Installed,
    Symbol::InstallFailed,
    Symbol::ControllerGone,
    Symbol::ControllerBack,
    Symbol::SecondPlayer,
    Symbol::GamepadFound,
    Symbol::GamepadAnswers,
    Symbol::PairFailed,
    Symbol::Paired,
    Symbol::Adapter,
    Symbol::Text,
    Symbol::Field,
    Symbol::Joined,
    Symbol::WrongPassword,
    Symbol::JoinFailed,
    Symbol::RadioSwitch,
    Symbol::NetworkTime,
    Symbol::GamesDrive,
    Symbol::Battery,
    Symbol::Received,
    Symbol::Installing,
    Symbol::TransferNeeds,
    Symbol::TransferFailed,
    Symbol::TransferDone,
    Symbol::Looked,
    Symbol::ProgramAsked,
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
    /// The rows that open these nodes go, and what they opened with them.
    OpenersGone(&'static [&'static str]),
}

/// A state of the walk: the shell, the world around it and the graph's
/// stack that follows it.
#[derive(Clone)]
struct State {
    shell: Shell,
    zones: Arc<TimeZones>,
    now: u64,
    /// Sessions recorded so far, the clock of `last_played`.
    sessions: u64,
    world: World,
    stack: Vec<Entry>,
    behind_home: bool,
    /// What happened to the game while asleep, which acts on waking, and what
    /// else a return to the shell leads to.
    asleep: Vec<Happening>,
    /// What the scan of a drive with games finds.
    found: Arc<Found>,
    /// The transfers of the programs that the walk asks for, before they are.
    asked: Arc<[Transfer]>,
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

/// The discs of a game, the one at `current` in the drive.
fn discs(current: usize) -> Input {
    Input::Discs(Discs {
        numbers: vec![1, 3],
        current,
        failed: false,
    })
}

impl State {
    /// The world without what does not tell states apart: a drive counts by
    /// its place among those connected.
    fn world_key(&self) -> World {
        let mut world = self.world.clone();
        world.copying = world.copying.and_then(|drive| self.place(drive));
        world.updating = world.updating.and_then(|origin| match origin {
            Origin::Drive(drive) => self.place(drive).map(Origin::Drive),
            Origin::Online => Some(origin),
        });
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
    /// walk but `Tick` and `Hold` happens at the same time, and `Tick` passes
    /// the deadlines in turn. The notices and the level indicator, which the
    /// graph does not follow, are left out too.
    fn key(&self) -> u64 {
        let Shell {
            library,
            home,
            screen,
            asked_text,
            program_keyboard,
            settings_screen,
            networks,
            pairing,
            radios,
            first_boot,
            zone_lists,
            editor,
            time_zone,
            chosen_zone,
            chosen_language,
            add,
            transfers,
            // The library answers at once.
            changing: _,
            additions,
            // The lists fit on their page.
            addition_lines: _,
            // No program is installed.
            refused_files: _,
            // They tell the time left, and which run an event comes from.
            transfer_runs: _,
            next_run: _,
            import,
            profiles,
            who_plays,
            // They tell where buttons are, not where anything leads.
            game_layouts: _,
            marks: _,
            confirms_right: _,
            // The world tells what of it the screens show.
            update: _,
            // They tell when the idle timers fire, and where the buttons of the
            // first boot lead: elsewhere a state is walked on with the first
            // values that reach it.
            preferences,
            menu_entry,
            discs,
            disc_menu,
            power_menu,
            lost_controllers,
            critical_dialog,
            pending,
            release_due,
            // None once `feed` returns: the scene shows at once.
            scene_due_ms: _,
            // The same all along a walk.
            sleep_available: _,
            volume: _,
            brightness: _,
            battery,
            indicator: _,
            language,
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
            no_controller,
            // The walks have no touch screen.
            touch: _,
            displays,
            held,
            held_level_key: _,
            // Past, once `feed` returns.
            accept_from_ms: _,
            guide_pressed_ms,
            power_pressed_ms,
            sleep,
            idle,
            // Follow from the world and from `State::asleep`.
            waiting_reports: _,
            installer,
            first_screen: _,
            resume_due,
            now_ms: _,
            // Leads nowhere.
            sound_output: _,
            sound: _,
            move_sound_ms: _,
            element_pressed: _,
            // It follows the page that tests.
            test: _,
            new_order,
            controller_batteries: _,
            pressed_by: _,
            // The library has no app.
            input_idle: _,
            app_plays: _,
            network_time,
            // Follows from the networks.
            time_connections: _,
            storage,
            // The world keeps what they are.
            drives: _,
        } = &self.shell;
        let mut hasher = DefaultHasher::new();
        radios.hash(&mut hasher);
        network_time.hash(&mut hasher);
        // The order of the games' last plays, not their times.
        library.rows().hash(&mut hasher);
        let mut played: Vec<_> = library
            .rows()
            .iter()
            .filter_map(|&index| Some((library.play(index).last_played?, index)))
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
        (
            self.shell.program_keyboard().is_some(),
            program_keyboard.has_field,
            self.world.field,
        )
            .hash(&mut hasher);
        let mut stack = self.stack.clone();
        for entry in &mut stack {
            entry
                .focus
                .take_if(|_| [TEXT_ENTRY, PROGRAM_KEYBOARD].contains(&entry.node.as_str()));
        }
        let mut screen = *screen;
        if let Screen::Launching(launch)
        | Screen::QuickAccess {
            over: MenuOver::Launching(launch),
            ..
        } = &mut screen
            && let Spinner::Waiting { at } = &mut launch.spinner
        {
            *at = 0;
        }
        // The buttons of the controller lead alike on the page of a game's, but
        // for the choice their list opens on: the page is walked on with the
        // first one reached that does something, and the first that does not.
        let mut button_does_something = false;
        if let Screen::Home {
            options: Some(options),
            ..
        }
        | Screen::QuickAccess {
            over:
                MenuOver::Home {
                    options: Some(options),
                    ..
                },
            ..
        } = &mut screen
            && let Some(GamePage::Buttons(page)) = &mut options.page
            && let ButtonsFocus::Button(position) = &mut page.focus
        {
            button_does_something = self
                .shell
                .placed_buttons()
                .is_some_and(|places| places.at(*position).is_some());
            *position = Position::South;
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
        (home, screen, menu_entry, discs, disc_menu, session, mapped).hash(&mut hasher);
        button_does_something.hash(&mut hasher);
        // The rows the other sections remember do not count: they would
        // multiply the states, and lead nowhere else.
        let settings_focus = self.shell.settings_open().then(|| {
            let row = self.shell.settings_row();
            (settings_screen.section(), settings_screen.place(), row)
        });
        settings_focus.hash(&mut hasher);
        // Known once the section was shown.
        storage.kept_saves().len().hash(&mut hasher);
        asked_text
            .as_ref()
            .map(|asked| asked.subject)
            .hash(&mut hasher);
        networks.hash_place(&mut hasher);
        if let Some(pairing) = pairing {
            pairing.hash_place(self.now, &mut hasher);
        }
        preferences.airplane.hash(&mut hasher);
        let choices = (
            (language, chosen_language),
            preferences.ui_scale,
            (time_zone, chosen_zone),
        );
        // They tell which element of a list is the current one.
        let choosing = matches!(settings_screen.place(), Place::Language(_))
            || first_boot.is_some()
            || zone_lists.is_some();
        choosing.then_some(choices).hash(&mut hasher);
        new_order.hash(&mut hasher);
        first_boot.hash(&mut hasher);
        installer.hash(&mut hasher);
        zone_lists
            .as_ref()
            .map(|lists| (lists.region(), lists.city()))
            .hash(&mut hasher);
        editor
            .map(|editor| (editor.edited, editor.field))
            .hash(&mut hasher);
        (foreground, recovering, recovered, awaited).hash(&mut hasher);
        (menu_until, menu_mapped, controllers, held).hash(&mut hasher);
        (spinner_shown.map(|shown| shown.game), sleep, resume_due).hash(&mut hasher);
        (idle.light, idle.sleep_requested).hash(&mut hasher);
        (no_controller.is_open(), no_controller.is_listening()).hash(&mut hasher);
        (no_controller.in_grace(), no_controller.prompt()).hash(&mut hasher);
        (guide_pressed_ms.is_some(), power_pressed_ms.is_some()).hash(&mut hasher);
        power_menu
            .map(|menu| (menu.focus, menu.sleep_at_ms.is_some()))
            .hash(&mut hasher);
        lost_controllers.hash(&mut hasher);
        let critical = critical_dialog.map(|it| (it.focus, it.request, it.over_power_menu));
        (critical, battery.is_unanswered()).hash(&mut hasher);
        (pending.map(|pending| pending.asked), release_due).hash(&mut hasher);
        (displays.mode(), displays.mode_in_effect()).hash(&mut hasher);
        add.hash(&mut hasher);
        transfers.hash(&mut hasher);
        // The world tells the rest of the import.
        let read = self.read_drive().and_then(|drive| self.place(drive));
        (import.step(), read).hash(&mut hasher);
        (import.focused_drive(), import.focused_game()).hash(&mut hasher);
        for game in 0..self.found.contents.games.len() {
            (import.is_included(game), import.goes_into(game)).hash(&mut hasher);
        }
        import.destination().hash(&mut hasher);
        additions.as_ref().map(|(game, _)| game).hash(&mut hasher);
        displays.next_deadline_ms().is_some().hash(&mut hasher);
        displays.memory().hash(&mut hasher);
        (self.world_key(), &stack, self.behind_home, &self.asleep).hash(&mut hasher);
        hasher.finish()
    }

    fn on_stack(&self, id: &str) -> bool {
        self.stack.iter().any(|entry| entry.node == id)
    }

    /// What the graph allows from here, `view` being what the shell shows.
    fn expect<'a>(&'a self, graph: &'a Graph, view: &'a View) -> Expect<'a> {
        let import = self.shell.import();
        let drive = match self.shell.settings_screen().place() {
            Place::GamesDrive { id, .. } => Some(id),
            _ => None,
        };
        let game = match (self.shell.options(), self.shell.settings_screen().place()) {
            (Some(options), _) => Some(options.game),
            (
                None,
                Place::StorageGames(game)
                | Place::GamesDrive {
                    focus: DriveFocus::Game(game),
                    ..
                },
            ) if self.shell.settings_open() => Some(game),
            _ => self.shell.focused_game(),
        };
        let previous = game.and_then(|game| {
            let added = self.world.added.as_ref()?;
            added.get(&self.shell.library.get(game)?.id).copied()
        });
        let is_open = game.is_some_and(|game| {
            let unit = self.world.unit.as_ref();
            unit.is_some_and(|unit| unit.program == Program::Game(game))
        });
        Expect {
            graph,
            has_additions: previous.is_some(),
            can_go_back: previous == Some(true) && !is_open,
            may_go_into_a_game: self.world.added.is_some()
                && import
                    .focused_game()
                    .and_then(|game| import.games().get(game))
                    .is_some_and(|find| !find.already_on_console()),
            stack: &self.stack,
            behind_home: self.behind_home,
            focus: view.focus.as_ref(),
            game,
            open: self.world.open(),
            closing: self.world.unit.as_ref().is_some_and(|unit| {
                unit.closing() && game.is_none_or(|game| Program::Game(game) == unit.program)
            }),
            runs: game.is_none_or(|game| self.shell.runs(game)),
            buttons_placed: game.is_some_and(|game| self.shell.library.buttons(game).is_some()),
            values_changed: game
                .is_some_and(|game| self.shell.layout_choice(game) != LayoutChoice::Console),
            games: self.shell.library.len(),
            orphan_saves: !self.shell.kept_saves().is_empty(),
            games_drives: GamesDriveConditions {
                own_storage_empty: self.shell.storage_games().is_empty(),
                known: !self.shell.games_drives().is_empty(),
                connected: drive.is_some_and(|id| self.shell.drive_connected(id)),
                used: drive.is_some_and(|id| !self.shell.games_on_drive(id).is_empty()),
                away: game.is_some_and(|game| self.shell.missing_drive(game).is_some()),
                disk: !self.shell.preparable_disks().is_empty(),
            },
            focusable_section: self.shell.settings_row().is_some(),
            discs: self.world.discs,
            programs: self.world.programs,
            for_windows: self.world.added.is_some(),
            program_keyboard: self.shell.program_keyboard().is_some(),
            external: self.world.external == Some(true),
            panel: self.world.panel,
            can_sleep: self.world.can_sleep,
            pending: self.shell.request_pending(),
            toggled: self.toggled(),
            confirmed: self.confirmed(),
            presser: CONTROLLERS[0],
            alone: self.shell.awaits_controller(),
            drives: self.world.drives.as_ref().map_or(0, Vec::len),
            read_drive: self
                .first_drive()
                .is_some_and(|drive| Some(drive) == self.read_drive()),
            read_network: self.offered() == Some(Origin::Online),
            drive_with_games: self.has_games(),
            copying: self.world.copying.is_some(),
            downloads: self.download_conditions(),
            recipe: self.recipe_conditions(),
            update_found: self.world.updates
                && self
                    .world
                    .drives
                    .as_ref()
                    .is_some_and(|all| !all.is_empty()),
            updating: self.world.updating.is_some(),
            disks: self
                .shell
                .installer()
                .map_or(0, |installer| installer.disks().len()),
            installing: self.shell.installing(),
            battery_low: self.world.battery_critical == Some(true),
            update_ready: self.world.update_ready,
            update_stopped: matches!(
                self.shell.system_update().progress(),
                Progress::Stopped { .. }
            ),
            selection: (import.selection().0, self.shell.selection_fits()),
            profiles: self.shell.profiles().listed().count(),
            profile_in_game: self.world.unit.is_some()
                && self
                    .shell
                    .profiles()
                    .focused()
                    .is_some_and(|profile| profile.id == self.current),
            profile_waiting: self.shell.profiles().waiting().is_some(),
            text_for_network: self
                .shell
                .text_entry()
                .is_some_and(|(subject, _)| subject != TextSubject::Name),
            network_time: self.world.network_time == Some(true),
            networks: self.network_conditions(),
            bluetooth: BluetoothConditions {
                adapter: self.shell.has_bluetooth(),
                off: !self.shell.bluetooth_wanted(),
                connecting: self
                    .shell
                    .found_devices()
                    .any(|(_, state)| state == Pairable::Connecting),
                pairs_headphones: self.shell.settings_screen().section() == Section::Sound,
                headphones_listed: self.shell.bluetooth_wanted()
                    && self.shell.paired_headphones().next().is_some(),
                airplane_mode_offered: self.shell.has_radio()
                    && self.shell.battery().is_some()
                    && self.shell.first_boot().is_none(),
            },
            controllers: ControllerConditions {
                listed: self.world.controller.flatten().is_some()
                    || self.world.players.is_some()
                    || (self.shell.bluetooth_wanted()
                        && self.shell.paired_devices().next().is_some()),
                several: self.world.players == Some(true),
                connected: self.shell.focused_controller().is_some(),
                paired: self.shell.focused_device().is_some(),
            },
        }
    }

    fn usage(&self) -> Usage {
        let save = |&(profile, game): &(ProfileId, GameId)| Save {
            profile,
            game,
            title: None,
            installed: self.shell.library.position(&game).is_some(),
            size: 1,
            written: SystemTime::UNIX_EPOCH,
        };
        Usage {
            saves: self.world.saves.iter().map(save).collect(),
            free: STORAGE_RESERVE,
            total: 2 * STORAGE_RESERVE,
        }
    }

    /// Whether a drive that was read holds games.
    fn has_games(&self) -> bool {
        let mut drives = self.world.drives.iter().flatten();
        drives.any(|drive| drive.scanned == Some(Scanned::Games))
    }

    /// Whether a drive had games when it was last read.
    fn had_games(&self) -> bool {
        let mut drives = self.world.drives.iter().flatten();
        drives.any(|drive| drive.last_scanned() == Some(Scanned::Games))
    }

    fn download_conditions(&self) -> DownloadConditions {
        let entry = self.shell.listed_focus().and_then(|focus| match focus {
            Listed::Import => None,
            Listed::Transfer(id) => self.shell.transfers().get(id),
        });
        let hold = entry.and_then(|entry| entry.transfer.hold);
        let installs = self.world.installers && entry.is_some();
        let shown = self.world.open().is_some_and(|program| {
            entry.is_some_and(|entry| program == Program::Installer(entry.transfer.id))
        }) && self.world.unit.as_ref().is_some_and(Unit::shows);
        let closed = installs
            && entry.is_some_and(|entry| entry.phase == Phase::Waiting)
            && self.had_games();
        DownloadConditions {
            listed: !self.shell.transfers().entries().is_empty(),
            pausable: entry.is_some_and(Transfers::can_pause),
            paused: hold == Some(Hold::Paused),
            needs_player: matches!(hold, Some(Hold::Needs(_))) && !installs,
            failed: matches!(hold, Some(Hold::Failed(_))) && !installs,
            asks: closed && matches!(hold, Some(Hold::Needs(_))),
            not_installed: closed && matches!(hold, Some(Hold::Failed(_))),
            installing: installs
                && !shown
                && entry
                    .is_some_and(|entry| matches!(entry.phase, Phase::Open | Phase::Installing)),
            open: shown,
            received: entry.is_some_and(|entry| entry.transfer.progress.received > 0),
            recipe_connected: hold == Some(Hold::Needs(Need::OtherFiles)) && self.has_games(),
            reads_drive: self.shell.transfers().blocks_power(),
        }
    }

    fn recipe_conditions(&self) -> RecipeConditions {
        let import = self.shell.import();
        let page = import.recipe();
        let looked = page.is_some() && self.world.looking.is_none();
        let found = import.found();
        RecipeConditions {
            games_found: found.is_some_and(|found| !found.contents.games.is_empty()),
            recipes_found: found.is_some_and(|found| !found.contents.recipes.is_empty()),
            installable: self.shell.recipe_refusal().is_none(),
            // The program of the second recipe is on the console.
            known: looked && page.is_some_and(|page| page.find().position == 1),
            asks: page
                .and_then(RecipePage::found)
                .is_some_and(|found| !found.recipe.files.is_empty()),
            offered: page.is_some_and(|page| match page.focus() {
                Some(RecipeRow::File(file)) => !page.supplies(file).is_empty(),
                _ => false,
            }),
        }
    }

    fn network_conditions(&self) -> NetworkConditions {
        let focused = self.shell.focused_network();
        let standing = focused.map(|(_, standing)| standing);
        NetworkConditions {
            listed: self.shell.networks().next().is_some(),
            blocked: match self.shell.settings_row() {
                Some(SettingsRow::Wifi) => self.shell.wifi_blocked(),
                Some(SettingsRow::Bluetooth) => {
                    self.shell.bluetooth_wanted() && self.shell.needs_bluetooth()
                }
                _ => false,
            },
            usable: !matches!(standing, Some(Standing::NeedsAccount | Standing::TooOld)),
            known: focused.is_none_or(|(network, _)| network.known),
            secured: focused
                .is_some_and(|(network, _)| network.id.security == Security::Passphrase),
            connected: standing == Some(Standing::Connected),
            name_missing: self.shell.join_error() == Some(JoinError::NameNotFound),
        }
    }

    fn confirmed(&self) -> bool {
        self.shell.first_boot().is_some_and(|first_boot| {
            first_boot
                .controller(self.shell.controllers())
                .is_some_and(|id| first_boot.responds(id))
        })
    }

    fn first_drive(&self) -> Option<DriveId> {
        Some(self.world.drives.as_ref()?.first()?.id)
    }

    /// Where the update that the stage offers comes from.
    fn offered(&self) -> Option<Origin> {
        match self.shell.settings_screen().place() {
            Place::UpdateStage {
                step: UpdateStep::Found(origin),
                ..
            } if self.on_stack(UPDATE_FOUND) => Some(origin),
            _ => None,
        }
    }

    /// The drive that the state of the update or of the import reads, or
    /// copied from.
    fn read_drive(&self) -> Option<DriveId> {
        let applied = self
            .world
            .updating
            .filter(|_| self.on_stack(UPDATE_APPLYING));
        match self.offered().or(applied) {
            Some(Origin::Drive(drive)) => return Some(drive),
            Some(Origin::Online) => return None,
            None => {}
        }
        if self.on_stack(IMPORT_STORAGE_FULL) {
            return self.shell.import().outcome().map(|ended| ended.drive());
        }
        if self.on_stack(OPEN_INSTALLER) {
            return self.first_drive();
        }
        let read = self.shell.import().drive().map(|drive| drive.id);
        read.or(self.world.copying)
    }

    fn toggled(&self) -> bool {
        if self.shell.menu_entry() == Some(MenuEntry::AirplaneMode) {
            return self.shell.airplane_mode();
        }
        let import = self.shell.import();
        if let Some(game) = import.focused_game() {
            return import.is_included(game);
        }
        let preferences = self.shell.preferences();
        match self.shell.settings_row() {
            Some(SettingsRow::FillScreen) => preferences.picture.fill_screen,
            Some(SettingsRow::InterfaceSounds) => preferences.interface_sounds,
            Some(SettingsRow::Vibration) => preferences.vibration,
            Some(SettingsRow::ReducedMotion) => preferences.reduced_motion,
            Some(SettingsRow::LookForUpdates) => preferences.look_for_updates,
            Some(SettingsRow::WiredConnection) => self.shell.wired().0,
            Some(SettingsRow::Wifi) => self.shell.wifi_on(),
            Some(SettingsRow::AirplaneMode) => self.shell.airplane_mode(),
            Some(SettingsRow::Bluetooth) => self.shell.bluetooth_wanted(),
            _ => false,
        }
    }

    /// Hands `input` to the shell; the compositor reports at once the
    /// foreground and the displays the shell asks for, the library what became
    /// of the profiles, and the console answers its questions.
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
        for effect in &effects {
            if let Effect::Profile(request) = effect {
                let report = self.carry_out(request.clone());
                self.handle(Input::Profile(report));
            } else if let Effect::RemoveGame(game) = effect {
                self.handle(Input::Import(Report::Removed {
                    id: *game,
                    kept: None,
                }));
            } else if let Effect::Version(command) = effect {
                if let Some(report) = self.version_answer(*command) {
                    self.handle(Input::Import(report));
                }
            } else if let Effect::Storage(command) = effect {
                self.storage_command(command.clone());
            } else if let Effect::ChangeDisc(place) = effect {
                self.handle(discs(*place));
            } else if let Effect::LookForUpdate { drive, .. } = effect
                && self.world.updates
            {
                self.handle(Input::Update(updates::Report::Found {
                    drive: *drive,
                    version: UPDATE.into(),
                    directory: PathBuf::new(),
                }));
            }
        }
        if self.shell.import().recipe().is_none() {
            self.world.looking = None;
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
        for effect in effects {
            match effect {
                Effect::Network(command) => self.network_command(command),
                Effect::Bluetooth(command) => self.bluetooth_command(command),
                _ => {}
            }
        }
        if let Some(question) = self.world.question.take() {
            self.handle(match question {
                Question::TimeZones => Input::TimeZones(TimeZones::clone(&self.zones)),
                Question::Clock => Input::Clock {
                    date: DATE,
                    time: TIME,
                },
                Question::TimeZone(id) => Input::ClockAnswered {
                    command: ClockCommand::SetTimeZone(id),
                    taken: true,
                },
            });
        }
    }

    /// BlueZ carries `command` out. A pairing asks at once for a code, if it
    /// needs one, and goes on until a symbol ends it.
    fn bluetooth_command(&mut self, command: bluetooth::Command) {
        let Some(radio) = &mut self.world.bluetooth else {
            return;
        };
        match command {
            // One already paired is found too: it may have lost its pairing.
            bluetooth::Command::StartSearch => {
                let found = bluetooth::Event::Found(devices().into());
                self.handle(Input::Bluetooth(found));
            }
            bluetooth::Command::Pair(id) => {
                let Some(device) = devices().into_iter().find(|device| device.id == id) else {
                    return;
                };
                radio.pairing = Some(id.clone());
                self.handle(Input::Bluetooth(bluetooth::Event::PairingStarted(id)));
                let code = bluetooth::Code::new("123456");
                if device.kind == Kind::Keyboard {
                    let event = bluetooth::Event::ShowCode { device, code };
                    self.handle(Input::Bluetooth(event));
                } else if device == display_gamepad() {
                    let event = bluetooth::Event::Confirm { device, code };
                    self.handle(Input::Bluetooth(event));
                }
            }
            bluetooth::Command::CancelPairing(_) => {
                self.pairing_ends(Err(bluetooth::Failure::Cancelled));
            }
            bluetooth::Command::Forget(id) => {
                radio.paired.retain(|paired| *paired != id);
                self.report_paired();
            }
            _ => {}
        }
    }

    fn report_paired(&mut self) {
        let Some(radio) = &self.world.bluetooth else {
            return;
        };
        let known = devices()
            .into_iter()
            .chain([paired_gamepad(), paired_headphones()]);
        let paired = known
            .filter(|device| radio.adapter && radio.paired.contains(&device.id))
            .map(|device| bluetooth::Device {
                trusted: true,
                ..device
            });
        self.handle(Input::Bluetooth(bluetooth::Event::Paired(paired.collect())));
    }

    /// Whether there was a pairing under way.
    fn pairing_ends(&mut self, result: Result<(), bluetooth::Failure>) -> bool {
        let radio = self.world.bluetooth.as_mut();
        let Some(device) = radio.and_then(|radio| radio.pairing.take()) else {
            return false;
        };
        if result.is_ok() {
            if let Some(radio) = &mut self.world.bluetooth {
                radio.paired.insert(device.clone());
            }
            self.report_paired();
        }
        let ended = bluetooth::Event::PairingEnded { device, result };
        self.handle(Input::Bluetooth(ended));
        true
    }

    /// NetworkManager carries `command` out: a join and a search by name go on
    /// until a symbol ends them.
    fn network_command(&mut self, command: wireless::Command) {
        let Some(wireless::State {
            wifi: Some(wifi),
            wired: Some(wired),
        }) = &mut self.world.network
        else {
            return;
        };
        match command {
            wireless::Command::SetWifi(on) => {
                wifi.enabled = on;
                wifi.connection = None;
            }
            wireless::Command::SetWired(on) => wired.enabled = on,
            wireless::Command::Find(ssid) => {
                self.world.finding = Some(ssid);
                return;
            }
            wireless::Command::Join { network, .. } => {
                wifi.failure = None;
                wifi.connection = Some(Connecting {
                    network,
                    link: Link::Connecting,
                });
            }
            wireless::Command::CancelJoin => {
                self.world.finding = None;
                wifi.connection = None;
            }
            wireless::Command::Disconnect => wifi.connection = None,
            wireless::Command::Forget(forgotten) => {
                wifi.connection.take_if(|it| it.network == forgotten);
                for network in &mut wifi.networks {
                    network.known &= network.id != forgotten;
                }
            }
            wireless::Command::Scan(_) => return,
        }
        self.report_networks();
    }

    fn report_networks(&mut self) {
        let state = self.world.network.clone();
        let looked = std::mem::take(&mut self.world.looks_online);
        self.handle(Input::Network(wireless::Event::State(state)));
        self.world.looks_online |= looked && self.shell.connected();
    }

    /// The network being joined.
    fn joining(&self) -> Option<NetworkId> {
        let connection = self
            .world
            .network
            .as_ref()?
            .wifi
            .as_ref()?
            .connection
            .as_ref()?;
        (connection.link == Link::Connecting).then(|| connection.network.clone())
    }

    /// The search by name or the join ends as `symbol` says.
    fn join_ends(&mut self, symbol: Symbol) -> Option<Happening> {
        if let Some(ssid) = self.world.finding.clone() {
            let network = match symbol {
                Symbol::Joined => Some(NetworkId {
                    ssid: ssid.clone(),
                    security: Security::Passphrase,
                }),
                Symbol::JoinFailed => None,
                _ => return None,
            };
            self.world.finding = None;
            let found = network.is_some();
            self.handle(Input::Network(wireless::Event::Found { ssid, network }));
            self.end_spinner();
            return Some(Happening::Event(if found {
                &["password-needed"]
            } else {
                &["join-failed"]
            }));
        }
        let id = self.joining()?;
        let wifi = self.world.network.as_mut()?.wifi.as_mut()?;
        let failed = |reason| {
            Some(JoinFailure {
                network: id.clone(),
                reason,
            })
        };
        wifi.connection = None;
        let event: &[&str] = match symbol {
            Symbol::WrongPassword if id.security == Security::Passphrase => {
                wifi.failure = failed(wireless::Failure::WrongPassphrase);
                &["wrong-password"]
            }
            Symbol::JoinFailed => {
                wifi.failure = failed(wireless::Failure::Other);
                &["join-failed"]
            }
            Symbol::Joined => {
                wifi.connection = Some(Connecting {
                    network: id.clone(),
                    link: Link::Connected,
                });
                match wifi.networks.iter_mut().find(|network| network.id == id) {
                    Some(network) => network.known = true,
                    None => wifi.networks.push(Network {
                        id,
                        signal: Some(Signal::Good),
                        known: true,
                    }),
                }
                &["network-joined"]
            }
            _ => return None,
        };
        self.report_networks();
        self.end_spinner();
        Some(Happening::Event(event))
    }

    /// The spinner of a join has shown for as long as it must.
    fn end_spinner(&mut self) {
        self.now += SPINNER_MINIMUM_MS;
        self.handle(Input::Tick);
    }

    /// A of the controller `id`: the compositor tells first which one acts.
    fn accept_of(&mut self, id: u32) {
        self.handle(Input::Controller(ControllerEvent::Active { id }));
        self.handle(Input::PressedOn {
            controller: id,
            action: Action::Accept,
        });
        self.handle(Input::Released(Action::Accept));
    }

    /// Whether a gamepad is being paired.
    fn pairing(&self) -> bool {
        matches!(self.shell.no_controller(), Some(Prompt::Connecting(_)))
    }

    /// A controller connects, over Bluetooth at `address` or by cable.
    fn connect_controller(&mut self, id: u32, address: Option<String>) {
        self.world.controller = Some(Some(id));
        for event in connected(id, address) {
            self.handle(Input::Controller(event));
        }
    }

    /// The last row the walk goes to in a list of time zones.
    fn at_last_zone(&self) -> bool {
        self.shell
            .zone_lists()
            .is_some_and(|lists| lists.city().unwrap_or(lists.region()) + 1 >= ZONE_ROWS)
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

    /// What the library answers about the versions of a Windows game.
    fn version_answer(&mut self, command: VersionCommand) -> Option<Report> {
        let added = self.world.added.as_mut()?;
        Some(match command {
            VersionCommand::Read(id) => {
                let additions = match added.get(&id) {
                    None => Additions::default(),
                    Some(&has_previous) => Additions {
                        version: None,
                        added: vec![Addition {
                            name: "Update".into(),
                            version: None,
                            added: SystemTime::UNIX_EPOCH,
                        }],
                        previous: has_previous.then_some(PreviousVersion {
                            version: None,
                            size: 1,
                        }),
                    },
                };
                Report::Additions {
                    id,
                    additions: Some(additions),
                }
            }
            VersionCommand::GoBack(id) => {
                added.remove(&id);
                let game = self.shell.library.position(&id);
                let game = game.and_then(|game| self.shell.library.get(game));
                Report::WentBack {
                    id,
                    game: game.cloned(),
                }
            }
            VersionCommand::DeletePrevious(id) => {
                if let Some(has_previous) = added.get_mut(&id) {
                    *has_previous = false;
                }
                Report::PreviousDeleted { id, deleted: true }
            }
        })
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

    /// The library and udisks2 do what `command` asks, and report it.
    fn storage_command(&mut self, command: StorageCommand) {
        if let StorageCommand::DeleteSave { profile, game } = &command {
            self.world.saves.retain(|save| *save != (*profile, *game));
        }
        let Some(places) = &mut self.world.places else {
            return self.report_usage();
        };
        let reached = |places: &mut Places, id, reached| {
            let mut known = places.known.iter_mut();
            if let Some(drive) = known.find(|drive| drive.0 == id) {
                drive.1 = reached;
            }
        };
        let report = match command {
            StorageCommand::Measure | StorageCommand::DeleteSave { .. } => {
                return self.report_usage();
            }
            StorageCommand::Prepare(Disk { name, .. }) => {
                let disk = places.disks.iter().copied().find(|disk| *disk == name);
                let prepared = disk.map(|disk| WalkedPartition {
                    id: PREPARED_DRIVE,
                    disk,
                    mounted: true,
                });
                places.found.retain(|partition| partition.disk != name);
                places.found.extend(prepared);
                self.report_places();
                Some(DriveReport::Prepared)
            }
            StorageCommand::Add { id, .. } => {
                places.known.push((id, false));
                None
            }
            StorageCommand::Connect { id, .. } => {
                reached(places, id, true);
                let games = (0..self.shell.library.len())
                    .filter_map(|game| self.shell.library.get(game))
                    .filter(|game| game.place == GamesPlace::Drive(id))
                    .map(|game| hearth_library::Game {
                        files: Some(GameFiles {
                            content: PathBuf::new(),
                            content_dir: None,
                        }),
                        ..game.clone()
                    })
                    .collect();
                Some(DriveReport::Connected { id, games })
            }
            StorageCommand::Disconnect(id) => {
                reached(places, id, false);
                None
            }
            StorageCommand::Eject { id, .. } => {
                reached(places, id, false);
                for partition in &mut places.found {
                    partition.mounted &= partition.id != id;
                }
                self.report_places();
                Some(DriveReport::Ejected)
            }
            StorageCommand::Forget(id) => {
                places.known.retain(|drive| drive.0 != id);
                None
            }
        };
        self.report_known();
        if let Some(report) = report {
            self.handle(Input::Storage(StorageReport::Drive(report)));
        }
    }

    fn report_usage(&mut self) {
        let usage = self.usage();
        self.handle(Input::Storage(StorageReport::Measured(Some(usage))));
    }

    /// The library tells which drives for games it knows.
    fn report_known(&mut self) {
        let known = self.world.places.iter().flat_map(|places| &places.known);
        let known = known.map(|&(id, connected)| GamesDrive {
            id,
            model: String::new(),
            size: 0,
            connected,
        });
        let known = DriveReport::Known(known.collect());
        self.handle(Input::Storage(StorageReport::Drive(known)));
    }

    /// udisks2 tells which it finds.
    fn report_places(&mut self) {
        let Some(places) = &self.world.places else {
            return;
        };
        let partition = |partition: &WalkedPartition| GamesPartition {
            id: partition.id,
            at: partition.mounted.then(PathBuf::new),
            is_damaged: false,
            disk: partition.disk.into(),
            is_removable: true,
        };
        let disk = |name: &&str| Disk {
            name: (*name).into(),
            model: None,
            size: 0,
            drive: (*name).into(),
        };
        let found = GamesDrives {
            partitions: places.found.iter().map(partition).collect(),
            disks: places.disks.iter().map(disk).collect(),
        };
        self.handle(Input::GamesDrives(found));
    }

    /// The drive for games goes or comes back.
    fn games_drive(&mut self) -> Option<Happening> {
        let failed = self.game_end("game-failed");
        let places = self.world.places.as_mut()?;
        let gone = places.disks.contains(&DRIVE_DISK);
        if gone {
            places.disks.retain(|disk| *disk != DRIVE_DISK);
            places
                .found
                .retain(|partition| partition.disk != DRIVE_DISK);
        } else {
            places.disks.insert(0, DRIVE_DISK);
            places.found.push(WalkedPartition {
                id: KNOWN_DRIVE,
                disk: DRIVE_DISK,
                mounted: true,
            });
        }
        let connected = places.known.contains(&(KNOWN_DRIVE, true));
        let on_drive = |program: Program| {
            let game = program.game().and_then(|game| self.shell.library.get(game));
            game.is_some_and(|game| game.place == GamesPlace::Drive(KNOWN_DRIVE))
        };
        let mut happening = Happening::Unseen;
        if let Some(unit) = &mut self.world.unit
            && gone
            && connected
            && on_drive(unit.program)
        {
            if !unit.closing() {
                happening = failed;
            }
            unit.failed |= !unit.stop_requested;
        }
        self.report_places();
        Some(happening)
    }

    /// The first scan under way ends as `scanned`.
    fn scan_ends(&mut self, scanned: Scanned) -> Option<Happening> {
        let drives = self.world.drives.as_mut()?;
        let drive = drives.iter_mut().find(|drive| drive.scanned.is_none())?;
        drive.scanned = Some(scanned);
        drive.before = None;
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
            updated: Vec::new(),
            already_on_console: 0,
            not_imported: Vec::new(),
        })));
    }

    /// The update ends as `report`.
    fn update_ends(&mut self, report: updates::Report) {
        self.world.updating = None;
        self.world.update_ready = matches!(report, updates::Report::Ready { .. });
        self.handle(Input::Update(report));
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
                let game = session.program.game()?;
                Some((library.get(game)?.id, library.play(game)))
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
        if let Some(Program::Installer(_)) = self.world.open() {
            let Some(unit) = self.world.unit.as_mut().filter(|unit| unit.shows()) else {
                return Happening::Unseen;
            };
            unit.launched = true;
            let comes_back = std::mem::take(&mut self.world.installer_comes_back);
            return if comes_back || self.shows_transfers() {
                Happening::Event(&["installer-shown"])
            } else {
                Happening::Unseen
            };
        }
        if self.launching() && self.world.open().is_some() {
            if let Some(unit) = &mut self.world.unit {
                unit.launched = true;
            }
            Happening::Event(&["game-mapped"])
        } else {
            Happening::Unseen
        }
    }

    /// Whether the list of transfers is the screen, under quick access or not, with no
    /// dialog of its own.
    fn shows_transfers(&self) -> bool {
        let over = self
            .stack
            .iter()
            .skip_while(|entry| entry.node != TRANSFERS);
        let mut over = over.map(|entry| entry.node.as_str()).peekable();
        over.peek().is_some()
            && over.all(|node| {
                ![REMOVE_TRANSFER, OPEN_INSTALLER, CONFIRM_CLOSE].contains(&node)
                    && !node.starts_with("Import: ")
            })
    }

    fn launching(&self) -> bool {
        self.on_stack(LAUNCHING) || self.on_stack(LAUNCHING_SPINNER)
    }

    /// Whether the program is in front, or will be once the console wakes.
    fn plays(&self) -> bool {
        let shown =
            |happening: &Happening| matches!(happening, Happening::Event(["installer-shown"]));
        let hidden = |unit: &Unit| unit.is_installer() && unit.toplevel == Toplevel::Gone;
        (self.on_stack("Playing") || self.asleep.iter().any(shown))
            && !self.world.unit.as_ref().is_some_and(hidden)
    }

    /// What the end of the game is to the graph, `in_front` being its event
    /// in the foreground.
    fn game_end(&self, in_front: &'static str) -> Happening {
        if self.launching() {
            Happening::GameEnd("game-failed")
        } else if self.plays() {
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
        let ordering = self.on_stack(PLAYER_ORDER);
        let mut happening = self.take(symbol)?;
        if ordering
            && matches!(symbol, Symbol::A | Symbol::OtherA)
            && self.shell.settings_screen().place() != Place::PlayerOrder
        {
            happening = Happening::Event(&["all-assigned"]);
        }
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
        // Nothing presses a button.
        if self.world.controller == Some(None) && symbol.is_button() {
            return None;
        }
        let in_first_boot = self.shell.first_boot().is_some();
        let in_setup = in_first_boot || self.shell.installer().is_some();
        let idle = !asleep && self.shell.idle.is_idle();
        // The keys of text entry have tests of their own.
        let typing = self.shell.is_typing();
        self.world.installer_comes_back &= !symbol.is_button() || asleep || idle;
        match symbol {
            Symbol::A | Symbol::Move(_) if typing || node == PROGRAM_KEYBOARD => return None,
            Symbol::Field if !self.world.programs || !self.shell.program_has_focus() => {
                return None;
            }
            Symbol::Field => {
                self.world.field = !self.world.field;
                self.handle(Input::ProgramField(self.world.field));
                return Some(Happening::Event(if self.world.field {
                    &["field-enabled"]
                } else {
                    &["field-disabled"]
                }));
            }
            Symbol::Text if asleep || idle || !typing => return None,
            Symbol::Text => {
                for character in "password".chars() {
                    self.handle(Input::Typing(text_entry::Input::Typed(character)));
                }
                self.handle(Input::Typing(text_entry::Input::Done));
                return Some(Happening::Event(&["text-entered"]));
            }
            Symbol::Joined | Symbol::WrongPassword | Symbol::JoinFailed if asleep => return None,
            Symbol::Joined | Symbol::WrongPassword | Symbol::JoinFailed => {
                return self.join_ends(symbol);
            }
            Symbol::RadioSwitch | Symbol::Paired | Symbol::Adapter | Symbol::NetworkTime
                if asleep =>
            {
                return None;
            }
            Symbol::NetworkTime => {
                let set = self.world.network_time.as_mut()?;
                *set = !*set;
                let set = *set;
                let editing = self.shell.editor().is_some();
                self.handle(Input::NetworkTime(set));
                return Some(if set && editing {
                    Happening::Event(&["network-time-set"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::Paired => {
                return self
                    .pairing_ends(Ok(()))
                    .then_some(Happening::Event(&["paired"]));
            }
            Symbol::PairFailed if self.world.bluetooth.is_some() => {
                return (!asleep && self.pairing_ends(Err(bluetooth::Failure::Refused)))
                    .then_some(Happening::Event(&["pair-failed"]));
            }
            Symbol::Adapter => {
                let radio = self.world.bluetooth.as_mut()?;
                radio.adapter = !radio.adapter;
                let adapter = if radio.adapter {
                    Adapter::On
                } else {
                    Adapter::Absent
                };
                self.pairing_ends(Err(bluetooth::Failure::Unavailable));
                self.handle(Input::Bluetooth(bluetooth::Event::Adapter(adapter)));
                self.report_paired();
                return Some(Happening::OpenersGone(&OPENED_BY_DEVICES));
            }
            Symbol::RadioSwitch => {
                let wifi = self.world.network.as_mut()?.wifi.as_mut()?;
                wifi.hardware_blocked = !wifi.hardware_blocked;
                wifi.connection = None;
                self.world.finding = None;
                let offers = self.offered() == Some(Origin::Online);
                self.report_networks();
                return Some(if offers && !self.shell.connected() {
                    Happening::Event(&["network-lost"])
                } else {
                    Happening::OpenersGone(&OPENED_BY_NETWORKS)
                });
            }
            Symbol::Move(Direction::Down) if self.at_last_zone() => return None,
            // Too many states for the walk over the networks: two others switch it.
            Symbol::A
                if self.world.network.is_some()
                    && self.world.bluetooth.is_none()
                    && self.shell.settings_screen().place() == Place::Rows
                    && self.shell.settings_row() == Some(SettingsRow::AirplaneMode) =>
            {
                return None;
            }
            // What the console finds by itself shows in a notice, which the graph
            // does not follow.
            Symbol::A
                if node == SETTINGS
                    && self.shell.settings_screen().place() == Place::Rows
                    && self.shell.settings_row() == Some(SettingsRow::LookForUpdates) =>
            {
                return None;
            }
            Symbol::OtherA if node == PLAYER_ORDER && self.world.players == Some(true) => {
                self.accept_of(CONTROLLERS[1]);
            }
            Symbol::OtherA if node != FIRST_BOOT_CONTROLLER => return None,
            Symbol::OtherA => self.accept_of(CONTROLLERS[1]),
            Symbol::A if in_first_boot || self.world.players.is_some() => {
                self.accept_of(CONTROLLERS[0]);
            }
            Symbol::Move(Direction::Down) if on_recent_row && !self.world.system_row => {
                return None;
            }
            Symbol::Move(Direction::Up) if on_recent_row && !self.world.profile_button => {
                return None;
            }
            Symbol::Move(Direction::Right) if on_last_picture => return None,
            Symbol::A => self.press(Action::Accept),
            Symbol::B => self.press(Action::Back),
            Symbol::Home => self.press(Action::Guide),
            Symbol::Options if node == TEXT_ENTRY => {
                self.press(Action::Option);
                if self.shell.text_entry().is_none() {
                    return Some(Happening::Event(&["text-entered"]));
                }
            }
            Symbol::Hold => {
                self.handle(Input::Pressed(Action::Guide));
                self.now += HOME_HOLD_MS;
                self.handle(Input::Released(Action::Guide));
            }
            Symbol::Quick => self.press(Action::Quick),
            Symbol::Options if !self.world.options => return None,
            Symbol::Options => self.press(Action::Option),
            Symbol::Y if BUTTON_GAPS.contains(&(node, "Y")) => return None,
            Symbol::Y => self.press(Action::Action),
            Symbol::L1 if BUTTON_GAPS.contains(&(node, "L1")) => return None,
            Symbol::L1 => self.press(Action::L1),
            Symbol::R1 if BUTTON_GAPS.contains(&(node, "R1")) => return None,
            Symbol::R1 => self.press(Action::R1),
            Symbol::Move(direction) => self.press(match direction {
                Direction::Up => Action::Up,
                Direction::Down => Action::Down,
                Direction::Left => Action::Left,
                Direction::Right => Action::Right,
            }),
            Symbol::Tick => {
                let mut now = self.shell.next_deadline_ms()?;
                // The seconds of the critical battery dialog lead nowhere
                // before the last.
                while self.due(now).is_none()
                    && let Some(dialog) = self.shell.critical_dialog
                    && dialog.next_second_ms(self.now) == Some(now)
                {
                    self.now = now;
                    self.handle(Input::Tick);
                    now = self.shell.next_deadline_ms()?;
                }
                self.now = self.now.max(now);
                let due = self.due(self.now);
                let no_controller = self.shell.no_controller().is_some();
                let asked_before = self.world.request.is_some();
                self.handle(Input::Tick);
                let asked = !asked_before && self.world.request.is_some();
                if !self.shell.request_pending() {
                    self.world.request = None;
                }
                return Some(if !no_controller && self.shell.no_controller().is_some() {
                    Happening::Event(&["no-controller"])
                } else if !asleep && !idle && self.shell.idle.is_idle() {
                    Happening::Event(&["idle"])
                } else if due.is_none()
                    && asked
                    && (self.world.request.is_none() || self.on_stack(POWER_MENU))
                {
                    Happening::Event(&["sleep-timer"])
                } else if let Some(event) = due {
                    Happening::Event(event)
                } else {
                    Happening::Unseen
                });
            }
            Symbol::PowerKeyHeld if !self.world.power_key_held => return None,
            Symbol::PowerKey | Symbol::PowerKeyHeld => {
                self.handle(Input::PowerKey { pressed: true });
                let held = symbol == Symbol::PowerKeyHeld;
                if held {
                    self.now += POWER_HOLD_MS;
                }
                self.handle(Input::PowerKey { pressed: false });
                // While a choice waits for the answer, the key asks nothing.
                if self.shell.request_pending() {
                    return Some(Happening::Unseen);
                }
                self.world.request = None;
                // Any input only wakes the console, and none acts once it
                // shuts down.
                return Some(if asleep || self.shell.screen == Screen::ShuttingDown {
                    Happening::Unseen
                } else if held {
                    Happening::Event(&["power-key-held"])
                } else {
                    Happening::Event(&["power-key-short"])
                });
            }
            Symbol::Sleep => {
                // logind does one at a time. The graph has no sleep in the first
                // boot and the installer, nor during a write, which only the lid can start then.
                if in_setup
                    || asleep
                    || self.shell.screen == Screen::ShuttingDown
                    || self.world.copying.is_some()
                    || self.world.updating.is_some()
                    || self.shell.transfers().blocks_power()
                {
                    return None;
                }
                self.world.request = None;
                self.handle(Input::GoingToSleep);
                return Some(Happening::Event(&["prepare-for-sleep"]));
            }
            Symbol::Refused => {
                let request = self.world.request.take()?;
                self.handle(match request {
                    Asked::Power(request) => Input::RequestRefused(request),
                    Asked::Reset => Input::ResetRefused,
                });
                return Some(Happening::Event(&["request-refused"]));
            }
            Symbol::Shutdown => {
                if asleep || self.shell.screen == Screen::ShuttingDown {
                    return None;
                }
                self.world.request = None;
                self.handle(Input::ShuttingDown);
                self.handle(Input::SceneShown);
                return Some(Happening::Event(&["prepare-for-shutdown"]));
            }
            Symbol::ShutdownCancelled => {
                // In the first boot and the installer, the graph names no target:
                // the step that showed is not on its stack any more. Without a controller, two
                // events happen at once: the no-controller state opens too.
                if in_setup
                    || self.shell.screen != Screen::ShuttingDown
                    || self.world.controller == Some(None)
                {
                    return None;
                }
                self.handle(Input::ShutdownCancelled);
                self.asks_again();
                return Some(Happening::Event(&["shutdown-cancelled"]));
            }
            Symbol::Display => {
                let connected = self.world.external?;
                self.external_display(!connected);
                return Some(Happening::Unseen);
            }
            // What the drives do while no screen shows is not walked.
            Symbol::GamesDrive
            | Symbol::Plug
            | Symbol::Unplug
            | Symbol::Scanned(_)
            | Symbol::CopyDone
            | Symbol::StorageFull
            | Symbol::UpdateReady
            | Symbol::UpdateStopped
            | Symbol::Cable
            | Symbol::OnlineAnswer
            | Symbol::Installed
            | Symbol::InstallFailed
                if asleep || self.shell.screen == Screen::ShuttingDown =>
            {
                return None;
            }
            Symbol::Plug => {
                let returned = self.on_stack(IMPORT_DRIVE_REMOVED);
                let downloads = self.offered() == Some(Origin::Online);
                let most = if self.world.installers { 1 } else { DRIVES };
                let drives = self.world.drives.as_mut()?;
                if drives.len() == most {
                    return None;
                }
                let first = drives.is_empty();
                self.connections += 1;
                drives.push(WalkedDrive {
                    id: DriveId(self.connections),
                    scanned: None,
                    before: None,
                    returned,
                });
                self.report_drives();
                return Some(if first && self.on_stack("Import: No drive") {
                    Happening::Event(&["drive-present"])
                } else if self.world.updates && self.on_stack(UPDATE_NONE) || downloads {
                    Happening::Event(&["update-found"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::Unplug => {
                let gone = self.first_drive()?;
                let read = self.read_drive() == Some(gone);
                let installs = matches!(self.world.open(), Some(Program::Installer(_)));
                let drives = self.world.drives.as_mut()?;
                drives.remove(0);
                if read {
                    for drive in drives {
                        drive.returned = false;
                    }
                }
                self.report_drives();
                // The graph has nothing that reads a drive in the first boot.
                if in_first_boot {
                    return Some(Happening::Unseen);
                }
                let copied = self.world.copying == Some(gone);
                if copied {
                    self.copy_ends(ImportEnd::Interrupted(Interruption::DriveRemoved));
                }
                if self.world.updating == Some(Origin::Drive(gone)) {
                    self.update_ends(updates::Report::Stopped(Failure::NotWritten));
                }
                return Some(if installs && self.plays() {
                    self.game_end("game-failed")
                } else if copied && !self.on_stack(IMPORT_COPY) {
                    Happening::Event(&["copy-drive-removed"])
                } else {
                    Happening::Event(&["drive-removed"])
                });
            }
            Symbol::Scanned(_) if self.world.updates => return None,
            Symbol::Scanned(scanned) => return self.scan_ends(scanned),
            Symbol::UpdateReady => {
                self.world.updating?;
                self.update_ends(updates::Report::Ready {
                    version: UPDATE.into(),
                });
                return Some(Happening::Event(&["update-ready"]));
            }
            Symbol::UpdateStopped => {
                self.world.updating?;
                self.update_ends(updates::Report::Stopped(Failure::Damaged));
                return Some(Happening::Event(&["update-stopped"]));
            }
            Symbol::Cable if !self.world.updates => return None,
            Symbol::Cable => {
                let wired = self.world.network.as_mut()?.wired.as_mut()?;
                let connects = wired.link != WiredLink::Connected;
                wired.link = if connects {
                    WiredLink::Connected
                } else {
                    WiredLink::Unplugged
                };
                let offers = self.offered() == Some(Origin::Online);
                self.report_networks();
                return Some(if offers && !connects {
                    Happening::Event(&["network-lost"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::OnlineAnswer => {
                if !std::mem::take(&mut self.world.looks_online) {
                    return None;
                }
                let newer = updates::Online::Newer(UPDATE.into());
                self.handle(Input::Update(updates::Report::Online(newer)));
                self.end_spinner();
                return Some(if self.on_stack(UPDATE_NONE) {
                    Happening::Event(&["update-found"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::TransferNeeds | Symbol::TransferFailed | Symbol::TransferDone
                if self.world.installers =>
            {
                // What the library makes of an installer that ended.
                let entry = self.shell.transfers().entries().first()?;
                let (id, phase) = (entry.transfer.id, entry.phase);
                if self.world.unit.is_some() {
                    return None;
                }
                let event = match (symbol, phase) {
                    (Symbol::TransferNeeds, Phase::Open) => Event::Stopped(TransferStopped::Closed),
                    (Symbol::TransferFailed, Phase::Open | Phase::Installing) => {
                        Event::Stopped(TransferStopped::Failed(TransferFailure::NotInstalled))
                    }
                    (Symbol::TransferDone, Phase::Installing) => Event::Done,
                    _ => return None,
                };
                let run = self.shell.transfer_run(id)?;
                self.handle(Input::Transfer(id, run, event));
                return Some(Happening::Unseen);
            }
            Symbol::Received
            | Symbol::Installing
            | Symbol::TransferNeeds
            | Symbol::TransferFailed
            | Symbol::TransferDone => {
                let mut entries = self.shell.transfers().entries().iter();
                let entry = entries.find(|entry| entry.phase == Phase::Copying)?;
                let (id, to_write) = (entry.transfer.id, entry.transfer.progress.to_write);
                let event = match symbol {
                    Symbol::Received => Event::Step(TransferStep::Progress(TransferProgress {
                        received: 1,
                        to_write,
                    })),
                    Symbol::Installing => Event::Step(TransferStep::Installing),
                    Symbol::TransferNeeds => {
                        Event::Stopped(TransferStopped::Needs(Need::OtherFiles))
                    }
                    Symbol::TransferFailed => {
                        Event::Stopped(TransferStopped::Failed(TransferFailure::DamagedFile))
                    }
                    _ => Event::Done,
                };
                let run = self.shell.transfer_run(id)?;
                self.handle(Input::Transfer(id, run, event));
                return Some(Happening::Unseen);
            }
            Symbol::Looked => {
                let find = self.world.looking.take()?;
                let prospect = Prospect {
                    known: (find.position == 1).then(|| KnownProgram {
                        kind: hearth_recipe::Kind::App,
                        revision: 1,
                        installed: true,
                        files: BTreeMap::new(),
                    }),
                    ..Prospect::default()
                };
                let report = recipes::Report::Prospect(find, Some(prospect));
                self.handle(Input::Recipe(report));
                return Some(Happening::Unseen);
            }
            Symbol::ProgramAsked => {
                let find = self.world.asked.take()?;
                let listed = self.shell.transfers();
                let mut asked = self.asked.iter();
                let transfer = asked.find(|transfer| listed.get(transfer.id).is_none())?;
                let recipe = &find.recipe()?.recipe;
                let transfer = Transfer {
                    subject: format!(
                        r#"{{"id":"{}","revision":{},"files":{{}},"replaces":null}}"#,
                        recipe.id, recipe.revision
                    ),
                    ..transfer.clone()
                };
                let opened = self.shell.import().recipe().is_some();
                self.handle(Input::TransferAdded(transfer));
                return Some(if opened && self.shell.import().recipe().is_none() {
                    Happening::Event(&["program-asked"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::Installed | Symbol::InstallFailed => {
                if !self.shell.installing() {
                    return None;
                }
                let (report, event) = if symbol == Symbol::Installed {
                    (installation::Report::Installed, &["install-done"])
                } else {
                    (installation::Report::Failed, &["install-failed"])
                };
                self.handle(Input::Installation(report));
                return Some(Happening::Event(event));
            }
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
            Symbol::ControllerGone => {
                let id = self.world.controller?.take()?;
                self.world.controller = Some(None);
                self.handle(Input::Controller(ControllerEvent::Removed { id }));
                self.handle(Input::Controller(ControllerEvent::Done));
                return Some(if self.shell.awaits_controller() {
                    Happening::Event(&["no-controller"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::ControllerBack => {
                if self.world.controller?.is_some() {
                    return None;
                }
                let missed = self.on_stack(NO_CONTROLLER) || idle;
                self.connect_controller(CONTROLLERS[0], None);
                self.handle(Input::Bluetooth(bluetooth::Event::Paired(Vec::new())));
                return Some(if missed {
                    Happening::Event(&["controller-connected"])
                } else {
                    Happening::Unseen
                });
            }
            Symbol::SecondPlayer => {
                let in_game = self.shell.game_in_front();
                let connected = self.world.players.as_mut()?;
                *connected = !*connected;
                self.world.lost = !*connected && in_game;
                let id = CONTROLLERS[1];
                if *connected {
                    let missed = self.on_stack(CONTROLLER_LOST);
                    for event in second_player() {
                        self.handle(Input::Controller(event));
                    }
                    return Some(if missed {
                        Happening::Event(&["controller-reconnected"])
                    } else if idle {
                        Happening::Event(&["controller-connected"])
                    } else {
                        Happening::Unseen
                    });
                }
                let focused = self.shell.focused_controller();
                let opened = focused.is_some_and(|controller| controller.id == id);
                self.handle(Input::Controller(ControllerEvent::Removed { id }));
                self.handle(Input::Controller(ControllerEvent::Done));
                if in_game {
                    // The dialog about it waits for the answer of logind.
                    return Some(if asleep || self.shell.request_pending() {
                        Happening::Unseen
                    } else {
                        Happening::Event(&["controller-lost"])
                    });
                }
                return Some(Happening::OpenersGone(if opened {
                    &OPENED_BY_SECOND_PLAYER
                } else {
                    &OPENED_BY_PLAYERS
                }));
            }
            Symbol::GamepadFound => {
                // Under the critical battery dialog, the pairing shows nothing
                // but in the layer.
                let shows = idle || self.on_stack(NO_CONTROLLER);
                if !self.shell.awaits_controller() || self.pairing() || !shows {
                    return None;
                }
                let gamepad = gamepad();
                // Only its first try lights the screen.
                if idle && !self.shell.no_controller.is_new(&gamepad.id) {
                    return None;
                }
                let id = gamepad.id.clone();
                self.handle(Input::Bluetooth(bluetooth::Event::Found(vec![gamepad])));
                self.handle(Input::Bluetooth(bluetooth::Event::PairingStarted(id)));
                return Some(Happening::Event(&["gamepad-found"]));
            }
            Symbol::GamepadAnswers | Symbol::PairFailed => {
                let answers = symbol == Symbol::GamepadAnswers;
                if !self.pairing() || idle && !answers {
                    return None;
                }
                let gamepad = gamepad();
                let ended = bluetooth::Event::PairingEnded {
                    device: gamepad.id.clone(),
                    result: answers.then_some(()).ok_or(bluetooth::Failure::Refused),
                };
                if !answers {
                    self.handle(Input::Bluetooth(ended));
                    return Some(Happening::Event(&["pair-failed"]));
                }
                let address = gamepad.address.clone();
                self.handle(Input::Bluetooth(bluetooth::Event::Paired(vec![gamepad])));
                self.handle(Input::Bluetooth(ended));
                self.connect_controller(CONTROLLERS[1], Some(address));
                self.accept_of(CONTROLLERS[1]);
                return Some(Happening::Event(&["gamepad-answers"]));
            }
            Symbol::Wake => {
                if !asleep {
                    return None;
                }
                self.handle(Input::Woke);
                self.asks_again();
                // The press that woke the console is past.
                self.now += WAKE_SWALLOW_MS;
                if self.world.lost {
                    self.now += GRACE_MS;
                    self.handle(Input::Tick);
                }
                // Where none goes, the wait for the controllers changes only
                // notices, which the walk does not follow.
                if self.world.controller.is_none() {
                    self.shell.no_controller.tick(self.now + GRACE_MS);
                }
                return Some(Happening::Event(&["wake"]));
            }
            Symbol::GamesDrive => return self.games_drive(),
            Symbol::Battery => {
                let critical = !self.world.battery_critical?;
                self.world.battery_critical = Some(critical);
                self.world.battery_answered = false;
                self.handle(Input::Battery(Some(battery(critical))));
                return Some(
                    if critical && !asleep && self.shell.screen != Screen::ShuttingDown {
                        Happening::Event(&["battery-critical"])
                    } else if self.on_stack(BATTERY_CRITICAL) {
                        Happening::Event(&["charger-connected"])
                    } else {
                        Happening::Unseen
                    },
                );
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

    /// The event that a deadline at `now_ms` is, if it is one.
    fn due(&self, now_ms: u64) -> Option<&'static [&'static str]> {
        let shell = &self.shell;
        if let Some(pending) = shell.pending {
            if pending.until_ms.is_some_and(|until| until <= now_ms) {
                return Some(&["request-refused"]);
            }
        } else if shell
            .critical_dialog
            .is_some_and(|dialog| dialog.due(now_ms).is_some())
        {
            return Some(&["countdown-end"]);
        }
        if shell
            .current_launch()
            .is_some_and(|launch| matches!(launch.spinner, Spinner::Waiting { at } if at <= now_ms))
        {
            return Some(&["one-second"]);
        }
        shell
            .session
            .as_ref()
            .is_some_and(|session| {
                matches!(session.stopping, Some(AfterStop::Start { by, .. }) if by <= now_ms)
            })
            .then_some(&["game-failed"])
    }

    /// A battery still critical opens its dialog again after what `Asleep` or
    /// `Shutting down` led to.
    fn asks_again(&mut self) {
        if self.world.battery_critical == Some(true) && !self.world.battery_answered {
            self.asleep.push(Happening::Event(&["battery-critical"]));
        }
    }

    /// As [`State::take`], for what happens to the game unit.
    fn feed_unit(&mut self, symbol: Symbol) -> Option<Happening> {
        let shutting_down = self.shell.screen == Screen::ShuttingDown;
        let failed = self.game_end("game-failed");
        let exited = self.game_end("game-exited");
        let in_front = self.plays();
        let hidden = if in_front {
            Happening::GameEnd("installer-hidden")
        } else {
            Happening::Unseen
        };
        let current = self.world.unit.as_mut()?;
        let unit = current.clone();
        // The game that starts once this one has ended fails if its drive went meanwhile.
        let next_away = matches!(
            self.shell.session.as_ref().and_then(|session| session.stopping),
            Some(AfterStop::Start { program: Program::Game(game), .. })
                if self.shell.missing_drive(game).is_some()
        );
        let ended = |happening| {
            if !unit.closing() {
                happening
            } else if next_away {
                Happening::Event(&["game-failed"])
            } else {
                Happening::Unseen
            }
        };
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
                self.world.field = false;
                self.handle(Input::AsksForKeyboard(self.world.programs));
                self.handle(Input::GameStarted {
                    instance: unit.name,
                });
                if self.world.discs {
                    self.handle(discs(0));
                }
                Some(launched)
            }
            Symbol::Mapped
                if unit.toplevel == Toplevel::Unmapped
                    || unit.is_installer() && unit.toplevel == Toplevel::Gone =>
            {
                current.toplevel = Toplevel::Mapped;
                let launched = self.launched();
                self.handle(Input::GameMapped(unit.name));
                Some(launched)
            }
            Symbol::StartFailed if !unit.started && unit.toplevel == Toplevel::Unmapped => {
                self.world.unit = None;
                self.handle(if unit.is_installer() {
                    Input::InstallerEnded
                } else {
                    Input::GameStartFailed(None)
                });
                Some(unless_closing(failed))
            }
            Symbol::Exited if unit.started => {
                let happening = ended(exited);
                let report = if unit.is_installer() {
                    Input::InstallerEnded
                } else {
                    Input::GameExited(Exit::Normal)
                };
                self.unit_ended(unit, report);
                Some(happening)
            }
            Symbol::ToplevelGone if unit.started && unit.toplevel == Toplevel::Mapped => {
                current.toplevel = Toplevel::Gone;
                // An installer goes on without a window.
                current.failed |= !unit.stop_requested && !unit.is_installer();
                let happening = unless_closing(if unit.is_installer() { hidden } else { failed });
                self.world.installer_comes_back |= unit.is_installer() && in_front;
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
                let happening = ended(failed);
                let report = if unit.is_installer() {
                    Input::InstallerEnded
                } else {
                    Input::GameLost
                };
                self.unit_ended(unit, report);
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

/// The console's battery, critical or on its charger.
fn battery(critical: bool) -> Battery {
    let (charge, warning) = if critical {
        (Charge::Discharging, Warning::Critical)
    } else {
        (Charge::Charging, Warning::None)
    };
    Battery {
        percent: 5,
        charge,
        warning,
    }
}

/// What the compositor says of the controller `id`, the first player, that
/// connects over Bluetooth at `address` or by cable.
fn connected(id: u32, address: Option<String>) -> impl Iterator<Item = ControllerEvent> {
    let connection = match address {
        Some(_) => Connection::Bluetooth,
        None => Connection::Usb,
    };
    [
        ControllerEvent::Connected { id },
        ControllerEvent::Connection { id, connection },
        ControllerEvent::Player { id, number: 1 },
    ]
    .into_iter()
    .chain(address.map(|address| ControllerEvent::Address { id, address }))
    .chain([ControllerEvent::Done])
}

/// The controller of the second player connects.
fn second_player() -> [ControllerEvent; 3] {
    let id = CONTROLLERS[1];
    [
        ControllerEvent::Connected { id },
        ControllerEvent::Player { id, number: 2 },
        ControllerEvent::Done,
    ]
}

/// The gamepad that the walk pairs.
fn gamepad() -> bluetooth::Device {
    bluetooth::Device {
        id: bluetooth::DeviceId("gamepad".into()),
        name: "Gamepad".into(),
        address: "00:00:00:00:00:01".into(),
        kind: bluetooth::Kind::Gamepad,
        connected: false,
        trusted: false,
    }
}

/// The gamepad paired from the start.
fn paired_gamepad() -> bluetooth::Device {
    bluetooth::Device {
        id: DeviceId("paired".into()),
        name: "Paired gamepad".into(),
        address: "00:00:00:00:00:02".into(),
        ..gamepad()
    }
}

/// The gamepad that shows a code.
fn display_gamepad() -> bluetooth::Device {
    bluetooth::Device {
        id: DeviceId("display".into()),
        name: "Gamepad with a display".into(),
        address: "00:00:00:00:00:03".into(),
        ..gamepad()
    }
}

fn headphones() -> bluetooth::Device {
    bluetooth::Device {
        id: DeviceId("headphones".into()),
        name: "Headphones".into(),
        address: "00:00:00:00:00:05".into(),
        kind: Kind::Audio,
        ..gamepad()
    }
}

/// The headphones paired from the start.
fn paired_headphones() -> bluetooth::Device {
    bluetooth::Device {
        id: DeviceId("paired headphones".into()),
        name: "Paired headphones".into(),
        address: "00:00:00:00:00:06".into(),
        ..headphones()
    }
}

/// The devices that the walk pairs from the page that pairs.
fn devices() -> [bluetooth::Device; 4] {
    let keyboard = bluetooth::Device {
        id: DeviceId("keyboard".into()),
        name: "Keyboard".into(),
        address: "00:00:00:00:00:04".into(),
        kind: Kind::Keyboard,
        ..gamepad()
    };
    [gamepad(), display_gamepad(), keyboard, headphones()]
}

/// The networks of the walk, Wi-Fi being on.
fn networks() -> Result<wireless::State, String> {
    let network = |name: &str, security, known| {
        Ok::<_, String>(Network {
            id: NetworkId {
                ssid: Ssid::new(name).map_err(|error| error.to_string())?,
                security,
            },
            signal: Some(Signal::Good),
            known,
        })
    };
    Ok(wireless::State {
        wifi: Some(Wifi {
            enabled: true,
            hardware_blocked: false,
            networks: vec![
                network("Known", Security::Passphrase, true)?,
                network("New", Security::Passphrase, false)?,
                network("Open", Security::Open, false)?,
                network("Company", Security::Enterprise, false)?,
            ],
            connection: None,
            failure: None,
        }),
        wired: Some(Wired {
            enabled: false,
            link: WiredLink::Unplugged,
        }),
    })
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

/// A shell from its start to its first screen: no button acts on the boot
/// scene, and the graph says what follows it.
fn boot(
    graph: &Graph,
    library: Library,
    profiles: Vec<Profile>,
    settings: Settings,
    first_step: Option<Step>,
    installs: bool,
) -> (Shell, Result<(), String>) {
    let mut shell = Shell::new(settings);
    let mut acted = Vec::new();
    for action in [Action::Accept, Action::Back, Action::Guide, Action::Quick] {
        for input in [Input::Pressed(action), Input::Released(action)] {
            acted.extend(shell.handle(0, input));
        }
    }
    let scene = view(&shell).node;
    if let Some(step) = first_step {
        shell.handle(0, Input::FirstBoot(step));
    }
    if installs {
        shell.handle(0, Input::Installer(installation::Found::Nothing));
    }
    shell.handle(0, opening_for(profiles, library));
    shell.handle(0, Input::ScreenReady);
    let first = view(&shell).node;
    let checked = graph.node(BOOT).and_then(|node| {
        if scene != BOOT || !acted.is_empty() {
            return Err(format!("presses lead to `{scene}` and cause {acted:?}"));
        }
        let (event, target) = match first_step {
            Some(_) if graph.node(first)?.phases == [FIRST_BOOT_PHASE] => (
                "event:first-boot-incomplete",
                "first-incomplete-step:First boot",
            ),
            _ if installs => ("event:removable-boot", first),
            _ => ("event:first-screen-ready", first),
        };
        let edge = node.actions.iter().find(|edge| edge.button == event);
        match edge {
            Some(edge) if edge.target.as_deref() == Some(target) => Ok(()),
            _ => Err(format!("`{first}` does not follow the boot scene")),
        }
    });
    (shell, checked)
}

/// Walks every state reachable as `plan` says; a drive with games holds
/// `found`.
fn walk(
    graph: &Graph,
    zones: &Arc<TimeZones>,
    plan: &Plan,
    found: &Arc<Found>,
) -> Result<Walk, String> {
    let mut settings = Settings::default();
    settings.preferences.sleep_after = SleepAfter::Never;
    settings.preferences.look_for_updates = false;
    (
        settings.preferences.screen_off,
        settings.preferences.sleep_after_on_tv,
    ) = plan.timers;
    let mut library = if plan.additions {
        library_for_windows(plan.games).map_err(|error| error.to_string())?
    } else if plan.options {
        library_with_buttons(plan.games).map_err(|error| error.to_string())?
    } else if plan.programs {
        library_of_apps(plan.games).map_err(|error| error.to_string())?
    } else {
        library(plan.games).map_err(|error| error.to_string())?
    };
    let places = if plan.games_drive {
        let last = library.get(plan.games - 1).cloned().ok_or("no game")?;
        library.update(&hearth_library::Game {
            place: GamesPlace::Drive(KNOWN_DRIVE),
            files: None,
            ..last
        });
        Some(Places {
            known: vec![(KNOWN_DRIVE, false)],
            found: vec![WalkedPartition {
                id: KNOWN_DRIVE,
                disk: DRIVE_DISK,
                mounted: true,
            }],
            disks: vec![DRIVE_DISK, "sdb"],
        })
    } else {
        None
    };
    let (mut shell, booted) = boot(
        graph,
        library,
        players(plan.profiles),
        settings,
        plan.first_boot,
        plan.installer.is_some(),
    );
    shell.handle(0, Input::LibraryColumns(COLUMNS));
    // Each tab of the pictures in one row.
    let pictures = COLLECTIONS.map(|collection| collection.pictures.len());
    shell.handle(0, Input::AvatarColumns(pictures.into_iter().sum()));
    shell.handle(0, Input::DefaultName("Profile %1".into()));
    shell.handle(0, Input::Foreground(None));
    shell.handle(0, Input::Recovered(None));
    shell.handle(0, Input::SleepAvailable(plan.can_sleep));
    shell.handle(0, Input::Volume(Some(VOLUME)));
    shell.handle(0, Input::TimeZone(TIME_ZONE.into()));
    if plan.beyond {
        shell.handle(0, Input::Beyond(vec![SystemId::Gba]));
    }
    if plan.displays {
        shell.handle(0, Input::Brightness(Some(BRIGHTNESS)));
        shell.handle(0, Input::Display(DisplayEvent::LidClosed(false)));
        shell.handle(0, Input::Display(DisplayEvent::Connected(PANEL.display())));
        shell.handle(0, Input::Display(PANEL.enabled_alone()));
    }
    // All the games of the drive do not fit, one less do.
    let games = found.contents.games.iter();
    let needed: u64 = games.map(Candidate::size).sum();
    let free = Report::FreeSpace(vec![(GamesPlace::Console, STORAGE_RESERVE + needed - 1)]);
    shell.handle(0, Input::Import(free));
    if plan.downloads {
        let kept = transfers::tests::asked(&[Carrier::Network; 2]);
        let kept = kept.map_err(|error| error.to_string())?;
        shell.handle(0, Input::Transfers(kept));
    }
    if plan.first_boot.is_some() {
        for id in CONTROLLERS {
            shell.handle(0, Input::Controller(ControllerEvent::Connected { id }));
            let player = ControllerEvent::Player { id, number: id };
            shell.handle(0, Input::Controller(player));
        }
        shell.handle(0, Input::Controller(ControllerEvent::Done));
    }
    if let Some(disks) = plan.installer {
        let disk = |index| Disk {
            name: format!("nvme{index}n1"),
            model: None,
            size: 512_000_000_000,
            drive: String::new(),
        };
        shell.handle(0, Input::Disks((0..disks).map(disk).collect()));
    }
    if plan.controllers || plan.players {
        for event in connected(CONTROLLERS[0], None) {
            shell.handle(0, Input::Controller(event));
        }
    } else {
        shell.handle(0, Input::Keyboard(KEYBOARD));
    }
    if plan.players {
        for event in second_player() {
            shell.handle(0, Input::Controller(event));
        }
    }
    let network = plan.networks.then(networks).transpose()?;
    let network = network.map(|state| wireless::State {
        wifi: state.wifi.filter(|_| !plan.updates),
        ..state
    });
    let saves = if plan.saves {
        let first = shell.library.rows().first();
        let installed = first.and_then(|&game| shell.library.get(game));
        let games = [
            Some(GameId::from_digest([0xff; 32])),
            installed.map(|game| game.id),
        ];
        let current = profile(0).id;
        games
            .into_iter()
            .flatten()
            .map(|game| (current, game))
            .collect()
    } else {
        Vec::new()
    };
    let asked = if plan.recipes {
        // One for each recipe, and one more to take the place of either.
        transfers::tests::asked(&[Carrier::Drive; 3]).map_err(|error| error.to_string())?
    } else {
        Vec::new()
    };
    if plan.installers {
        let installer = found.contents.games.first().ok_or("no installer")?;
        let kept = transfers::tests::asked(&[Carrier::Drive]);
        let kept = kept.map_err(|error| error.to_string())?;
        let waits = kept.into_iter().map(|transfer| Transfer {
            subject: installers::tests::subject(installer),
            hold: Some(Hold::Needs(Need::Answer)),
            ..transfer
        });
        shell.handle(0, Input::Transfers(waits.collect()));
    }
    if let Some(state) = &network {
        shell.handle(
            0,
            Input::Network(wireless::Event::State(Some(state.clone()))),
        );
    }
    if plan.network_time {
        let wired = wireless::State {
            wifi: None,
            wired: Some(Wired {
                enabled: true,
                link: WiredLink::Connected,
            }),
        };
        shell.handle(0, Input::Network(wireless::Event::State(Some(wired))));
    }
    if plan.bluetooth {
        shell.handle(0, Input::Battery(Some(battery(false))));
        shell.handle(0, Input::Bluetooth(bluetooth::Event::Adapter(Adapter::On)));
        let paired = [paired_gamepad(), paired_headphones()].map(|device| bluetooth::Device {
            trusted: true,
            ..device
        });
        shell.handle(0, Input::Bluetooth(bluetooth::Event::Paired(paired.into())));
    }
    // The first A is no longer swallowed, and no controller is waited for.
    let now = shell.accept_from_ms.unwrap_or_default() + GRACE_MS;
    shell.handle(now, Input::Tick);
    let first = view(&shell);
    let mut origin = State {
        stack: vec![Entry {
            focus: Focused::of(&first),
            ..Entry::new(first.node)
        }],
        world: World {
            added: plan
                .additions
                .then(|| shell.library.get(0).map(|game| (game.id, true)))
                .map(|updated| updated.into_iter().collect()),
            discs: plan.discs,
            programs: plan.programs,
            external: plan.displays.then_some(false),
            panel: plan.displays,
            can_sleep: plan.can_sleep,
            installer_comes_back: false,
            power_key_held: plan.power_key_held,
            system_row: plan.system_row,
            profile_button: plan.profile_button,
            drives: plan.drives.then(Vec::new),
            options: plan.options,
            battery_critical: plan.battery.then_some(false),
            updates: plan.updates,
            installers: plan.installers,
            looks_online: false,
            controller: plan.controllers.then_some(Some(CONTROLLERS[0])),
            players: plan.players.then_some(true),
            network,
            network_time: plan.network_time.then_some(false),
            bluetooth: plan.bluetooth.then(|| Radio {
                adapter: true,
                paired: BTreeSet::from([paired_gamepad().id, paired_headphones().id]),
                pairing: None,
            }),
            saves,
            places,
            ..World::default()
        },
        shell,
        zones: zones.clone(),
        now,
        sessions: 0,
        behind_home: false,
        asleep: Vec::new(),
        found: Arc::clone(found),
        asked: asked.into(),
        connections: 0,
        current: profile(0).id,
        histories: (0..plan.profiles)
            .map(|number| (profile(number).id, HashMap::new()))
            .collect(),
        profile_change: None,
    };
    if plan.games_drive {
        origin.report_known();
        origin.report_places();
    }
    let mut result = Walk {
        states: 0,
        nodes: HashSet::from([BOOT, first.node]),
        failures: Vec::new(),
    };
    if let Err(error) = booted {
        result.failures.push(format!("at boot: {error}"));
    }
    let checked = graph.node(first.node).and_then(|node| {
        origin.expect(graph, &first).check_elements(&first)?;
        check_fresh(&node.fresh, &first)
    });
    if let Err(error) = checked {
        result.failures.push(format!("at start: {error}"));
    }
    let mut trace: Trace = vec![None];
    let mut queue = VecDeque::new();
    // The number of inputs of each state at its last place in the queue.
    let mut queued = HashMap::new();
    for start in plan.starts {
        let mut state = origin.clone();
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
        if queued.insert(state.key(), 0).is_none() {
            queue.push_back((state, index, 0));
        }
    }
    // States leave the queue by their number of inputs other than moves,
    // the least first: a state is walked on as far as the depth allows.
    while let Some((state, index, inputs)) = queue.pop_front() {
        if queued
            .get(&state.key())
            .is_some_and(|&least| least < inputs)
        {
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
            let inputs = inputs + usize::from(!is_move);
            let key = next.key();
            if queued.get(&key).is_some_and(|&least| least <= inputs) {
                continue;
            }
            queued.insert(key, inputs);
            trace.push(Some((index, symbol)));
            let next = (next, trace.len() - 1, inputs);
            if is_move {
                queue.push_front(next);
            } else {
                queue.push_back(next);
            }
        }
    }
    Ok(result)
}

/// A root cleared under a menu that stays, with no game in front, has its
/// fresh focus from then on: what happens to the row before the menu closes
/// leaves it on the same element.
fn settle_root(graph: &Graph, shell: &Shell, stack: &mut [Entry]) -> Result<(), String> {
    if stack.iter().any(|entry| entry.node == graph.playing)
        || !stack.last().is_some_and(|top| graph.is_layer(&top.node))
    {
        return Ok(());
    }
    let Some(root) = stack.first_mut().filter(|root| root.cleared) else {
        return Ok(());
    };
    let (node, elements, focus) = home_elements(shell);
    let home = View {
        node,
        focus: elements.get(focus).cloned(),
        elements,
    };
    check_fresh(&graph.node(&root.node)?.fresh, &home)?;
    root.focus = Focused::of(&home);
    root.cleared = false;
    Ok(())
}

/// Whether a dialog that a drive for games may close is open.
fn asks_about_drives(shell: &Shell) -> bool {
    let home = match shell.screen {
        Screen::Home { dialog, .. }
        | Screen::QuickAccess {
            over: MenuOver::Home { dialog, .. },
            ..
        } => dialog.map(|dialog| dialog.confirm),
        _ => None,
    };
    matches!(
        shell.settings_dialog().or(home),
        Some(
            Confirm::RemoveGame { .. }
                | Confirm::Switch { .. }
                | Confirm::ForgetDrive { .. }
                | Confirm::PrepareDrive
        )
    ) || shell.who_plays().is_some()
}

/// The open game runs only while it is in front of an awake console that
/// something drives, with no dialog of the system open or due. What happens to it
/// during a sleep waits for the wake.
fn check_running(state: &State, symbol: Symbol) -> Result<(), String> {
    let Some(unit) = &state.world.unit else {
        return Ok(());
    };
    if unit.controlled_twice {
        return Err("a pause or a resume changes nothing".to_owned());
    }
    let asleep = state.shell.sleep == Sleep::Asleep;
    if asleep && symbol != Symbol::Sleep {
        return Ok(());
    }
    let controllers = &state.shell.no_controller;
    if controllers.in_grace() && !controllers.is_driven() {
        // It goes on, or stays paused, until they are back.
        return Ok(());
    }
    let runs = state.shell.screen.shows_the_game()
        && !asleep
        && state.shell.critical_dialog.is_none()
        && !state.world.lost
        && controllers.is_driven();
    if state.world.open().is_some() && unit.shows() && unit.paused == runs {
        return Err(format!("the game paused: {}, wrongly", unit.paused));
    }
    Ok(())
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
    let mut expect = Expect {
        drives: next.world.drives.as_ref().map_or(0, Vec::len),
        ..state.expect(graph, before)
    };
    if symbol == Symbol::OtherA {
        expect.presser = CONTROLLERS[1];
    }
    if expect.top() != before.node {
        return Err(format!(
            "the shell shows `{}`, the graph's stack `{}`",
            before.node,
            expect.top()
        ));
    }
    let mut outcome = expect.outcome(happening, symbol)?;
    let change = next.profile_change.take();
    let mut later: Vec<_> = if matches!(symbol, Symbol::Wake | Symbol::ShutdownCancelled) {
        std::mem::take(&mut next.asleep)
    } else if symbol == Symbol::Battery
        && next.shell.no_controller().is_some()
        && !state.on_stack(NO_CONTROLLER)
    {
        // It waited for the dialog to close.
        vec![Happening::Event(&["no-controller"])]
    } else if before.node == IDLE
        && matches!(symbol, Symbol::ControllerBack | Symbol::GamepadAnswers)
        && outcome.stack.iter().all(|entry| entry.node != IDLE)
        && outcome
            .stack
            .iter()
            .any(|entry| entry.node == NO_CONTROLLER)
    {
        // It ended the idle state, and goes on to the node under it.
        vec![happening]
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
    if state.shell.recent().library_tile() && !next.shell.recent().library_tile() {
        later.push(Happening::OpenersGone(&OPENED_BY_LIBRARY_TILE));
    }
    if !state.shell.storage_games().is_empty() && next.shell.storage_games().is_empty() {
        later.push(Happening::OpenersGone(&OPENED_BY_GAMES));
    }
    if !state.shell.kept_saves().is_empty() && next.shell.kept_saves().is_empty() {
        later.push(Happening::OpenersGone(&OPENED_BY_SAVES));
    }
    if asks_about_drives(&state.shell) && !asks_about_drives(&next.shell) && !symbol.is_button() {
        later.push(Happening::OpenersGone(&ABOUT_DRIVES));
    }
    if state.shell.bluetooth_wanted() && !next.shell.bluetooth_wanted() {
        later.push(Happening::OpenersGone(&OPENED_BY_DEVICES));
    }
    let gives_way = |shell: &Shell| shell.writing() && !shell.request_pending();
    if gives_way(&next.shell) && !gives_way(&state.shell) && state.on_stack(POWER_MENU) {
        later.push(Happening::Event(&["write-started"]));
    }
    if symbol == Symbol::Unplug
        && matches!(state.world.open(), Some(Program::Installer(_)))
        && !state.on_stack("Playing")
    {
        later.push(Happening::GameEnd("suspended-game-ended"));
    }
    // What is open over a transfer that ended closes.
    let ended = |listed| !next.shell.listed().contains(&listed);
    if state.shell.listed_focus().is_some_and(ended) {
        later.push(Happening::OpenersGone(&[TRANSFER_OPTIONS, REMOVE_TRANSFER]));
    }
    // So do the options of one that has none left.
    let options = state.shell.transfer_options();
    if !symbol.is_button()
        && let Some((entry, _)) = options
        && let Some(entry) = next.shell.transfers().get(entry.transfer.id)
        && next.shell.transfer_actions(entry).is_empty()
    {
        later.push(Happening::OpenersGone(&[TRANSFER_OPTIONS]));
    }
    // The last transfer ended: the list closes. Under an import that it opened,
    // it alone leaves the stack.
    if !state.shell.listed().is_empty() && next.shell.listed().is_empty() {
        let stack = &mut outcome.stack;
        let list = stack.iter().position(|entry| entry.node == TRANSFERS);
        match list {
            Some(list)
                if stack[list + 1..]
                    .iter()
                    .any(|entry| entry.node.starts_with("Import: ")) =>
            {
                stack.remove(list);
            }
            Some(_) => later.push(Happening::OpenersGone(&[TRANSFERS])),
            None => {}
        }
    }
    let pending = next.shell.request_pending();
    let follow = |outcome: Outcome, happening| -> Result<Outcome, String> {
        let later = Expect {
            stack: &outcome.stack,
            behind_home: outcome.behind_home,
            pending,
            ..expect
        }
        .outcome(happening, symbol)?;
        Ok(Outcome {
            entered: match later.entered {
                Entered::Same => outcome.entered,
                entered => entered,
            },
            ..later
        })
    };
    for happening in later {
        outcome = follow(outcome, happening)?;
    }
    if next.world.lost {
        let shows = |node: &str| outcome.stack.iter().any(|entry| entry.node == node);
        let sleeps = shows("Asleep");
        let in_game = shows("Playing") && !shows("Shutting down");
        let answered = state.on_stack(CONTROLLER_LOST) && !shows(CONTROLLER_LOST) && !sleeps;
        if answered || !in_game {
            next.world.lost = false;
        } else if !(sleeps || pending || shows(CONTROLLER_LOST) || shows(BATTERY_CRITICAL)) {
            // It waited.
            outcome = follow(outcome, Happening::Event(&["controller-lost"]))?;
        }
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
                    entry.focus = Some(Focused {
                        id: Element::choice(id, false).id,
                        primary: false,
                    });
                }
            }
        }
        _ => {}
    }
    let after = view(&next.shell);
    let node = graph.node(after.node)?;
    let mut stack = outcome.stack;
    if [Symbol::Adapter, Symbol::SecondPlayer, Symbol::GamesDrive].contains(&symbol) {
        // The rows that go with it give the focus to others, which keep it.
        let rows = settings_view(&next.shell).elements;
        for entry in stack.iter_mut().filter(|entry| entry.node == SETTINGS) {
            entry
                .focus
                .take_if(|focus| rows.iter().all(|row| row.id != focus.id));
        }
    }
    if symbol == Symbol::GamesDrive {
        // The entry that removes a game goes with its drive.
        for entry in &mut stack {
            let focus = &mut entry.focus;
            focus.take_if(|focus| focus.id.ends_with(":Remove game"));
        }
    }
    if symbol == Symbol::Unplug
        && let Some(options) = transfer_options_view(&next.shell)
        && let Some(entry) = stack
            .iter_mut()
            .find(|entry| entry.node == TRANSFER_OPTIONS)
    {
        // So does the entry that needs the drive.
        entry
            .focus
            .take_if(|focus| options.elements.iter().all(|entry| entry.id != focus.id));
    }
    if symbol == Symbol::Paired
        && let Some(settings) = stack.iter_mut().find(|entry| entry.node == SETTINGS)
    {
        // The row of the device just paired takes the focus.
        let radio = state.world.bluetooth.as_ref();
        let paired = radio.and_then(|radio| radio.pairing.as_ref());
        let device = next
            .shell
            .paired_devices()
            .chain(next.shell.paired_headphones())
            .find(|device| Some(&device.id) == paired);
        settings.focus = Focused::of(&View {
            focus: device.map(|device| Element::paired(Some(device))),
            ..settings_view(&next.shell)
        });
    }
    let top = stack
        .last_mut()
        .filter(|top| top.node == after.node)
        .ok_or_else(|| {
            format!(
                "{symbol:?} on `{}` led to `{}`, not where the graph leads",
                before.node, after.node
            )
        })?;
    // Quick access that loses its focused entry with the game shows as if
    // opened anew.
    let gone_fresh = matches!(happening, Happening::GameEnd(_)) && after.node == graph.quick_access;
    if symbol == Symbol::Joined && after.node == SETTINGS {
        // The row of the network joined takes the focus.
        let joined = next
            .shell
            .networks()
            .position(|(_, standing)| standing == Standing::Connected);
        let row = joined.map(|index| Element::network(&next.shell, index));
        top.focus = row.map(|row| Focused {
            id: row.id,
            primary: false,
        });
    }
    match outcome.entered {
        Entered::Fresh => check_fresh(&node.fresh, &after),
        Entered::Return | Entered::Same if top.cleared => check_fresh(&node.fresh, &after),
        // Idle and a sleep give the focus back as it was, whatever the
        // node says of a return.
        Entered::Return if before.node == IDLE || symbol == Symbol::Wake => check_return(
            "stable-id",
            &node.fresh,
            &after,
            top.focus.as_ref(),
            gone_fresh,
        ),
        Entered::Return => check_return(
            &node.back_to,
            &node.fresh,
            &after,
            top.focus.as_ref(),
            gone_fresh,
        ),
        Entered::Moved => check_moved(before, &after),
        Entered::Tab => check_tab(before, &after),
        Entered::Checked => {
            let row = Element::controller(expect.presser);
            if after.focus.as_ref() == Some(&row) && next.confirmed() {
                Ok(())
            } else {
                Err(format!(
                    "focus on {:?}, not on `{}` that responds",
                    after.focus, row.id
                ))
            }
        }
        Entered::Same if matches!(symbol, Symbol::Move(_)) => Ok(()),
        Entered::Same => {
            let stored = Focused::of(before);
            check_return(
                "stable-id",
                &node.fresh,
                &after,
                stored.as_ref(),
                gone_fresh,
            )
        }
    }
    .map_err(|error| format!("{symbol:?} to `{}`: {error}", after.node))?;
    top.focus = Focused::of(&after);
    top.cleared = false;
    let asks = |stack: &[Entry]| stack.iter().any(|entry| entry.node == BATTERY_CRITICAL);
    if matches!(happening, Happening::Press) && asks(&state.stack) && !asks(&stack) {
        next.world.battery_answered = true;
    }
    settle_root(graph, &next.shell, &mut stack)
        .map_err(|error| format!("{symbol:?}, home under `{}`: {error}", after.node))?;
    next.stack = stack;
    next.behind_home = outcome.behind_home;
    check_running(&next, symbol).map_err(|error| format!("{symbol:?}: {error}"))?;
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
    let recipes = with_recipes(&*found(&[Finding::new("New")])?)?;
    let found = found(&drive)?;
    let folders = found_folders(&[("New", None), ("Update", Some(game(1)?.id))])?;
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
    let mut untaken = BTreeSet::new();
    for id in IMPLEMENTED {
        for edge in &graph.node(id)?.actions {
            let button = edge.button.as_str();
            let pressed = match button {
                "A" | "option" | "left-right" | "up-down" => true,
                "Y" | "L1" | "R1" => !BUTTON_GAPS.contains(&(id, button)),
                _ => false,
            };
            if !pressed && !button.starts_with("event:") {
                untaken.insert((id, button));
            }
        }
    }
    assert_eq!(untaken, BTreeSet::from(BUTTON_GAPS));
    let zones = Arc::new(time_zones(Language::default())?);
    // One walk a core: the states of all at once would fill the memory.
    let next_plan = AtomicUsize::new(0);
    let walks = std::thread::scope(|scope| {
        let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        let walkers: Vec<_> = (0..cores)
            .map(|_| {
                scope.spawn(|| {
                    let plans = std::iter::from_fn(|| {
                        let at = next_plan.fetch_add(1, Ordering::Relaxed);
                        PLANS.get(at).map(|plan| (at, plan))
                    });
                    plans
                        .map(|(at, plan)| {
                            let found = if plan.recipes {
                                &recipes
                            } else if plan.additions {
                                &folders
                            } else {
                                &found
                            };
                            (at, walk(&graph, &zones, plan, found))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        walkers
            .into_iter()
            .map(std::thread::ScopedJoinHandle::join)
            .collect::<Result<Vec<_>, _>>()
    })
    .map_err(|_| "a walk panicked")?;
    for (plan, walk) in walks.into_iter().flatten() {
        let walk = walk?;
        println!("plan {plan}: {} states", walk.states);
        reached.extend(walk.nodes);
        failures.extend(
            walk.failures
                .into_iter()
                .map(|failure| format!("plan {plan}: {failure}")),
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
