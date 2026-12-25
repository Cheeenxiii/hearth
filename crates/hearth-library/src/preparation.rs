//! The preparation of the player's files by the program that a recipe installs
//! ([ADR 0041](../../../docs/adr/0041-recipes.md#installing)).

use std::fs;
use std::path::Path;

use hearth_games::is_bidi_format;
use tracing::warn;

use crate::interrupt::Interrupt;
use crate::library::SETUP_DIR;
use crate::limits::{ENTRIES_LIMIT, Limits};
use crate::places::Place;
use crate::programs::NotInstalled;
use crate::scan::Reason;
use crate::tree::Unreadable;

/// Where the preparation writes, in [`SETUP_DIR`]: the layers of the program, and a cache that is not kept.
const WRITTEN: &[&str] = &["home", "program", "cache"];

/// Has programs prepare the player's files, apart from the console.
pub trait Preparer: Send + Sync {
    /// Runs the preparation of the recipe `content`, over what is installed in
    /// `content_dir`, to its end, and calls `progress` with how far it says it is, in
    /// thousandths. Looks at `is_stopped` every tenth of a second, and ends once it is true.
    fn prepare(
        &self,
        content: &Path,
        content_dir: &Path,
        progress: &mut dyn FnMut(u32),
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), PreparationFailed>;
}

/// Why the player's files are not prepared. What was written is worth nothing.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum PreparationFailed {
    /// The program refused them, and this is the end of what it said.
    Refused(String),
    /// It could not run, or was ended.
    Failed,
}

/// Prepares the player's files with the recipe `content`, which may write `space` bytes in
/// `content_dir`, which is in `place`.
pub(crate) fn prepare(
    preparer: &dyn Preparer,
    content: &Path,
    place: Place,
    content_dir: &Path,
    space: u64,
    interrupt: &Interrupt,
    progress: &mut dyn FnMut(u32),
) -> Result<(), NotInstalled> {
    let setup = content_dir.join(SETUP_DIR);
    fs::create_dir(&setup)?;
    let limits = Limits::new(
        place,
        &setup,
        WRITTEN,
        space,
        ENTRIES_LIMIT,
        Unreadable::Fail,
        interrupt,
    );
    let outcome = preparer.prepare(content, content_dir, progress, &|| limits.are_passed());
    limits.check_end()?;
    match outcome {
        Err(PreparationFailed::Refused(output)) => Err(NotInstalled::Refused(
            output.chars().filter(|&c| !is_bidi_format(c)).collect(),
        )),
        Ok(()) if limits.hold() => Ok(()),
        _ => {
            warn!(recipe = %content.display(), "the preparation of the player's files failed");
            Err(NotInstalled::Failed(Reason::NotInstalled))
        }
    }
}
