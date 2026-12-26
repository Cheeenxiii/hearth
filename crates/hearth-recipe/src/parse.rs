//! Reading `recipe.toml`, and refusing one that breaks the format; its checks also serve
//! [`crate::index`].

use std::collections::{BTreeMap, HashSet};
use std::num::NonZeroU64;

use hearth_games::{Position, is_storable};
use serde::Deserialize;
use serde::de::Error as _;
use toml_parser::Source;
use toml_parser::lexer::{Token, TokenKind};

use crate::command::{Part, Setting, Template};
use crate::text::line_fault;
use crate::{
    Action, ArchiveFormat, Build, Content, Download, Kind, Layer, LayerPath, Licence, Marks,
    Offered, Place, PlayerFile, Publisher, RECIPE, Recipe, Shared, Text, Words,
};

/// The format this version reads, of a recipe and of an index.
const FORMAT: i64 = 1;

const ID_LIMIT: usize = 64;

/// Most inline tables in one another; the formats have two.
const NESTING_LIMIT: usize = 2;

/// Most buttons that an action presses together.
const COMBINATION_LIMIT: usize = 4;

/// Why a recipe, or an index of recipes, is refused. The sentences are for its author.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum RecipeError {
    #[error("format {0} needs a newer Hearth")]
    NewerFormat(i64),
    #[error("{0} cannot be read: {1}")]
    Syntax(&'static str, String),
    #[error("{0}")]
    Invalid(String),
}

/// Most downloads of a recipe, and most files that it asks of the player.
const PARTS_LIMIT: usize = 32;

pub(crate) type Result<T> = std::result::Result<T, RecipeError>;

pub(crate) fn invalid(message: impl Into<String>) -> RecipeError {
    RecipeError::Invalid(message.into())
}

