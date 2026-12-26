//! Installs the programs of the recipes on the USB drives: what the console has
//! for one, the transfer that asks for it, and the installation, once the
//! transfer has its turn ([ADR 0041](../../../docs/adr/0041-recipes.md)).

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use hearth_library::{
    Carrier, Error, FoundRecipe, Game, InstallProgress, Interrupt, Library, Need, NotInstalled,
    Place, Prospect, Reason, Transfer, TransferFailure, TransferId, TransferProgress,
    TransferRequest,
};
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use crate::importer::{Finds, Found};
use crate::state::{Input, ScanId, TransferStep, TransferStopped};
use crate::transfers::Origin;

/// A recipe that a scan found.
#[derive(Debug, Clone)]
pub struct Find {
    pub found: Arc<Found>,
    /// Its position among the recipes found.
    pub position: usize,
}

impl Find {
    pub fn recipe(&self) -> Option<&FoundRecipe> {
        self.found.contents.recipes.get(self.position)
    }
}

impl PartialEq for Find {
    fn eq(&self, other: &Self) -> bool {
        (self.found.scan, self.position) == (other.found.scan, other.position)
    }
}

impl Eq for Find {}

impl Hash for Find {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (self.found.scan, self.position).hash(state);
    }
}

/// A look at what the console has for a recipe.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Look {
    pub find: Find,
    /// Where its program is to go.
    pub place: Place,
    /// It tells its answer from that of an earlier one, which may come later.
    pub number: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Command {
    Look(Look),
    /// Asks for the transfer that installs its program.
    Ask {
        find: Find,
        /// What the player supplies, by the ids of the recipe.
        files: BTreeMap<String, PathBuf>,
        title: String,
        /// The label of the drive; empty without one.
        drive: String,
        /// Where new programs go.
        place: Place,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// What the console has for the recipe; none when it cannot be read.
    Prospect(Look, Option<Prospect>),
    NotAsked(Find, NotAsked),
    /// Its program refused the files of the player, and said why.
    Refused(TransferId, String),
}

/// Why a program cannot be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotAsked {
    NoRoom,
    /// The drive or the storage cannot be read, or a file has gone.
    Unreadable,
}

/// An installed version of a program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub revision: u64,
    /// When it was installed, which tells it from the same revision with other files.
    pub added: SystemTime,
}

/// What the transfer of a program asks for, as the library keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    /// The id of the recipe.
    pub id: String,
    pub revision: u64,
    /// The SHA-256 of the recipe file.
    pub digest: [u8; 32],
    /// What the player supplies.
    pub files: BTreeMap<String, PathBuf>,
    /// How much of what it needs its drive had, as [`FoundRecipe::brings`] counts it.
    pub brought: usize,
    /// The version that was installed when it was asked for.
    pub replaces: Option<Version>,
}

impl Subject {
    /// None for a transfer that installs no program.
    pub fn of(transfer: &Transfer) -> Option<Self> {
        serde_json::from_str(&transfer.subject).ok()
    }

    pub fn is_in(&self, found: &FoundRecipe) -> bool {
        found.digest == self.digest
    }

    /// Whether a drive has its recipe with as much of what it needs as the one it was asked
    /// from.
    pub fn is_whole_in(&self, found: &FoundRecipe) -> bool {
        self.is_in(found) && found.brings(&self.files) >= self.brought
    }
}

/// Serves commands until the channel closes.
pub async fn serve<R>(library: Arc<Library>, commands: async_channel::Receiver<Command>, report: R)
where
    R: Fn(Input) + Clone + Send + 'static,
{
    while let Ok(command) = commands.recv().await {
        let (library, report) = (Arc::clone(&library), report.clone());
        blocking::unblock(move || report(answer(&library, command))).detach();
    }
}

fn answer(library: &Library, command: Command) -> Input {
    match command {
        Command::Look(look) => {
            let found = look.find.recipe();
            let prospect = found.map(|found| library.prospect(&found.recipe, look.place));
            let prospect = prospect.and_then(|prospect| {
                prospect
                    .inspect_err(|error| error!(%error, "cannot read what the console has"))
                    .ok()
            });
            Input::Recipe(Report::Prospect(look, prospect))
        }
        Command::Ask {
            find,
            files,
            title,
            drive,
            place,
        } => match ask(library, &find, files, title, drive, place) {
            Ok(Some(transfer)) => Input::TransferAdded(transfer),
            Ok(None) => Input::Recipe(Report::NotAsked(find, NotAsked::NoRoom)),
            Err(error) => {
                error!(?error, "cannot ask for a program");
                Input::Recipe(Report::NotAsked(find, NotAsked::Unreadable))
            }
        },
    }
}

