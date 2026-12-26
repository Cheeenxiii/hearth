//! The console-wide settings: those the shell applies to games, and those
//! of its own interface; and the file that keeps them.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use hearth_design::text_entry::Arrangement;
use hearth_games::{ButtonLayout, ButtonPlaces, GameId, Picture, PictureSettings, Surround};
use hearth_library::GamesDriveId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::files;
use crate::state::{Key, Memory, Mode};

/// Everything the console keeps for the player beside games and saves.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Settings {
    pub preferences: Preferences,
    /// Which screens are on beside each external display.
    pub displays: Memory,
    /// The buttons of the games that do not follow the console's setting.
    pub game_layouts: BTreeMap<GameId, GameLayout>,
}

/// Where the buttons of one game are.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct GameLayout {
    #[serde(rename = "layout")]
    pub choice: LayoutChoice,
    /// The places the player chose, kept while another layout is in use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom: Option<ButtonPlaces>,
}

/// The values of "Button layout", for one game.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LayoutChoice {
    /// The console's setting.
    #[default]
    Console,
    Original,
    Matching,
    /// The player's own.
    Custom,
}

impl LayoutChoice {
    pub const ALL: [Self; 4] = [Self::Console, Self::Original, Self::Matching, Self::Custom];
    /// Those there are before the player makes their own.
    pub const PRESETS: [Self; 3] = [Self::Console, Self::Original, Self::Matching];
}

/// Which button confirms in the interface.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfirmButton {
    /// The one that does on the consoles of the controller's maker.
    #[default]
    Follow,
    /// The bottom one of every controller.
    Bottom,
}

/// The settings of the Settings screen, whatever is connected.
///
/// The defaults are the ones `docs/design/content.md` and
/// `docs/design/design-system.md` specify for a new console.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Preferences {
    pub ui_scale: UiScale,
    pub screen_off: ScreenOff,
    /// While the console's own screen shows the picture.
    pub sleep_after: SleepAfter,
    /// While an external display shows it.
    pub sleep_after_on_tv: SleepAfterOnTv,
    pub picture: PictureSettings,
    pub confirm_button: ConfirmButton,
    pub buttons_in_games: ButtonLayout,
    /// Whether the interface has sounds.
    pub interface_sounds: bool,
    /// Whether games may make controllers vibrate.
    pub vibration: bool,
    /// Whether the built-in keyboard is off while it is folded back.
    pub turn_off_folded_keyboard: bool,
    /// Whether the interface fades where it would move.
    pub reduced_motion: bool,
    /// Whether the console looks for updates online by itself.
    pub look_for_updates: bool,
    /// None until the player chooses: the one of the language.
    pub hour_cycle: Option<HourCycle>,
    /// Where the player put the letters of the on-screen keyboard; none
    /// follows the language.
    pub keyboard: Option<Arrangement>,
    /// None while airplane mode is off.
    pub airplane: Option<AirplaneMode>,
    /// Where new games go while it is connected; none for the console.
    pub new_games_drive: Option<GamesDriveId>,
}

/// What airplane mode, once on, leaves on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct AirplaneMode {
    /// Whether the player turned Wi-Fi back on.
    pub wifi: bool,
    /// Whether it turned Wi-Fi off, which comes back with its end.
    pub restores_wifi: bool,
    pub bluetooth: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            ui_scale: UiScale::Standard,
            screen_off: ScreenOff::FiveMinutes,
            sleep_after: SleepAfter::TenMinutes,
            sleep_after_on_tv: SleepAfterOnTv::OneHour,
            picture: PictureSettings::default(),
            confirm_button: ConfirmButton::default(),
            buttons_in_games: ButtonLayout::default(),
            interface_sounds: true,
            vibration: true,
            turn_off_folded_keyboard: true,
            reduced_motion: false,
            look_for_updates: true,
            hour_cycle: None,
            keyboard: None,
            airplane: None,
            new_games_drive: None,
        }
    }
}

/// The settings file, as it is written.
#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
struct Stored {
    interface_size: UiScale,
    screen_off_after: ScreenOff,
    sleep_after: SleepAfter,
    sleep_after_on_tv: SleepAfterOnTv,
    picture: Picture,
    around_the_picture: Surround,
    fill_the_screen: bool,
    confirm_button: ConfirmButton,
    buttons_in_games: ButtonLayout,
    interface_sounds: bool,
    vibration: bool,
    turn_off_folded_keyboard: bool,
    reduced_motion: bool,
    look_for_updates: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    time_format: Option<HourCycle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    keyboard: Option<Arrangement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    airplane_mode: Option<AirplaneMode>,
    /// The UUID of its file system.
    #[serde(skip_serializing_if = "Option::is_none")]
    new_games_drive: Option<String>,
    displays: Vec<StoredDisplay>,
    /// By game id.
    game_buttons: BTreeMap<String, GameLayout>,
}