pub(crate) fn need(holds: bool, message: impl FnOnce() -> String) -> Result<()> {
    if holds {
        Ok(())
    } else {
        Err(invalid(message()))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    id: String,
    revision: NonZeroU64,
    #[serde(rename = "type")]
    kind: RawKind,
    title: Text,
    version: String,
    cover: Option<String>,
    #[serde(default)]
    network: bool,
    #[serde(default)]
    drives: bool,
    keyboard: Option<RawKeyboard>,
    licence: String,
    sources: String,
    build: RawBuild,
    builder: Option<String>,
    exec: Vec<String>,
    download: Vec<RawDownload>,
    #[serde(default)]
    file: Vec<RawFile>,
    prepare: Option<RawPrepare>,
    #[serde(default)]
    environment: BTreeMap<String, String>,
    marks: Option<Marks>,
    #[serde(default)]
    action: Vec<RawAction>,
    #[serde(default)]
    settings: BTreeMap<String, BTreeMap<String, String>>,
    shared: Option<RawShared>,
    #[serde(default)]
    saves: RawSaves,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum RawKind {
    Game,
    App,
}

impl From<RawKind> for Kind {
    fn from(kind: RawKind) -> Self {
        match kind {
            RawKind::Game => Self::Game,
            RawKind::App => Self::App,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum RawKeyboard {
    OnRequest,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawBuild {
    Official,
    Rebuilt,
    Modified,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDownload {
    url: String,
    size: NonZeroU64,
    sha256: String,
    kind: RawDownloadKind,
    unpacked: Option<NonZeroU64>,
    root: Option<String>,
    inner: Option<String>,
    into: Option<String>,
    name: Option<String>,
    executable: Option<bool>,
    from: Option<String>,
    licence: Option<String>,
    sources: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawDownloadKind {
    Tar,
    Zip,
    AppImage,
    File,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    id: String,
    label: Text,
    names: Option<Vec<String>>,
    extensions: Option<Vec<String>>,
    folder_with: Option<String>,
    #[serde(default)]
    optional: bool,
    place: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPrepare {
    exec: Vec<String>,
    space: NonZeroU64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAction {
    name: Text,
    sends: Vec<Position>,
    at: Option<Position>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawShared {
    id: String,
    title: Text,
    place: String,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSaves {
    local: Vec<String>,
}

impl Recipe {
    /// Reads the text of a `recipe.toml`.
    pub fn parse(text: &str) -> Result<Self> {
        Raw::deserialize(table(RECIPE, text)?)
            .map_err(|error| RecipeError::Syntax(RECIPE, error.to_string()))?
            .check()
    }
}

/// Reads a TOML text from anywhere. The parser limits the inline tables in one another, and
/// the parts of a key, but not what they make together: a few kilobytes can nest thousands of
/// tables, too deep for the stack of a thread. It also goes on after a bracket that closes
/// nothing, with the tables still open.
pub fn read_toml(text: &str) -> std::result::Result<toml::Table, toml::de::Error> {
    let mut open = Vec::new();
    let mut tables = 0;
    let refused = |token: &Token, reason| {
        let line = 1 + text[..token.span().start()].matches('\n').count();
        toml::de::Error::custom(format!("line {line}: {reason}"))
    };
    for token in Source::new(text).lex() {
        let opening = match token.kind() {
            bracket @ (TokenKind::LeftCurlyBracket | TokenKind::LeftSquareBracket) => {
                open.push(bracket);
                tables += usize::from(bracket == TokenKind::LeftCurlyBracket);
                if tables > NESTING_LIMIT {
                    return Err(refused(&token, "too many tables in one another"));
                }
                continue;
            }
            TokenKind::RightCurlyBracket => TokenKind::LeftCurlyBracket,
            TokenKind::RightSquareBracket => TokenKind::LeftSquareBracket,
            _ => continue,
        };
        if open.pop() != Some(opening) {
            return Err(refused(&token, "a bracket closes nothing"));
        }
        tables -= usize::from(opening == TokenKind::LeftCurlyBracket);
    }
    toml::from_str(text)
}

/// What the text of the file `name` says beside its format, which this version reads.
pub(crate) fn table(name: &'static str, text: &str) -> Result<toml::Table> {
    let mut table: toml::Table =
        read_toml(text).map_err(|error| RecipeError::Syntax(name, error.to_string()))?;
    match table.remove("format").and_then(|value| value.as_integer()) {
        Some(FORMAT) => Ok(table),
        Some(format) if format > FORMAT => Err(RecipeError::NewerFormat(format)),
        _ => Err(invalid(format!("the format is not {FORMAT}"))),
    }
}

impl Raw {
    fn check(self) -> Result<Recipe> {
        let kind = self.kind.into();
        let is_app = kind == Kind::App;
        need(is_app || !self.drives, || "drives is for apps".into())?;
        need(is_app || self.keyboard.is_none(), || {
            "keyboard is for apps".into()
        })?;
        need(
            !is_app || (self.marks.is_none() && self.action.is_empty()),
            || "marks and actions are for games".into(),
        )?;
        let downloads = numbered("download", self.download, RawDownload::check)?;
        need(!downloads.is_empty(), || "there is no download".into())?;
        let files = numbered("file", self.file, RawFile::check)?;
        need(downloads.len().max(files.len()) <= PARTS_LIMIT, || {
            format!("there are over {PARTS_LIMIT} downloads or files")
        })?;
        unique(files.iter().map(|file| &file.id), "two files have the id")?;
        apart(
            files
                .iter()
                .flat_map(places)
                .map(|place| format!("{}/{}", place.layer.as_str(), place.path.to_lowercase())),
            "two of the player's files go to",
        )?;
        apart(
            downloads.iter().filter_map(single_file),
            "two downloads bring the file",
        )?;

        let has_app_image = downloads.iter().any(Download::is_app_image);
        let scope = Scope {
            files: &files,
            is_app,
            drives: self.drives,
        };
        let exec = scope.exec("exec", self.exec, true)?;
        let (prepare, preparation_space) = match self.prepare {
            Some(RawPrepare { exec, space }) => (
                Some(scope.exec("prepare.exec", exec, false)?),
                Some(space.get()),
            ),
            None => (None, None),
        };
        let mut environment = BTreeMap::new();
        for (name, value) in self.environment {
            need(
                is_variable(&name) && !is_reserved(&name, has_app_image),
                || format!("a recipe cannot set {name:?}"),
            )?;
            let value = scope.template(&format!("environment.{name}"), &value, true)?;
            environment.insert(name, value);
        }

        let shared = self.shared.map(RawShared::check).transpose()?;
        let local = self
            .saves
            .local
            .iter()
            .map(|path| {
                layer_path(path)
                    .filter(|path| !path.path.is_empty())
                    .ok_or_else(|| invalid(format!("saves.local has a bad path: {path:?}")))
            })
            .collect::<Result<_>>()?;
        let recipe = Recipe {
            id: id("id", self.id)?,
            revision: self.revision.get(),
            kind,
            title: text("title", self.title)?,
            version: line("version", self.version)?,
            cover: self.cover.map(|name| path("cover", name)).transpose()?,
            network: self.network,
            drives: self.drives,
            keyboard_on_request: self.keyboard.is_some(),
            licence: licence("licence", &self.licence)?,
            sources: https("sources", self.sources)?,
            build: build(self.build, self.builder)?,
            downloads,
            files,
            preparation_space,
            marks: self.marks,
            actions: actions(self.action)?,
            shared,
            local,
            exec,
            prepare,
            environment,
            words: words(self.settings, is_app)?,
        };
        for file in &recipe.files {
            need(
                !places(file).iter().any(|place| recipe.meets_shared(place)),
                || format!("the file {} is in the way of shared.place", file.id),
            )?;
        }
        Ok(recipe)
    }
}

impl Recipe {
    /// Whether a file at `path` would be in the directory of the shared data, which only the
    /// program fills, or in its way.
    pub fn meets_shared(&self, path: &LayerPath) -> bool {
        let is_within = |inner: &str, outer: &str| {
            inner
                .strip_prefix(outer)
                .is_some_and(|below| below.is_empty() || below.starts_with('/'))
        };
        path.layer == Layer::Home
            && self.shared.as_ref().is_some_and(|shared| {
                is_within(&path.path, &shared.place) || is_within(&shared.place, &path.path)
            })
    }
}

/// Where a file of the player's may go, for one with a place.
fn places(file: &PlayerFile) -> Vec<LayerPath> {
    match (&file.place, &file.offered) {
        (None, _) => Vec::new(),
        (Some(Place::In(directory)), Offered::Names(names)) => names
            .iter()
            .map(|name| LayerPath {
                layer: directory.layer,
                path: below(Some(&directory.path), name),
            })
            .collect(),
        (Some(Place::At(place) | Place::In(place)), _) => vec![place.clone()],
    }
}

/// Where a download of one file goes in the directory of the program.
fn single_file(download: &Download) -> Option<String> {
    match &download.content {
        Content::File { name, .. } => Some(below(download.into.as_deref(), name)),
        Content::Archive { .. } => None,
    }
}

fn below(directory: Option<&str>, name: &str) -> String {
    match directory {
        None | Some("") => name.to_owned(),
        Some(directory) => format!("{directory}/{name}"),
    }
}

/// Checks each table of a list, naming it by its position in the messages.
pub(crate) fn numbered<R, T>(
    name: &str,
    raw: Vec<R>,
    check: impl Fn(R, &str) -> Result<T>,
) -> Result<Vec<T>> {
    raw.into_iter()
        .zip(1..)
        .map(|(raw, number)| check(raw, &format!("{name} {number}")))
        .collect()
}

pub(crate) fn unique<T: Eq + std::hash::Hash + std::fmt::Debug>(
    values: impl IntoIterator<Item = T>,
    message: &str,
) -> Result<()> {
    let mut seen = HashSet::new();
    for value in values {
        need(!seen.contains(&value), || format!("{message} {value:?}"))?;
        seen.insert(value);
    }
    Ok(())
}

/// Refuses two files at one path, and one that would have to be the directory of another.
fn apart(paths: impl IntoIterator<Item = String>, message: &str) -> Result<()> {
    let paths: Vec<_> = paths.into_iter().collect();
    unique(&paths, message)?;
    let known: HashSet<_> = paths.iter().map(String::as_str).collect();
    let taken = paths.iter().find_map(|path| {
        path.match_indices('/')
            .map(|(end, _)| &path[..end])
            .find(|directory| known.contains(directory))
    });
    need(taken.is_none(), || {
        format!("{message} {:?}", taken.unwrap_or_default())
    })
}

pub(crate) fn id(at: &str, id: String) -> Result<String> {
    let valid = (1..=ID_LIMIT).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    need(valid, || {
        format!("{at} is not 1 to {ID_LIMIT} lowercase letters, digits and hyphens: {id:?}")
    })?;
    Ok(id)
}

pub(crate) fn text(at: &str, text: Text) -> Result<Text> {
    match text.fault() {
        None => Ok(text),
        Some(fault) => Err(invalid(format!("{at} {fault}"))),
    }
}

pub(crate) fn line(at: &str, line: String) -> Result<String> {
    match line_fault(&line) {
        None => Ok(line),
        Some(fault) => Err(invalid(format!("{at} {fault}"))),
    }
}

pub(crate) fn path(at: &str, path: String) -> Result<String> {
    need(is_storable(&path), || {
        format!("{at} is not a plain relative path: {path:?}")
    })?;
    Ok(path)
}

fn name(at: &str, name: String) -> Result<String> {
    need(is_storable(&name) && !name.contains('/'), || {
        format!("{at} is not the name of a file: {name:?}")
    })?;
    Ok(name)
}

/// `home/<path>` or `program/<path>`, or either directory alone, ended by its `/`.
fn layer_path(path: &str) -> Option<LayerPath> {
    let (layer, path) = path.split_once('/')?;
    let layer = [Layer::Program, Layer::Home]
        .into_iter()
        .find(|known| known.as_str() == layer)?;
    (path.is_empty() || is_storable(path)).then(|| LayerPath {
        layer,
        path: path.to_owned(),
    })
}

fn https(at: &str, address: String) -> Result<String> {
    let host = address
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .unwrap_or_default();
    let valid = !host.contains('@')
        && host.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '[')
        && address.bytes().all(|byte| byte.is_ascii_graphic());
    need(valid, || {
        format!("{at} is not an https address: {address:?}")
    })?;
    Ok(address)
}

fn licence(at: &str, expression: &str) -> Result<Licence> {
    Licence::parse(expression)
        .ok_or_else(|| invalid(format!("{at} is not an SPDX expression: {expression:?}")))
}

fn build(build: RawBuild, builder: Option<String>) -> Result<Build> {
    let builder = builder
        .map(|builder| line("builder", builder))
        .transpose()?;
    match (build, builder) {
        (RawBuild::Official, None) => Ok(Build::Official),
        (RawBuild::Rebuilt, Some(builder)) => Ok(Build::Rebuilt { builder }),
        (RawBuild::Modified, Some(builder)) => Ok(Build::Modified { builder }),
        (RawBuild::Official, Some(_)) => Err(invalid("an official build has no builder")),
        (_, None) => Err(invalid("a build that is not official needs its builder")),
    }
}

impl Download {
    pub(crate) fn is_app_image(&self) -> bool {
        matches!(
            self.content,
            Content::Archive {
                format: ArchiveFormat::AppImage,
                ..
            } | Content::Archive { inner: Some(_), .. }
        )
    }
}

impl RawDownload {
    fn check(self, at: &str) -> Result<Download> {
        let refuse = |given: bool, key: &str| {
            need(!given, || {
                format!("{at} has {key}, which its kind does not take")
            })
        };
        let format = match self.kind {
            RawDownloadKind::Tar => Some(ArchiveFormat::Tar),
            RawDownloadKind::Zip => Some(ArchiveFormat::Zip),
            RawDownloadKind::AppImage => Some(ArchiveFormat::AppImage),
            RawDownloadKind::File => None,
        };
        let content = match format {
            None => {
                refuse(self.unpacked.is_some(), "unpacked")?;
                refuse(self.root.is_some(), "root")?;
                refuse(self.inner.is_some(), "inner")?;
                let given = self
                    .name
                    .ok_or_else(|| invalid(format!("{at} is one file and needs a name")))?;
                Content::File {
                    name: name(&format!("{at}, name"), given)?,
                    executable: self.executable.unwrap_or(false),
                }
            }
            Some(format) => {
                refuse(self.name.is_some(), "name")?;
                refuse(self.executable.is_some(), "executable")?;
                if format == ArchiveFormat::AppImage {
                    refuse(self.inner.is_some(), "inner")?;
                }
                let unpacked = self
                    .unpacked
                    .ok_or_else(|| invalid(format!("{at} is an archive and needs unpacked")))?;
                let plain = |key: &str, value: Option<String>| {
                    value
                        .map(|value| path(&format!("{at}, {key}"), value))
                        .transpose()
                };
                Content::Archive {
                    format,
                    unpacked: unpacked.get(),
                    inner: plain("inner", self.inner)?,
                    root: plain("root", self.root)?,
                }
            }
        };
        let publisher = match (self.from, self.licence, self.sources) {
            (None, None, None) => None,
            (Some(from), Some(expression), Some(sources)) => Some(Publisher {
                name: line(&format!("{at}, from"), from)?,
                licence: licence(&format!("{at}, licence"), &expression)?,
                sources: https(&format!("{at}, sources"), sources)?,
            }),
            _ => {
                return Err(invalid(format!(
                    "{at} needs all of from, licence and sources, or none"
                )));
            }
        };
        Ok(Download {
            sha256: digest(&self.sha256)
                .ok_or_else(|| invalid(format!("{at}, sha256 is not 64 hexadecimal digits")))?,
            url: https(&format!("{at}, url"), self.url)?,
            size: self.size.get(),
            content,
            into: self
                .into
                .map(|into| path(&format!("{at}, into"), into))
                .transpose()?,
            publisher,
        })
    }
}

pub(crate) fn digest(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut digest = [0; 32];
    for (at, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * at..2 * at + 2)?, 16).ok()?;
    }
    Some(digest)
}

impl RawFile {
    fn check(self, at: &str) -> Result<PlayerFile> {
        let offered = match (self.names, self.extensions, self.folder_with) {
            (Some(names), None, None) => {
                need(!names.is_empty(), || format!("{at}, names is empty"))?;
                let names = names
                    .into_iter()
                    .map(|one| name(&format!("{at}, names"), one))
                    .collect::<Result<_>>()?;
                Offered::Names(names)
            }
            (None, Some(extensions), None) => {
                need(!extensions.is_empty(), || {
                    format!("{at}, extensions is empty")
                })?;
                for extension in &extensions {
                    let valid = !extension.is_empty()
                        && extension
                            .bytes()
                            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
                    need(valid, || {
                        format!(
                            "{at}, extensions has one that is not lowercase letters and digits: \
                             {extension:?}"
                        )
                    })?;
                }
                Offered::Extensions(extensions)
            }
            (None, None, Some(file)) => {
                Offered::FolderWith(name(&format!("{at}, folder_with"), file)?)
            }
            _ => {
                return Err(invalid(format!(
                    "{at} needs one of names, extensions and folder_with"
                )));
            }
        };
        let place = self
            .place
            .map(|place| file_place(at, &place, &offered))
            .transpose()?;
        Ok(PlayerFile {
            id: id(&format!("{at}, id"), self.id)?,
            label: text(&format!("{at}, label"), self.label)?,
            offered,
            optional: self.optional,
            place,
        })
    }
}

fn file_place(at: &str, place: &str, offered: &Offered) -> Result<Place> {
    let bad = || {
        invalid(format!(
            "{at}, place is not a path under home/ or program/: {place:?}"
        ))
    };
    if let Some(at_path) = layer_path(place).filter(|path| !path.path.is_empty()) {
        return Ok(Place::At(at_path));
    }
    let directory = place.strip_suffix('/').ok_or_else(bad)?;
    let directory = layer_path(directory)
        .or_else(|| layer_path(place))
        .ok_or_else(bad)?;
    need(matches!(offered, Offered::Names(_)), || {
        format!("{at}, place is a directory, which goes with names")
    })?;
    Ok(Place::In(directory))
}

impl RawShared {
    fn check(self) -> Result<Shared> {
        let place = layer_path(&self.place)
            .filter(|place| place.layer == Layer::Home && !place.path.is_empty())
            .ok_or_else(|| {
                invalid(format!(
                    "shared.place is not a path under home/: {:?}",
                    self.place
                ))
            })?;
        Ok(Shared {
            id: id("shared.id", self.id)?,
            title: text("shared.title", self.title)?,
            place: place.path,
        })
    }
}

fn actions(raw: Vec<RawAction>) -> Result<Vec<Action>> {
    let actions = numbered("action", raw, |action, at| {
        let count = action.sends.len();
        need((1..=COMBINATION_LIMIT).contains(&count), || {
            format!("{at}, sends is not one to {COMBINATION_LIMIT} buttons")
        })?;
        unique(&action.sends, &format!("{at}, sends has twice the button"))?;
        Ok(Action {
            name: text(&format!("{at}, name"), action.name)?,
            sends: action.sends,
            at: action.at,
        })
    })?;
    let sorted = |action: &Action| {
        let mut sends = action.sends.clone();
        sends.sort_unstable();
        sends
    };
    unique(actions.iter().map(sorted), "two actions send")?;
    unique(
        actions.iter().filter_map(|action| action.at),
        "two actions are at",
    )?;
    Ok(actions)
}

fn words(
    raw: BTreeMap<String, BTreeMap<String, String>>,
    is_app: bool,
) -> Result<BTreeMap<Setting, Words>> {
    raw.into_iter()
        .map(|(name, mut by_value)| {
            let setting = Setting::parse(&name)
                .filter(|&setting| setting != Setting::Player && (is_app || !setting.is_for_apps()))
                .ok_or_else(|| invalid(format!("there is no setting {name:?} to translate")))?;
            let other = by_value.remove("other").ok_or_else(|| {
                invalid(format!("settings.{name} lacks other, for any other value"))
            })?;
            need(
                !by_value
                    .values()
                    .chain([&other])
                    .any(|word| word.contains('\0')),
                || format!("settings.{name} has a null character"),
            )?;
            Ok((setting, Words { by_value, other }))
        })
        .collect()
}

/// What the placeholders of a recipe may name.
struct Scope<'a> {
    files: &'a [PlayerFile],
    is_app: bool,
    drives: bool,
}

impl Scope<'_> {
    /// Reads a command line; `starts` for the one that starts the program.
    fn exec(&self, at: &str, exec: Vec<String>, starts: bool) -> Result<Vec<Template>> {
        let program = exec
            .first()
            .and_then(|first| first.strip_prefix("{program}/"))
            .is_some_and(|path| is_storable(path) && !path.contains(['{', '}']));
        need(program, || {
            format!("{at} does not start with a program below {{program}}")
        })?;
        exec.iter()
            .map(|argument| {
                let template = self.template(at, argument, starts)?;
                // A name such as `--help` would be an option, also after an empty word.
                let parts = template.parts();
                let starts_with_name = parts.contains(&Part::Setting(Setting::Player))
                    && matches!(parts.first(), Some(Part::Setting(_)));
                need(!starts_with_name, || {
                    format!("{at} has an argument that may start with the player's name")
                })?;
                Ok(template)
            })
            .collect()
    }

    fn template(&self, at: &str, value: &str, starts: bool) -> Result<Template> {
        need(!value.contains('\0'), || {
            format!("{at} has a null character")
        })?;
        let template = Template::parse(value).map_err(|fault| invalid(format!("{at} {fault}")))?;
        for part in template.parts() {
            match part {
                Part::Text(_) | Part::Program | Part::Home => {}
                Part::Drives => need(starts && self.drives, || {
                    format!("{at} has {{drives}}, which it is not given")
                })?,
                Part::File(id) => {
                    let known = self.files.iter().find(|file| file.id == *id);
                    need(known.is_some_and(|file| file.place.is_none()), || {
                        format!("{at} names {id:?}, which is not a file without a place")
                    })?;
                }
                Part::Setting(setting) => {
                    need(starts, || {
                        format!("{at} has a setting, and is the same for every player")
                    })?;
                    need(self.is_app || !setting.is_for_apps(), || {
                        format!("{at} has a setting that only apps are given")
                    })?;
                }
            }
        }
        Ok(template)
    }
}

fn is_variable(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Whether Hearth, or the service manager, sets the variable.
fn is_reserved(name: &str, has_app_image: bool) -> bool {
    const NAMES: &[&str] = &[
        "CACHE_DIRECTORY",
        "CONFIGURATION_DIRECTORY",
        "CREDENTIALS_DIRECTORY",
        "HOME",
        "INVOCATION_ID",
        "JOURNAL_STREAM",
        "LANG",
        "LOGS_DIRECTORY",
        "MAINPID",
        "MANAGERPID",
        "MEMORY_PRESSURE_WATCH",
        "MEMORY_PRESSURE_WRITE",
        "NOTIFY_SOCKET",
        "PIDFILE",
        "RUNTIME_DIRECTORY",
        "SDL_JOYSTICK_DISABLE_UDEV",
        "STATE_DIRECTORY",
        "WAYLAND_DISPLAY",
    ];
    const PREFIXES: &[&str] = &["HEARTH_", "LISTEN_", "SYSTEMD_", "WATCHDOG_", "XDG_"];
    NAMES.contains(&name)
        || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
        || (has_app_image && name == "APPDIR")
}