/// None when the program does not fit.
fn ask(
    library: &Library,
    find: &Find,
    files: BTreeMap<String, PathBuf>,
    title: String,
    drive: String,
    place: Place,
) -> Result<Option<Transfer>, NotInstalled> {
    let found = find
        .recipe()
        .ok_or(NotInstalled::Failed(Reason::Unreadable))?;
    let (place, sizes) = library.install_sizes(&found.recipe, &files, place)?;
    let installed = library.installed_program(&found.recipe.id)?;
    // Those that the player held back, or that need them, give way.
    let transfers = library.transfers()?;
    let before: Vec<_> = transfers
        .iter()
        .filter(|before| before.hold.is_some())
        .filter(|before| Subject::of(before).is_some_and(|before| before.id == found.recipe.id))
        .map(|before| before.id)
        .collect();
    let subject = Subject {
        id: found.recipe.id.clone(),
        revision: found.recipe.revision,
        digest: found.digest,
        brought: found.brings(&files),
        files,
        replaces: installed.map(|(game, revision)| Version {
            revision,
            added: game.added,
        }),
    };
    let request = TransferRequest {
        title,
        cover: found.read_cover(),
        origin: drive,
        subject: serde_json::to_string(&subject).map_err(|error| Error::Io(error.into()))?,
        carrier: Carrier::Drive,
        resumable: false,
        place,
        size: sizes.copied,
        room: sizes.room,
    };
    Ok(library.add_transfer(&request, &before)?)
}

/// Installs programs from the recipes of the connected drives.
pub struct Recipes<R> {
    library: Arc<Library>,
    finds: Finds,
    report: R,
}

impl<R: Fn(Input)> Recipes<R> {
    pub fn new(library: Arc<Library>, finds: Finds, report: R) -> Self {
        Self {
            library,
            finds,
            report,
        }
    }

    /// What an earlier run installed for `subject`, which was cut before it could tell.
    fn brought(&self, subject: &Subject) -> Option<Game> {
        let installed = self.library.installed_program(&subject.id);
        let (game, revision) = installed
            .inspect_err(|error| error!(%error, "cannot read what the console has"))
            .ok()??;
        let added = game.added;
        let is_new = subject.replaces != Some(Version { revision, added });
        (is_new && revision == subject.revision).then_some(game)
    }

    fn is_away(&self, place: Place) -> bool {
        matches!(self.library.free_space(place), Ok(None))
    }

    /// What stops a transfer whose installation from the drive of `scan` ended without its
    /// program.
    fn end(&self, transfer: &Transfer, scan: ScanId, end: NotInstalled) -> TransferStopped {
        warn!(id = %transfer.id.number(), ?end, "a program is not installed");
        if self.is_away(transfer.place) {
            return TransferStopped::Needs(Need::GamesDrive);
        }
        match end {
            NotInstalled::LacksDownload(_) | NotInstalled::DriveLacksFile(_) => {
                TransferStopped::Needs(Need::Drive)
            }
            NotInstalled::LacksFile(_) => TransferStopped::Needs(Need::OtherFiles),
            NotInstalled::Refused(said) => {
                (self.report)(Input::Recipe(Report::Refused(transfer.id, said)));
                TransferStopped::Needs(Need::OtherFiles)
            }
            NotInstalled::Failed(Reason::Unreadable | Reason::Damaged) if !self.finds.has(scan) => {
                TransferStopped::Needs(Need::Drive)
            }
            NotInstalled::Failed(reason) => TransferStopped::Failed(match reason {
                Reason::Damaged => TransferFailure::DamagedFile,
                Reason::NotEnoughSpace => TransferFailure::NotEnoughSpace,
                Reason::NeedsNewerHearth => TransferFailure::NeedsNewerHearth,
                Reason::Unreadable => TransferFailure::UnreadableDrive,
                _ => TransferFailure::CannotPrepare,
            }),
            NotInstalled::Interrupted(_) | NotInstalled::Library(_) => {
                TransferStopped::Failed(TransferFailure::CannotPrepare)
            }
        }
    }
}