#[derive(Serialize, Deserialize)]
struct StoredDisplay {
    mode: Mode,
    #[serde(flatten)]
    key: Key,
}

/// The settings file, as it is read: each setting on its own, so that one
/// this version cannot read does not take the others with it. What a newer
/// version wrote is ignored, and gone at the next change.
struct Reader<'a> {
    file: &'a Path,
    table: toml::Table,
}

impl<'a> Reader<'a> {
    /// A file that cannot be read is empty: the console must start.
    fn open(file: &'a Path) -> Self {
        let table = match fs::read_to_string(file) {
            Ok(text) => text.parse().unwrap_or_else(|error| {
                warn!(file = %file.display(), %error, "the settings are damaged: using the defaults");
                toml::Table::new()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => toml::Table::new(),
            Err(error) => {
                warn!(file = %file.display(), %error, "cannot read the settings: using the defaults");
                toml::Table::new()
            }
        };
        Self { file, table }
    }

    fn take<T: DeserializeOwned>(&mut self, setting: &str, default: T) -> T {
        self.table
            .remove(setting)
            .and_then(|value| self.read(setting, value))
            .unwrap_or(default)
    }

    fn read<T: DeserializeOwned>(&self, setting: &str, value: toml::Value) -> Option<T> {
        value
            .try_into()
            .inspect_err(|error| {
                warn!(file = %self.file.display(), setting, %error, "a setting is ignored");
            })
            .ok()
    }
}

impl Settings {
    /// The settings kept in `file`, the defaults standing for those it does
    /// not hold.
    pub fn load(file: &Path) -> Self {
        let mut reader = Reader::open(file);
        let default = Preferences::default();
        let preferences = Preferences {
            ui_scale: reader.take("interface-size", default.ui_scale),
            screen_off: reader.take("screen-off-after", default.screen_off),
            sleep_after: reader.take("sleep-after", default.sleep_after),
            sleep_after_on_tv: reader.take("sleep-after-on-tv", default.sleep_after_on_tv),
            picture: PictureSettings {
                picture: reader.take("picture", default.picture.picture),
                surround: reader.take("around-the-picture", default.picture.surround),
                fill_screen: reader.take("fill-the-screen", default.picture.fill_screen),
            },
            confirm_button: reader.take("confirm-button", default.confirm_button),
            buttons_in_games: reader.take("buttons-in-games", default.buttons_in_games),
            interface_sounds: reader.take("interface-sounds", default.interface_sounds),
            vibration: reader.take("vibration", default.vibration),
            turn_off_folded_keyboard: reader
                .take("turn-off-folded-keyboard", default.turn_off_folded_keyboard),
            reduced_motion: reader.take("reduced-motion", default.reduced_motion),
            look_for_updates: reader.take("look-for-updates", default.look_for_updates),
            hour_cycle: reader.take("time-format", default.hour_cycle),
            keyboard: reader.take("keyboard", default.keyboard),
            airplane: reader.take("airplane-mode", default.airplane),
            new_games_drive: reader
                .take::<Option<String>>("new-games-drive", None)
                .and_then(|id| {
                    id.parse()
                        .inspect_err(|error| {
                            warn!(file = %file.display(), %error, "the drive of new games is ignored");
                        })
                        .ok()
                }),
        };
        let displays = reader
            .take::<Vec<toml::Value>>("displays", Vec::new())
            .into_iter()
            .filter_map(|display| reader.read::<StoredDisplay>("displays", display))
            .map(|display| (display.key, display.mode))
            .collect();
        let game_layouts = reader
            .take::<BTreeMap<String, toml::Value>>("game-buttons", BTreeMap::new())
            .into_iter()
            .filter_map(|(game, layout)| {
                let layout = reader.read("game-buttons", layout)?;
                match game.parse() {
                    Ok(game) => Some((game, layout)),
                    Err(error) => {
                        warn!(file = %file.display(), %error, "the buttons of a game are ignored");
                        None
                    }
                }
            })
            .collect();
        Self {
            preferences,
            displays,
            game_layouts,
        }
    }

    /// Replaces `file`.
    pub fn store(&self, file: &Path) -> io::Result<()> {
        let Preferences {
            ui_scale,
            screen_off,
            sleep_after,
            sleep_after_on_tv,
            picture,
            confirm_button,
            buttons_in_games,
            interface_sounds,
            vibration,
            turn_off_folded_keyboard,
            reduced_motion,
            look_for_updates,
            hour_cycle,
            keyboard,
            airplane,
            new_games_drive,
        } = self.preferences;
        let stored = Stored {
            interface_size: ui_scale,
            screen_off_after: screen_off,
            sleep_after,
            sleep_after_on_tv,
            picture: picture.picture,
            around_the_picture: picture.surround,
            fill_the_screen: picture.fill_screen,
            confirm_button,
            buttons_in_games,
            interface_sounds,
            vibration,
            turn_off_folded_keyboard,
            reduced_motion,
            look_for_updates,
            time_format: hour_cycle,
            keyboard,
            airplane_mode: airplane,
            new_games_drive: new_games_drive.map(|id| id.to_string()),
            displays: self
                .displays
                .iter()
                .map(|(key, mode)| StoredDisplay {
                    mode: *mode,
                    key: key.clone(),
                })
                .collect(),
            game_buttons: self
                .game_layouts
                .iter()
                .map(|(game, layout)| (game.to_string(), layout.clone()))
                .collect(),
        };
        files::replace(file, &stored)
    }
}

/// How the hours of the day are counted.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HourCycle {
    TwentyFour,
    Twelve,
}

/// The steps of "Interface size", each a factor on every size of the
/// interface (`docs/design/design-system.md`, "Sizes").
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiScale {
    Standard,
    Large,
    Larger,
}

impl UiScale {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Large, Self::Larger];

