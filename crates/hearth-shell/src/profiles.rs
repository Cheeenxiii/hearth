//! What the shell asks of the player profiles of `hearth-library`
//! ([ADR 0029](../../../docs/adr/0029-player-profiles.md)). The state decides
//! ([`crate::state`]); the supervisor carries a [`Request`] out, in order with
//! the starts and stops of games, and hands its [`Report`] back.

use std::collections::HashMap;

use hearth_design::avatars;
use hearth_games::{GameId, ProfileId};
use hearth_library::{Library, Play, Profile};

/// A profile and its history of the games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub profile: ProfileId,
    pub history: HashMap<GameId, Play>,
}

/// `avatar` names a picture of `hearth_design::avatars`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Request {
    Add {
        avatar: &'static str,
    },
    SetAvatar {
        profile: ProfileId,
        avatar: &'static str,
    },
    /// `theme` names one of `hearth_design::themes`.
    SetTheme {
        profile: ProfileId,
        theme: &'static str,
    },
    /// `name` is one that the library takes.
    Rename {
        profile: ProfileId,
        name: String,
    },
    /// Never the profile of a game whose unit is alive.
    Remove(ProfileId),
    /// Never while a game's unit is alive.
    MakeCurrent(ProfileId),
}

/// What became of a [`Request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    Added(Profile),
    AvatarSet {
        profile: ProfileId,
        avatar: &'static str,
    },
    ThemeSet {
        profile: ProfileId,
        theme: &'static str,
    },
    Renamed {
        profile: ProfileId,
        name: String,
    },
    /// `player` is the profile that became current, when the one removed was.
    Removed {
        profile: ProfileId,
        player: Option<Player>,
    },
    MadeCurrent(Player),
    /// The library is as it was.
    Failed(Request),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the console has no profile {0}")]
    NoProfile(ProfileId),
    #[error(transparent)]
    Library(#[from] hearth_library::Error),
}

/// The profiles of the console, oldest first, and the current one. A console
/// without a profile gets its first, with the default picture.
pub fn open(library: &Library) -> Result<(Vec<Profile>, Player), hearth_library::Error> {
    let current = match library.current_profile()? {
        Some(profile) => profile.id,
        None => library.create_profile(avatars::DEFAULT)?.id,
    };
    Ok((library.profiles()?, player(library, current)?))
}

fn player(library: &Library, profile: ProfileId) -> Result<Player, hearth_library::Error> {
    Ok(Player {
        profile,
        history: library.history(&profile)?,
    })
}