impl<R: Fn(Input) + Send + Sync + 'static> Origin for Recipes<R> {
    fn bring(
        &self,
        transfer: &Transfer,
        interrupt: &Interrupt,
        tell: &dyn Fn(TransferStep),
    ) -> Result<Game, TransferStopped> {
        let Some(subject) = Subject::of(transfer) else {
            error!("a transfer asks for nothing that can be installed");
            return Err(TransferStopped::Failed(TransferFailure::CannotPrepare));
        };
        if let Some(game) = self.brought(&subject) {
            return Ok(game);
        }
        let Some((scan, found)) = self.finds.recipe(&subject) else {
            return Err(TransferStopped::OriginGone);
        };
        let room = transfer.progress.received + transfer.progress.to_write;
        let installed = self.library.install_program(
            &found,
            &subject.files,
            transfer.place,
            interrupt,
            |progress| match progress {
                InstallProgress::Copying { copied, .. } => {
                    tell(TransferStep::Progress(TransferProgress {
                        received: copied,
                        to_write: room.saturating_sub(copied),
                    }));
                }
                InstallProgress::Assembling => tell(TransferStep::Installing),
                InstallProgress::Preparing(_) => {}
            },
        );
        installed
            .inspect(|game| info!(game = %game.id, "a program is installed"))
            .map_err(|end| self.end(transfer, scan, end))
    }

    /// The installation deletes what it wrote when it ends.
    fn discard(&self, _: &Transfer) {}
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs::{self, File};
    use std::io::Write as _;
    use std::path::Path;
    use std::sync::Mutex;

    use hearth_games::SystemId;
    use hearth_library::{DISC_READER, DriveContents, Hold, Parts};
    use hearth_recipe::Recipe;
    use tempfile::TempDir;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use crate::drives::DriveId;

    use super::*;

    type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

    /// The recipe of a game that needs a copy of the player's and takes a patch.
    const QUEST: &str = r#"
format = 1
id = "example-quest"
revision = 2
type = "game"
title = { en = "Example Quest", fr = "Quête exemple" }
version = "1.4"
licence = "GPL-3.0-or-later"
sources = "https://quest.example/sources"
build = "official"
exec = ["{program}/quest", "{file:original}", "{file:patch}"]

[[download]]
url = "https://quest.example/quest.tar"
size = 5
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
kind = "tar"
unpacked = 10

[[file]]
id = "original"
label = "Your copy"
extensions = ["exa"]