    pub fn factor(self) -> f64 {
        match self {
            Self::Standard => 1.0,
            Self::Large => 1.15,
            Self::Larger => 1.3,
        }
    }

    /// Its name in the settings file, which native programs are told too.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Large => "large",
            Self::Larger => "larger",
        }
    }
}

/// The values of "Screen off after".
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScreenOff {
    OneMinute,
    TwoMinutes,
    FiveMinutes,
    TenMinutes,
    ThirtyMinutes,
    Never,
}

impl ScreenOff {
    pub const ALL: [Self; 6] = [
        Self::OneMinute,
        Self::TwoMinutes,
        Self::FiveMinutes,
        Self::TenMinutes,
        Self::ThirtyMinutes,
        Self::Never,
    ];

    /// In minutes; none for never.
    pub fn minutes(self) -> Option<u16> {
        match self {
            Self::OneMinute => Some(1),
            Self::TwoMinutes => Some(2),
            Self::FiveMinutes => Some(5),
            Self::TenMinutes => Some(10),
            Self::ThirtyMinutes => Some(30),
            Self::Never => None,
        }
    }
}

/// The values of "Sleep after on this screen".
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SleepAfter {
    OneMinute,
    ThreeMinutes,
    FiveMinutes,
    TenMinutes,
    ThirtyMinutes,
    Never,
}

impl SleepAfter {
    pub const ALL: [Self; 6] = [
        Self::OneMinute,
        Self::ThreeMinutes,
        Self::FiveMinutes,
        Self::TenMinutes,
        Self::ThirtyMinutes,
        Self::Never,
    ];

    /// In minutes; none for never.
    pub fn minutes(self) -> Option<u16> {
        match self {
            Self::OneMinute => Some(1),
            Self::ThreeMinutes => Some(3),
            Self::FiveMinutes => Some(5),
            Self::TenMinutes => Some(10),
            Self::ThirtyMinutes => Some(30),
            Self::Never => None,
        }
    }
}

/// The values of "Sleep after on a TV".
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SleepAfterOnTv {
    OneHour,
    TwoHours,
    ThreeHours,
    SixHours,
    TwelveHours,
    Never,
}

impl SleepAfterOnTv {
    pub const ALL: [Self; 6] = [
        Self::OneHour,
        Self::TwoHours,
        Self::ThreeHours,
        Self::SixHours,
        Self::TwelveHours,
        Self::Never,
    ];

