//! Measures the console's storage and deletes games and saves from it, off
//! the UI thread, one at a time and in the order asked.

use std::sync::Arc;

use hearth_games::{GameId, SystemId};
use hearth_library::{Library, Profile, Save, Space};
use tracing::{error, info};

use crate::state::{Input, SaveId};

#[derive(Debug, Clone, Copy)]
pub enum Command {
    Measure,
    /// Removes the game of this id, which the state knows by its index.
    RemoveGame {
        game: usize,
        id: GameId,
    },
    DeleteSave(SaveId),
}

/// What takes the space of the storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measures {
    pub space: Space,
    /// The bytes that are neither those of a game the console plays nor of
    /// a save.
    pub other: u64,
    pub saves: Vec<Save>,
    pub profiles: Vec<Profile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    Measured(Measures),
    GameRemoved { game: usize, removed: bool },
    SaveDeleted { save: SaveId, deleted: bool },
}

/// Serves the `commands`, and reports the end of each one. The console plays
/// the games of `systems`.
pub async fn serve(
    library: Arc<Library>,
    systems: Vec<SystemId>,
    commands: async_channel::Receiver<Command>,
    report: impl Fn(Input),
) {
    let systems: Arc<[_]> = systems.into();
    while let Ok(command) = commands.recv().await {
        let (library, systems) = (Arc::clone(&library), Arc::clone(&systems));
        let execution = blocking::unblock(move || execute(&library, &systems, command));
        if let Some(ended) = execution.await {
            report(Input::Storage(ended));
        }
    }
}

fn execute(library: &Library, systems: &[SystemId], command: Command) -> Option<Report> {
    Some(match command {
        Command::Measure => match measure(library, systems) {
            Ok(measures) => Report::Measured(measures),
            Err(error) => {
                error!(%error, "cannot measure the console's storage");
                return None;
            }
        },
        Command::RemoveGame { game, id } => Report::GameRemoved {
            game,
            removed: match library.remove(&id) {
                Ok(removed) => {
                    info!(game = %id, removed, "game removed from the console");
                    true
                }
                Err(error) => {
                    error!(game = %id, %error, "cannot remove a game");
                    false
                }
            },
        },
        Command::DeleteSave(save) => Report::SaveDeleted {
            save,
            deleted: match library.delete_save(&save.profile, &save.game) {
                Ok(deleted) => {
                    info!(game = %save.game, profile = %save.profile, deleted, "save deleted");
                    true
                }
                Err(error) => {
                    error!(game = %save.game, profile = %save.profile, %error, "cannot delete a save");
                    false
                }
            },
        },
    })
}

fn measure(library: &Library, systems: &[SystemId]) -> hearth_library::Result<Measures> {
    let installed = library.games()?;
    let played = installed
        .iter()
        .filter(|game| systems.contains(&game.system));
    let games: u64 = played.map(|game| game.size).sum();
    let saves = library.saves()?;
    let saved: u64 = saves.iter().map(|save| save.size).sum();
    let space = library.space()?;
    Ok(Measures {
        space,
        other: space.total.saturating_sub(space.free + games + saved),
        saves,
        profiles: library.profiles()?,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::time::SystemTime;

    use hearth_games::InvalidGameId;

    use super::*;
    use crate::library::tests::{PLAYER, game};

    /// The save of the player's game `index`, which is not on the console.
    pub(crate) fn orphan(index: usize) -> Result<Save, InvalidGameId> {
        let game = game(index)?;
        Ok(Save {
            profile: *PLAYER,
            game: game.id,
            title: Some(game.title),
            installed: false,
            size: 1000,
            written: SystemTime::UNIX_EPOCH,
        })
    }

    /// The measures of a roomy storage that holds `saves`.
    pub(crate) fn measures(saves: Vec<Save>) -> Measures {
        Measures {
            space: Space {
                free: 40_000_000_000,
                total: 64_000_000_000,
            },
            other: 1_000_000,
            saves,
            profiles: Vec::new(),
        }
    }

    #[test]
    fn a_save_outlives_its_game_until_it_is_deleted() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let data = dir.path().join("data");
        let drive = dir.path().join("drive");
        fs::create_dir_all(&data)?;
        fs::create_dir_all(&drive)?;
        fs::write(drive.join("Metroid.gba"), vec![1; 3000])?;
        let library = Library::open(&data, dir.path())?;
        let interrupt = hearth_library::Interrupt::default();
        let found = library.scan(&[drive], &[SystemId::Gba], &interrupt, |_| {})?;
        let found = found.ok_or("interrupted")?;
        library.import(&found.games, &interrupt, |_| {});
        let player = crate::profiles::current(&library)?;
        let id = library.games()?.first().ok_or("no game")?.id;
        let dir = library.create_save_dir(&player.id, &id)?.ok_or("no dir")?;
        fs::write(dir.join("game.sav"), vec![2; 500])?;

        let measured =
            |library: &Library| match execute(library, &[SystemId::Gba], Command::Measure) {
                Some(Report::Measured(measures)) => Ok(measures),
                other => Err(format!("{other:?}")),
            };
        let before = measured(&library)?;
        assert_eq!((before.saves.len(), before.saves[0].size), (1, 500));
        assert!(before.saves[0].installed);
        assert_eq!(before.profiles, [player]);

        let Some(Report::Measured(unplayed)) = execute(&library, &[], Command::Measure) else {
            return Err("not measured".into());
        };
        let used = |space: Space| space.total - space.free;
        assert_eq!(before.other, used(before.space) - 3500);
        assert_eq!(unplayed.other, used(unplayed.space) - 500);

        let removed = execute(
            &library,
            &[SystemId::Gba],
            Command::RemoveGame { game: 7, id },
        );
        let expected = Report::GameRemoved {
            game: 7,
            removed: true,
        };
        assert_eq!(removed, Some(expected));
        let orphans = measured(&library)?.saves;
        assert!(!orphans[0].installed);
        assert_eq!(orphans[0].title.as_deref(), Some("Metroid"));

        let save = SaveId::from(&orphans[0]);
        let deleted = execute(&library, &[SystemId::Gba], Command::DeleteSave(save));
        let expected = Report::SaveDeleted {
            save,
            deleted: true,
        };
        assert_eq!(deleted, Some(expected));
        assert!(measured(&library)?.saves.is_empty());
        Ok(())
    }
}
