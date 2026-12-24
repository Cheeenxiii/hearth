//! Reading `index.toml`, the list of the recipes that one place publishes.

use std::num::NonZeroU64;

use serde::Deserialize;

use crate::parse::{
    RecipeError, Result, digest, id, invalid, line, need, numbered, path, table, text, unique,
};
use crate::{Kind, Text, is_id_of_hearth, is_named_hearth};

/// The name of an index in the directory it describes.
pub const INDEX: &str = "index.toml";

/// The format this version reads.
const FORMAT: i64 = 1;

/// Largest index, in bytes.
pub const INDEX_LIMIT: u64 = 1024 * 1024;

/// Recipes that one place publishes, as its `index.toml` describes them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Index {
    /// Of who publishes it, as the player reads it.
    pub name: String,
    /// Grows with each version of the list of Hearth's own apps, which alone has one.
    pub number: Option<u64>,
    pub recipes: Vec<Listed>,
}

/// A recipe in an [`Index`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Listed {
    pub id: String,
    pub title: Text,
    pub kind: Kind,
    pub revision: u64,
    /// The path of its file from the directory of the index.
    pub file: String,
    /// Of its file, in bytes.
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIndex {
    name: String,
    number: Option<NonZeroU64>,
    #[serde(default)]
    recipe: Vec<RawListed>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawListed {
    id: String,
    title: Text,
    #[serde(rename = "type")]
    kind: RawListedKind,
    revision: NonZeroU64,
    file: String,
    size: NonZeroU64,
    sha256: String,
}

/// What a place may publish.
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum RawListedKind {
    Game,
    App,
    /// One that this Hearth does not know: the rest of the index still holds.
    #[serde(other)]
    Unknown,
}

impl RawListedKind {
    fn known(self) -> Option<Kind> {
        match self {
            Self::Game => Some(Kind::Game),
            Self::App => Some(Kind::App),
            Self::Unknown => None,
        }
    }
}

impl Index {
    /// Reads the text of an `index.toml`, but for the recipes of a type that this Hearth does
    /// not know. One with a number holds Hearth's own apps and no game, and one without bears
    /// no name of Hearth's
    /// ([ADR 0052](../../../docs/adr/0052-hearths-own-apps.md)). Whether Hearth published it
    /// is for its signature to tell.
    pub fn parse(text: &str) -> Result<Self> {
        need(text.len() as u64 <= INDEX_LIMIT, || {
            format!("{INDEX} is over {INDEX_LIMIT} bytes")
        })?;
        let (_, table) = table(INDEX, FORMAT, text)?;
        let raw = RawIndex::deserialize(table)
            .map_err(|error| RecipeError::Syntax(INDEX, error.to_string()))?;
        unique(
            raw.recipe.iter().map(|recipe| &recipe.id),
            "two recipes have the id",
        )?;
        raw.check_owner()?;
        let recipes = numbered("recipe", raw.recipe, RawListed::check)?;
        Ok(Self {
            name: line("name", raw.name)?,
            number: raw.number.map(NonZeroU64::get),
            recipes: recipes.into_iter().flatten().collect(),
        })
    }
}

impl RawIndex {
    fn check_owner(&self) -> Result<()> {
        let is_hearths = self.number.is_some();
        need(is_hearths || !is_named_hearth(&self.name), || {
            format!("only Hearth's own list may bear its name: {:?}", self.name)
        })?;
        for recipe in &self.recipe {
            need(is_id_of_hearth(&recipe.id) == is_hearths, || {
                format!(
                    "ids that start with hearth- are those of the numbered list, and of no \
                     other: {:?}",
                    recipe.id
                )
            })?;
            let is_game = matches!(recipe.kind, RawListedKind::Game);
            need(!is_hearths || !is_game, || {
                format!("the numbered list is for apps: {:?}", recipe.id)
            })?;
        }
        Ok(())
    }
}

impl RawListed {
    /// None for one of an unknown type.
    fn check(self, at: &str) -> Result<Option<Listed>> {
        let id = id(&format!("{at}, id"), self.id)?;
        let title = text(&format!("{at}, title"), self.title)?;
        let file = path(&format!("{at}, file"), self.file)?;
        let sha256 = digest(&self.sha256)
            .ok_or_else(|| invalid(format!("{at}, sha256 is not 64 hexadecimal digits")))?;
        Ok(self.kind.known().map(|kind| Listed {
            id,
            title,
            kind,
            revision: self.revision.get(),
            file,
            size: self.size.get(),
            sha256,
        }))
    }
}