impl Request {
    /// What the report hands over is read first, so that nothing has changed
    /// when it fails.
    pub fn carry_out(&self, library: &Library) -> Result<Report, Error> {
        let known = |profile, found: bool| {
            if found {
                Ok(())
            } else {
                Err(Error::NoProfile(profile))
            }
        };
        match *self {
            Self::Add { avatar } => Ok(Report::Added(library.create_profile(avatar)?)),
            Self::SetAvatar { profile, avatar } => {
                known(profile, library.set_avatar(&profile, avatar)?)?;
                Ok(Report::AvatarSet { profile, avatar })
            }
            Self::SetTheme { profile, theme } => {
                known(profile, library.set_theme(&profile, theme)?)?;
                Ok(Report::ThemeSet { profile, theme })
            }
            Self::Rename { profile, ref name } => {
                known(profile, library.rename_profile(&profile, name)?)?;
                Ok(Report::Renamed {
                    profile,
                    name: name.clone(),
                })
            }
            Self::Remove(profile) => {
                let current = library.current_profile()?.map(|current| current.id);
                let oldest = library
                    .profiles()?
                    .into_iter()
                    .find(|other| other.id != profile);
                let player = match oldest {
                    Some(oldest) if current == Some(profile) => Some(player(library, oldest.id)?),
                    _ => None,
                };
                known(profile, library.remove_profile(&profile)?)?;
                Ok(Report::Removed { profile, player })
            }
            Self::MakeCurrent(profile) => {
                let player = player(library, profile)?;
                known(profile, library.set_current_profile(&profile)?)?;
                Ok(Report::MadeCurrent(player))
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;
    use std::sync::LazyLock;
    use std::time::{Duration, SystemTime};

    use hearth_design::text_entry;
    use hearth_games::SystemId;
    use hearth_library::{Interrupt, MAX_PROFILE_NAME, MAX_PROFILES, ProfileName};

    use super::*;
    use crate::settings::Settings;
    use crate::state::tests::opened_for;
    use crate::state::{Action, Effect, Input};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    static IDS: LazyLock<[ProfileId; 32]> =
        LazyLock::new(|| std::array::from_fn(|_| ProfileId::generate()));

    /// The `number`th profile of the tests, from 0.
    pub(crate) fn profile(number: usize) -> Profile {
        Profile {
            id: IDS[number],
            name: ProfileName::Default(u32::try_from(number + 1).unwrap_or(u32::MAX)),
            avatar: String::new(),
            theme: String::new(),
            created: SystemTime::UNIX_EPOCH,
        }
    }

    /// The first `len` profiles, the first one current.
    pub(crate) fn players(len: usize) -> Vec<Profile> {
        (0..len).map(profile).collect()
    }

    fn open_at(data: &tempfile::TempDir) -> Result<Library, hearth_library::Error> {
        Library::open(
            data.path(),
            &data.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )
    }

    fn import_a_game(
        library: &Library,
        data: &tempfile::TempDir,
    ) -> Result<GameId, Box<dyn std::error::Error>> {
        let drive = data.path().join("drive");
        std::fs::create_dir(&drive)?;
        std::fs::write(drive.join("Game.gba"), "a game")?;
        let interrupt = Interrupt::new();
        let found = library
            .scan(&[drive], &[SystemId::Gba], &interrupt, |_| {})?
            .ok_or("interrupted")?;
        let games: Vec<_> = found.new_games().cloned().collect();
        let report = library.import(&games, &interrupt, |_| {});
        Ok(*report.imported.first().ok_or("nothing imported")?)
    }

    #[test]
    fn a_console_without_a_profile_gets_one_and_keeps_it() -> TestResult {
        let data = tempfile::tempdir()?;
        let library = open_at(&data)?;
        let (profiles, player) = open(&library)?;
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].id, player.profile);
        assert_eq!(profiles[0].avatar, avatars::DEFAULT);
        assert_eq!(open(&library)?, (profiles, player));
        Ok(())
    }

    #[test]
    fn a_profile_made_current_comes_with_its_history_and_stays_current() -> TestResult {
        let data = tempfile::tempdir()?;
        let library = open_at(&data)?;
        open(&library)?;
        let Report::Added(second) = Request::Add {
            avatar: "cubes/fox",
        }
        .carry_out(&library)?
        else {
            return Err("not added".into());
        };
        assert_eq!(second.avatar, "cubes/fox");
        let game = import_a_game(&library, &data)?;
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(9);
        let play = library.record_session(&second.id, &game, time, Duration::from_secs(5))?;
        assert_eq!(
            Request::MakeCurrent(second.id).carry_out(&library)?,
            Report::MadeCurrent(Player {
                profile: second.id,
                history: HashMap::from([(game, play.ok_or("not recorded")?)]),
            })
        );
        drop(library);
        assert_eq!(open(&open_at(&data)?)?.1.profile, second.id);
        Ok(())
    }

    #[test]
    fn removing_the_current_profile_hands_over_to_the_oldest_left() -> TestResult {
        let data = tempfile::tempdir()?;
        let library = open_at(&data)?;
        let first = open(&library)?.1.profile;
        let second = library.create_profile("")?.id;
        let third = library.create_profile("")?.id;
        assert_eq!(
            Request::Remove(third).carry_out(&library)?,
            Report::Removed {
                profile: third,
                player: None,
            }
        );
        let Report::Removed { player, .. } = Request::Remove(first).carry_out(&library)? else {
            return Err("not removed".into());
        };
        assert_eq!(player.map(|player| player.profile), Some(second));
        assert_eq!(
            library.current_profile()?.map(|current| current.id),
            Some(second)
        );
        assert!(
            Request::Remove(second).carry_out(&library).is_err(),
            "the last one"
        );
        assert_eq!(open(&library)?.1.profile, second);
        Ok(())
    }

    #[test]
    fn the_library_takes_every_name_that_text_entry_gives_back() -> TestResult {
        let data = tempfile::tempdir()?;
        let library = open_at(&data)?;
        let (profiles, _) = open(&library)?;
        let games = crate::library::tests::library(1)?;
        let mut shell = opened_for(profiles, games, Settings::default());
        for action in [Action::Up, Action::Accept, Action::Action] {
            shell.handle(0, Input::Pressed(action));
            shell.handle(0, Input::Released(action));
        }
        let odd = "\0\t\n\u{7f}\u{85}\u{a0}\u{61c}\u{200b}\u{200e}\u{2003}\u{2028}\u{202e}\u{2066}\u{3000}\u{feff}";
        for c in odd.chars().chain(['a', 'é', 'ゼ', '😀']) {
            for typed in [vec![c], vec![c, 'a', c], vec![c; 40]] {
                shell.handle(0, Input::Pressed(Action::Accept));
                assert!(shell.is_typing(), "{typed:?}");
                for c in typed.clone() {
                    shell.handle(0, Input::Typing(text_entry::Input::Typed(c)));
                }
                for effect in shell.handle(0, Input::Typing(text_entry::Input::Done)) {
                    if let Effect::Profile(request) = effect {
                        request.carry_out(&library)?;
                    }
                }
                shell.handle(0, Input::Pressed(Action::Back));
                shell.handle(0, Input::Pressed(Action::Action));
            }
        }
        let last = ProfileName::Chosen("😀".repeat(MAX_PROFILE_NAME));
        assert_eq!(library.profiles()?[0].name, last);
        Ok(())
    }

    #[test]
    fn what_the_library_refuses_changes_nothing() -> TestResult {
        let data = tempfile::tempdir()?;
        let library = open_at(&data)?;
        let before = open(&library)?;
        let unknown = ProfileId::generate();
        for request in [
            Request::MakeCurrent(unknown),
            Request::Remove(unknown),
            Request::SetAvatar {
                profile: unknown,
                avatar: "cubes/fox",
            },
            Request::SetTheme {
                profile: unknown,
                theme: "canyon",
            },
            Request::Rename {
                profile: unknown,
                name: "Ada".into(),
            },
            Request::Rename {
                profile: before.1.profile,
                name: " ".into(),
            },
        ] {
            assert!(request.carry_out(&library).is_err(), "{request:?}");
            assert_eq!(open(&library)?, before);
        }
        for _ in 1..MAX_PROFILES {
            Request::Add {
                avatar: "prints/owl",
            }
            .carry_out(&library)?;
        }
        assert!(
            Request::Add {
                avatar: "prints/owl"
            }
            .carry_out(&library)
            .is_err()
        );
        assert_eq!(library.profiles()?.len(), MAX_PROFILES);
        Ok(())
    }
}
