//! What two players of one game leave on the console, exported from the guest as it powers
//! off: a profile each, under the name that was typed, with a save and a history of its own.

use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail, ensure};
use hearth_library::{DISC_READER, Library, ProfileName};

use super::save::{RECORDING_SECONDS, Save};
use super::scenario::Scenario;

/// The players in the order of their profiles: the name that the gamepad or the finger typed,
/// and the times each started the game and played the recording. The first also played last.
const PLAYERS: [(&str, u32); 2] = [("Ada", 2), ("Zoe", 1)];

/// The themes they choose in the profiles scenario, in the same order.
const THEMES: [&str; 2] = ["canyon", "coast"];

/// What the first of them types into the native game with the on-screen keyboard: the letter
/// that has the focus, then Enter.
const TYPED: &str = "g\n";

/// Largest difference between the time a profile played and the time its save tells: the
/// starts of the game, and a slow virtual machine, in which the game runs late.
const PLAY_TIME_MARGIN: Duration = Duration::from_secs(10);

/// Checks the saves and the library that `scenario` left in `data`, a copy of the player's data,
/// and returns the seconds the game ran.
pub fn check(scenario: Scenario, data: &Path) -> Result<u32> {
    // The catalog only names games on their way in.
    let library = Library::open(data, &data.join("catalog"), Path::new(DISC_READER))
        .context("failed to open the exported library")?;
    let games = library.games()?;
    let [game] = games.as_slice() else {
        bail!("the library has {} games, expected one", games.len());
    };
    let profiles = library.profiles()?;
    let names: Vec<_> = profiles.iter().map(|profile| &profile.name).collect();
    let expected = PLAYERS.map(|(name, _)| ProfileName::Chosen(name.to_owned()));
    ensure!(
        names == expected.iter().collect::<Vec<_>>(),
        "the profiles are {names:?}, expected {expected:?}"
    );
    if scenario == Scenario::Profiles {
        let themes: Vec<_> = profiles.iter().map(|profile| &profile.theme).collect();
        ensure!(
            themes == THEMES,
            "the themes of the profiles are {themes:?}, expected {THEMES:?}"
        );
    }

    let mut ran = 0;
    let mut dates: Vec<SystemTime> = Vec::new();
    for ((name, starts), profile) in PLAYERS.into_iter().zip(&profiles) {
        let save_dir = data
            .join("saves")
            .join(profile.id.to_string())
            .join(game.id.to_string());
        let save = match scenario {
            Scenario::NativeGame => Save::read_native(&save_dir)?,
            _ => Save::read(&save_dir)?,
        };
        save.check(starts, starts * RECORDING_SECONDS)
            .with_context(|| format!("the save of {name}"))?;
        if scenario == Scenario::NativeGame {
            let typed = Save::typed(&save_dir)?;
            let expected = if profile.id == profiles[0].id {
                TYPED
            } else {
                ""
            };
            ensure!(
                typed == expected,
                "{name} typed {typed:?} into the game, expected {expected:?}"
            );
        }
        let history = library.history(&profile.id)?;
        let play = history
            .get(&game.id)
            .with_context(|| format!("{name} has no history of the game"))?;
        let saved = Duration::from_secs(save.seconds.into());
        ensure!(
            play.play_time.abs_diff(saved) <= PLAY_TIME_MARGIN,
            "{name} played for {:?}, but the save tells of {saved:?}",
            play.play_time
        );
        dates.push(
            play.last_played
                .with_context(|| format!("{name} has no last play date"))?,
        );
        ran += save.seconds;
    }
    let last_session = Duration::from_secs(RECORDING_SECONDS.into());
    ensure!(
        dates[0]
            .duration_since(dates[1])
            .is_ok_and(|between| between >= last_session * 9 / 10),
        "the first player played last, for {last_session:?}, but the last play dates are {dates:?}"
    );
    ensure!(
        library.current_profile()?.as_ref() == profiles.first(),
        "the first player played last and is not the current profile"
    );
    Ok(ran)
}
