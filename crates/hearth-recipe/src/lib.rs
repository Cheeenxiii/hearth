//! Recipes of native games and apps (`protocols/recipe.md`): where a program is published,
//! how to start it and which files the player supplies.
//!
//! [`Recipe::parse`] reads `recipe.toml` and checks all that can be told from it alone. What
//! an archive holds beside it, and what the downloads bring, is for whoever installs it. [`Index::parse`]
//! reads the list of those that one place publishes.

mod command;
mod index;
mod licence;
mod parse;
mod text;

use std::collections::BTreeMap;

use hearth_games::Position;

pub use command::{Command, FILES, HOME, PROGRAM, SettingValues};
use command::{Setting, Template};
pub use index::{INDEX, INDEX_LIMIT, Index, Listed};
pub use licence::Licence;
pub use parse::RecipeError;
pub use text::Text;

/// The name of the recipe itself in its archive.
pub const RECIPE: &str = "recipe.toml";

/// A recipe, as its `recipe.toml` describes it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Recipe {
    pub id: String,
    /// Grows with each change of the recipe.
    pub revision: u64,
    pub kind: Kind,
    pub title: Text,
    /// Of the program, as its project writes it.
    pub version: String,
    /// The name of the cover in the archive of the recipe.
    pub cover: Option<String>,
    pub network: bool,
    pub drives: bool,
    /// Whether the program can be used, and quit, by touch alone.
    pub touch: bool,
    /// Whether the program opens the on-screen keyboard itself.
    pub keyboard_on_request: bool,
    pub licence: Licence,
    /// Where the sources of the program are.
    pub sources: String,
    pub build: Build,
    pub downloads: Vec<Download>,
    /// What the player supplies.
    pub files: Vec<PlayerFile>,
    /// The bytes that the preparation writes at most, for a recipe with one.
    pub preparation_space: Option<u64>,
    /// The marks of the buttons the game shows.
    pub marks: Option<Marks>,
    pub actions: Vec<Action>,
    pub shared: Option<Shared>,
    /// What a program keeps for one console alone, among what it writes.
    pub local: Vec<LayerPath>,
    exec: Vec<Template>,
    prepare: Option<Vec<Template>>,
    environment: BTreeMap<String, Template>,
    words: BTreeMap<Setting, Words>,
}

impl Recipe {
    /// What in the recipe says that it is Hearth's own, which only Hearth's may: an id that
    /// starts with `hearth-`, or the name of who built or published a part of it.
    pub fn claim_to_be_hearths(&self) -> Option<&str> {
        let builder = match &self.build {
            Build::Official => None,
            Build::Rebuilt { builder } | Build::Modified { builder } => Some(builder),
        };
        let publishers = self
            .downloads
            .iter()
            .filter_map(|download| Some(&download.publisher.as_ref()?.name));
        self.ids()
            .find(|id| is_id_of_hearth(id))
            .or_else(|| {
                builder
                    .into_iter()
                    .chain(publishers)
                    .find(|name| is_named_hearth(name))
            })
            .map(String::as_str)
    }

    /// Whether every id in the recipe is one that only Hearth's own have.
    pub fn has_ids_of_hearth(&self) -> bool {
        self.ids().all(|id| is_id_of_hearth(id))
    }

    fn ids(&self) -> impl Iterator<Item = &String> {
        [&self.id]
            .into_iter()
            .chain(self.shared.as_ref().map(|shared| &shared.id))
    }
}

/// Whether an id is one of those that only Hearth's own recipes have.
fn is_id_of_hearth(id: &str) -> bool {
    id.starts_with("hearth-")
}

/// Whether a name has the word "Hearth" for whoever reads it.
fn is_named_hearth(name: &str) -> bool {
    name.replace(text::is_ignorable, "")
        .to_lowercase()
        .contains("hearth")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Game,
    App,
}

impl Kind {
    /// Its name in a recipe.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::App => "app",
        }
    }
}

/// Who built the program, according to the recipe.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Build {
    /// Its project.
    Official,
    /// Someone else, from the sources of the project as they are.
    Rebuilt { builder: String },
    /// Someone else, from sources they changed.
    Modified { builder: String },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Download {
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
    pub content: Content,
    /// The directory of the program that it goes in, rather than the program's own.
    pub into: Option<String>,
    /// Who publishes it, when it is not a part of what its project publishes.
    pub publisher: Option<Publisher>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Content {
    /// One file, kept as it is under `name`.
    File { name: String, executable: bool },
    Archive {
        format: ArchiveFormat,
        /// Bytes it takes at most once unpacked.
        unpacked: u64,
        /// The AppImage in the archive that is unpacked in its place.
        inner: Option<String>,
        /// The directory whose content is taken, rather than all that was unpacked.
        root: Option<String>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArchiveFormat {
    Tar,
    Zip,
    AppImage,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Publisher {
    pub name: String,
    pub licence: Licence,
    pub sources: String,
}

/// A file, or a folder, that the player supplies.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlayerFile {
    pub id: String,
    pub label: Text,
    pub offered: Offered,
    pub optional: bool,
    /// Where the program looks for it, when it takes no argument.
    pub place: Option<Place>,
}

/// What the player is offered for a [`PlayerFile`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Offered {
    /// The files with one of these names, whatever their case.
    Names(Vec<String>),
    /// The files with one of these extensions, in lowercase.
    Extensions(Vec<String>),
    /// The folders that directly hold a file of this name, whatever its case.
    FolderWith(String),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Place {
    At(LayerPath),
    /// In this directory, under the name that the recipe spells; the directory of the
    /// program or of its home when the path is empty.
    In(LayerPath),
}

/// A path below one of the two directories a program writes in.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LayerPath {
    pub layer: Layer,
    pub path: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Program,
    Home,
}

impl Layer {
    /// The name of its directory, in a recipe and on the console.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Program => "program",
            Self::Home => "home",
        }
    }
}

/// The family of controllers whose button marks a game shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Marks {
    Xbox,
    PlayStation,
    Nintendo,
}

/// Something the player does in a game with buttons.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Action {
    pub name: Text,
    /// What the game receives: one button, or several pressed together.
    pub sends: Vec<Position>,
    /// The button it is on at first, when it is not the one it sends.
    pub at: Option<Position>,
}

/// Data that a player's games of one series have in common.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shared {
    pub id: String,
    pub title: Text,
    /// Below the home directory.
    pub place: String,
}

/// The program's words for the values of a setting.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Words {
    by_value: BTreeMap<String, String>,
    /// For any other value.
    other: String,
}