[[file]]
id = "patch"
label = "Its patch"
extensions = ["pat"]
optional = true
"#;

    /// A drive with a recipe whose copy is to choose among two, and one that needs
    /// nothing of the player, after the games of `found`.
    pub(crate) fn with_recipes(found: &Found) -> Result<Arc<Found>> {
        let files = QUEST.find("[[file]]").ok_or("no file")?;
        let app = QUEST[..files]
            .replace("example-quest", "example-films")
            .replace("Example Quest", "Example Films")
            .replace(", \"{file:original}\", \"{file:patch}\"", "")
            .replace("\"game\"", "\"app\"");
        let drive = Path::new("/run/media/drive");
        let recipe = |position, text: &str, offered| {
            Ok::<_, hearth_recipe::RecipeError>(FoundRecipe {
                path: drive.join("quest.hearth-recipe"),
                digest: [position; 32],
                recipe: Recipe::parse(text)?,
                parts: Parts {
                    downloads: vec![vec![drive.join("quest.tar")]],
                    offered,
                },
            })
        };
        let copies = vec![drive.join("Quest.exa"), drive.join("Quest 2.exa")];
        Ok(Arc::new(Found {
            scan: found.scan,
            contents: DriveContents {
                recipes: vec![
                    recipe(1, QUEST, vec![copies, Vec::new()])?,
                    recipe(2, &app, Vec::new())?,
                ],
                ..found.contents.clone()
            },
        }))
    }
    /// A library, and drives with the recipe `example-notes`, whose only download is the
    /// file "notes".
    struct Place {
        dir: TempDir,
        library: Arc<Library>,
    }

    impl Place {
        fn new() -> Result<Self> {
            let dir = tempfile::tempdir()?;
            let library = Library::open(
                &dir.path().join("library"),
                &dir.path().join("catalog"),
                Path::new(DISC_READER),
            )?;
            Ok(Self {
                dir,
                library: Arc::new(library),
            })
        }

        fn drive(&self) -> PathBuf {
            self.dir.path().join("drive")
        }

        /// Reads the drive, on which the recipe has this version.
        fn found(&self, version: &str) -> Result<Arc<Found>> {
            let drive = self.drive();
            fs::create_dir_all(&drive)?;
            fs::write(drive.join("notes"), "quest")?;
            fs::write(drive.join("one.pat"), "one")?;
            fs::write(drive.join("two.pat"), "two")?;
            let recipe = format!(
                r#"
format = 1
id = "example-notes"
revision = 1
type = "app"
title = "Example Notes"
version = "{version}"
licence = "MIT"
sources = "https://notes.example/sources"
build = "official"
exec = ["{{program}}/notes"]

[[download]]
url = "https://notes.example/notes"
size = 5
sha256 = "ac1a1c7143cb2199eb400993a5db42bc2f6d98f6769bb696d04b48d84c68a56f"
kind = "file"
name = "notes"

[[file]]
id = "patch"
label = "Its patch"
extensions = ["pat"]
optional = true
"#
            );
            let file = File::create(drive.join("notes.hearth-recipe"))?;
            let mut archive = ZipWriter::new(file);
            archive.start_file("recipe.toml", SimpleFileOptions::default())?;
            archive.write_all(recipe.as_bytes())?;
            archive.finish()?;
            let contents = self
                .library
                .scan(&[drive], &[SystemId::Native], &Interrupt::new(), |_| {})?
                .ok_or("interrupted")?;
            assert_eq!(contents.recipes.len(), 1);
            Ok(Arc::new(Found {
                scan: ScanId(0),
                contents,
            }))
        }

        fn ask(&self, found: &Arc<Found>, patch: &str) -> Result<Transfer> {
            let find = Find {
                found: Arc::clone(found),
                position: 0,
            };
            let files = BTreeMap::from([("patch".to_owned(), self.drive().join(patch))]);
            let asked = ask(
                &self.library,
                &find,
                files,
                "Example Notes".to_owned(),
                "A drive".to_owned(),
                hearth_library::Place::Console,
            );
            let asked = asked.map_err(|error| format!("{error:?}"))?;
            Ok(asked.ok_or("no room")?)
        }

        fn bring(
            &self,
            transfer: &Transfer,
            drives: &[&Arc<Found>],
        ) -> std::result::Result<Game, TransferStopped> {
            let drives = (0..).map(DriveId).zip(drives.iter().copied().cloned());
            let recipes = Recipes::new(Arc::clone(&self.library), Finds::of(drives), |_| {});
            recipes.bring(transfer, &Interrupt::new(), &|_| {})
        }

        fn patch(&self) -> Result<String> {
            let (game, _) = self
                .library
                .installed_program("example-notes")?
                .ok_or("not installed")?;
            let files = game.files.ok_or("its drive is away")?;
            let content = files.content_dir.ok_or("no directory")?;
            Ok(fs::read_to_string(content.join("files/given/patch.pat"))?)
        }
    }

    #[test]
    fn a_run_cut_after_its_program_was_installed_needs_no_drive() -> Result {
        let place = Place::new()?;
        let found = place.found("1.0")?;
        let first = place.ask(&found, "one.pat")?;
        assert_eq!(place.bring(&first, &[]), Err(TransferStopped::OriginGone));
        let game = place
            .bring(&first, &[&found])
            .map_err(|stopped| format!("{stopped:?}"))?;
        assert_eq!(place.bring(&first, &[]), Ok(game));
        Ok(())
    }

    #[test]
    fn the_same_revision_is_installed_again_with_other_files() -> Result {
        let place = Place::new()?;
        let found = place.found("1.0")?;
        let first = place.ask(&found, "one.pat")?;
        assert!(place.bring(&first, &[&found]).is_ok());
        assert_eq!(place.patch()?, "one");

        let second = place.ask(&found, "two.pat")?;
        assert_eq!(place.bring(&second, &[]), Err(TransferStopped::OriginGone));
        assert!(place.bring(&second, &[&found]).is_ok());
        assert_eq!(place.patch()?, "two");
        Ok(())
    }

    #[test]
    fn only_the_recipe_that_was_asked_for_is_installed() -> Result {
        let place = Place::new()?;
        let asked = place.found("1.0")?;
        let transfer = place.ask(&asked, "one.pat")?;
        let other = place.found("1.1")?;
        let gone = Err(TransferStopped::OriginGone);
        assert_eq!(place.bring(&transfer, &[&other]), gone);
        Ok(())
    }

    #[test]
    fn a_drive_with_all_that_a_program_needs_comes_first() -> Result {
        let place = Place::new()?;
        let whole = place.found("1.0")?;
        let transfer = place.ask(&whole, "one.pat")?;
        let mut contents = whole.contents.clone();
        contents.recipes[0].parts.downloads = vec![Vec::new()];
        let lacking = Arc::new(Found {
            scan: ScanId(1),
            contents,
        });
        let needs = Err(TransferStopped::Needs(Need::Drive));
        assert_eq!(place.bring(&transfer, &[&lacking]), needs);
        assert!(place.bring(&transfer, &[&lacking, &whole]).is_ok());
        Ok(())
    }

    #[test]
    fn a_file_chosen_from_a_drive_that_is_not_there_waits_for_it() -> Result {
        let place = Place::new()?;
        let whole = place.found("1.0")?;
        let transfer = place.ask(&whole, "one.pat")?;
        let mut contents = whole.contents.clone();
        contents.recipes[0].parts.offered = vec![Vec::new()];
        let scan = ScanId(1);
        let lacking = Arc::new(Found { scan, contents });
        let needs = Err(TransferStopped::Needs(Need::Drive));
        assert_eq!(place.bring(&transfer, &[&lacking]), needs);
        assert!(!lacking.has_origin_of(&transfer));
        assert!(whole.has_origin_of(&transfer));
        Ok(())
    }

    #[test]
    fn a_program_asked_for_again_replaces_what_the_player_held_back() -> Result {
        let place = Place::new()?;
        let found = place.found("1.0")?;
        let held = place.ask(&found, "one.pat")?;
        let hold = Some(Hold::Needs(Need::OtherFiles));
        place
            .library
            .record_transfer(held.id, Carrier::Drive, hold)?;
        let again = place.ask(&found, "two.pat")?;
        assert_eq!(place.library.transfers()?, [again]);
        Ok(())
    }

    #[test]
    fn what_the_program_says_of_the_files_it_refuses_is_told() -> Result {
        let place = Place::new()?;
        let found = place.found("1.0")?;
        let transfer = place.ask(&found, "one.pat")?;
        let told = Mutex::new(Vec::new());
        let report = |input| {
            if let Ok(mut told) = told.lock() {
                told.push(input);
            }
        };
        let drives = [(DriveId(0), Arc::clone(&found))];
        let recipes = Recipes::new(Arc::clone(&place.library), Finds::of(drives), report);
        let end = |end| recipes.end(&transfer, found.scan, end);

        let refused = NotInstalled::Refused("Not this copy".to_owned());
        let other_files = TransferStopped::Needs(Need::OtherFiles);
        assert_eq!(end(refused), other_files);
        let lacks = NotInstalled::LacksFile("patch".to_owned());
        assert_eq!(end(lacks), other_files);
        let unreadable = NotInstalled::Failed(Reason::Unreadable);
        let failure = TransferFailure::UnreadableDrive;
        assert_eq!(end(unreadable), TransferStopped::Failed(failure));
        let unreadable = NotInstalled::Failed(Reason::Unreadable);
        assert_eq!(
            recipes.end(&transfer, ScanId(7), unreadable),
            TransferStopped::Needs(Need::Drive),
            "another drive took its place"
        );
        let told = told.into_inner()?;
        let said = Report::Refused(transfer.id, "Not this copy".to_owned());
        assert_eq!(told, [Input::Recipe(said)]);
        Ok(())
    }
}