    /// In minutes; none for never.
    pub fn minutes(self) -> Option<u16> {
        let hours = match self {
            Self::OneHour => 1,
            Self::TwoHours => 2,
            Self::ThreeHours => 3,
            Self::SixHours => 6,
            Self::TwelveHours => 12,
            Self::Never => return None,
        };
        Some(hours * 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Identity;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn stored_settings_come_back() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("settings.toml");
        let mut settings = Settings::load(&file);
        assert_eq!(settings, Settings::default(), "a new console");

        settings.preferences = Preferences {
            ui_scale: UiScale::Larger,
            screen_off: ScreenOff::Never,
            sleep_after: SleepAfter::ThirtyMinutes,
            sleep_after_on_tv: SleepAfterOnTv::TwelveHours,
            picture: PictureSettings {
                picture: Picture::Original,
                surround: Surround::Blurred,
                fill_screen: true,
            },
            confirm_button: ConfirmButton::Bottom,
            buttons_in_games: ButtonLayout::Matching,
            interface_sounds: false,
            vibration: false,
            turn_off_folded_keyboard: false,
            reduced_motion: true,
            look_for_updates: false,
            hour_cycle: Some(HourCycle::Twelve),
            keyboard: Some(Arrangement::Qwertz),
            airplane: Some(AirplaneMode {
                wifi: false,
                restores_wifi: true,
                bluetooth: true,
            }),
            new_games_drive: Some(GamesDriveId::from_bytes([7; 16])),
        };
        settings.displays = vec![
            (
                Key::Identity(Identity {
                    make: "Samsung".into(),
                    model: "S90".into(),
                    serial: String::new(),
                }),
                Mode::Both,
            ),
            (Key::Connector("HDMI-A-1".into()), Mode::ThisScreen),
        ];
        let custom = toml::from_str("a = \"south\"\nb = \"r1\"")?;
        settings.game_layouts = BTreeMap::from([
            (
                GameId::from_digest([1; 32]),
                GameLayout {
                    choice: LayoutChoice::Matching,
                    custom: None,
                },
            ),
            (
                GameId::from_digest([2; 32]),
                GameLayout {
                    choice: LayoutChoice::Custom,
                    custom: Some(custom),
                },
            ),
        ]);
        settings.store(&file)?;
        assert_eq!(Settings::load(&file), settings);

        settings.displays.pop();
        settings.store(&file)?;
        assert_eq!(Settings::load(&file), settings);
        assert_eq!(fs::read_dir(dir.path())?.count(), 1, "no file is left over");
        Ok(())
    }

    #[test]
    fn the_file_reads_as_written_here() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("settings.toml");
        fs::write(
            &file,
            r#"
later = "a setting of a newer version"
interface-size = "large"
screen-off-after = "two-minutes"
sleep-after = "never"
sleep-after-on-tv = "two-hours"
picture = "a picture of a newer version"
around-the-picture = "blurred"
fill-the-screen = true
confirm-button = "bottom"
buttons-in-games = "matching"
interface-sounds = false
vibration = false
turn-off-folded-keyboard = false
reduced-motion = true
look-for-updates = false
keyboard = "azerty"

[airplane-mode]
wifi = false
restores-wifi = true
bluetooth = false

[[displays]]
mode = "external"
connector = "DP-2"

[[displays]]
mode = "a mode of a newer version"
connector = "DP-3"

[[displays]]
mode = "both"
identity = { make = "Samsung", model = "S90", serial = "7" }

[game-buttons.0101010101010101010101010101010101010101010101010101010101010101]
layout = "original"
custom = { a = "l1", b = "east" }

[game-buttons.0202020202020202020202020202020202020202020202020202020202020202]
layout = "a layout of a newer version"

[game-buttons.not-a-game]
layout = "original"
"#,
        )?;
        let settings = Settings::load(&file);
        assert_eq!(
            settings.preferences,
            Preferences {
                ui_scale: UiScale::Large,
                screen_off: ScreenOff::TwoMinutes,
                sleep_after: SleepAfter::Never,
                sleep_after_on_tv: SleepAfterOnTv::TwoHours,
                picture: PictureSettings {
                    picture: Picture::Sharp,
                    surround: Surround::Blurred,
                    fill_screen: true,
                },
                confirm_button: ConfirmButton::Bottom,
                buttons_in_games: ButtonLayout::Matching,
                interface_sounds: false,
                vibration: false,
                turn_off_folded_keyboard: false,
                reduced_motion: true,
                look_for_updates: false,
                hour_cycle: None,
                keyboard: Some(Arrangement::Azerty),
                airplane: Some(AirplaneMode {
                    wifi: false,
                    restores_wifi: true,
                    bluetooth: false,
                }),
                new_games_drive: None,
            }
        );
        assert_eq!(
            settings.displays,
            [
                (Key::Connector("DP-2".into()), Mode::External),
                (
                    Key::Identity(Identity {
                        make: "Samsung".into(),
                        model: "S90".into(),
                        serial: "7".into(),
                    }),
                    Mode::Both
                ),
            ]
        );
        let custom = toml::from_str("a = \"l1\"\nb = \"east\"")?;
        assert_eq!(
            settings.game_layouts,
            BTreeMap::from([(
                GameId::from_digest([1; 32]),
                GameLayout {
                    choice: LayoutChoice::Original,
                    custom: Some(custom),
                },
            )])
        );
        Ok(())
    }

    #[test]
    fn damaged_settings_give_way_to_the_defaults() -> TestResult {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("settings.toml");
        for damaged in ["displays = 3", "interface-size ="] {
            fs::write(&file, damaged)?;
            assert_eq!(Settings::load(&file), Settings::default(), "{damaged}");
        }
        Ok(())
    }
}
