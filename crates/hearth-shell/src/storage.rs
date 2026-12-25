//! Measures what fills the console's storage and deletes saves, off the UI
//! thread.

use std::sync::Arc;

use async_channel::Receiver;
use hearth_games::{GameId, ProfileId};
use hearth_library::{Library, Usage};
use tracing::error;

/// What the state asks; [`Report::Measured`] answers each one, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Command {
    Measure,
    /// Deletes what a profile saved of a game that is not on the console.
    DeleteSave {
        profile: ProfileId,
        game: GameId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    SaveNotDeleted,
    /// `None` when the storage could not be read.
    Measured(Option<Usage>),
}

/// Runs the `commands` one at a time.
pub async fn serve<R>(library: Arc<Library>, commands: Receiver<Command>, report: R)
where
    R: Fn(Report) + Clone + Send + 'static,
{
    while let Ok(command) = commands.recv().await {
        let (library, report) = (Arc::clone(&library), report.clone());
        blocking::unblock(move || execute(&library, command, report)).await;
    }
}

fn execute(library: &Library, command: Command, report: impl Fn(Report)) {
    if let Command::DeleteSave { profile, game } = command
        && let Err(error) = library.delete_save(&profile, &game)
    {
        error!(%profile, %game, %error, "cannot delete a save");
        report(Report::SaveNotDeleted);
    }
    let usage = library
        .usage()
        .inspect_err(|error| error!(%error, "cannot measure the console's storage"));
    report(Report::Measured(usage.ok()));
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;
    use std::path::Path;

    use super::*;

    #[test]
    fn a_save_is_measured_then_deleted() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let library = Library::open(
            dir.path(),
            &dir.path().join("catalog"),
            Path::new(hearth_library::DISC_READER),
        )?;
        let profile = library.create_profile("")?.id;
        let game = GameId::from_digest([1; 32]);
        let save = library.create_save_dir(&profile, &game)?.ok_or("no save")?;
        fs::write(save.join("save.0"), [0; 100])?;
        let measure = |command| {
            let reports = RefCell::new(Vec::new());
            execute(&library, command, |report| {
                reports.borrow_mut().push(report)
            });
            match reports.into_inner().as_slice() {
                [Report::Measured(Some(usage))] => Ok(usage.clone()),
                other => Err(format!("{other:?}")),
            }
        };
        let usage = measure(Command::Measure)?;
        assert!(usage.free < usage.total);
        let sizes: Vec<_> = usage.saves.iter().map(|save| save.size).collect();
        assert_eq!(sizes, [100]);
        assert!(
            measure(Command::DeleteSave { profile, game })?
                .saves
                .is_empty()
        );
        Ok(())
    }
}
