//! The engines that the player brings
//! ([ADR 0020](../../../docs/adr/0020-offline-first-and-player-engines.md#player-engines)).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use toml::Table;

use crate::manifest::{Arg, Manifest, ManifestError, RefusedManifest, command_line, is_engine_id};
use crate::names::{is_bidi_format, is_storable};
use crate::system::SystemId;
use crate::{Engine, Engines};

/// The manifest of a player engine, in its directory.
pub const ENGINE_MANIFEST: &str = "engine.toml";

/// The version of the format that this version of Hearth reads.
const FORMAT: i64 = 1;

/// The keys that only the manifest of a player engine has, beside `format`.
const OWN_KEYS: [&str; 5] = ["id", "name", "network", "import_dir", "system"];

/// Longest id of a player engine, in bytes.
const ID_LIMIT: usize = 32;

/// Longest name of a player engine or of a system it declares, in characters.
const NAME_LIMIT: usize = 60;

/// Longest extension of the files of a declared system, in bytes.
const EXTENSION_LIMIT: usize = 16;

/// Where the console keeps the engines that the player brought.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlayerEngineDirs {
    /// Absolute directory that holds each engine in a directory named by its id.
    pub engines: PathBuf,
    /// Absolute directory that holds what each engine keeps, in the same way.
    pub data: PathBuf,
}

/// What an engine that the player brought says of itself.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PlayerEngine {
    name: String,
    dir: String,
    data_dir: String,
    import_dir: Option<PathBuf>,
    systems: Vec<DeclaredConsole>,
}

/// A system that Hearth does not know, as a player engine declares it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeclaredConsole {
    pub system: SystemId,
    pub name: String,
    /// The extensions of its games, lowercase.
    pub extensions: Vec<String>,
}

impl PlayerEngine {
    /// The name shown to the player.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Absolute directory of the engine's own files.
    pub fn dir(&self) -> &str {
        &self.dir
    }

    /// Absolute directory of what the engine keeps, whatever the game.
    pub fn data_dir(&self) -> &str {
        &self.data_dir
    }

    /// Where the engine wants the files that the player imports for it, below
    /// [`data_dir`](Self::data_dir). The engine writes there: a component may be a link.
    pub fn import_dir(&self) -> Option<&Path> {
        self.import_dir.as_deref()
    }

    /// The systems it declares.
    pub fn systems(&self) -> &[DeclaredConsole] {
        &self.systems
    }
}

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum PlayerEngineError {
    #[error("made for a newer version of Hearth")]
    NeedsNewerHearth,
    #[error("the id is longer than {ID_LIMIT} characters")]
    LongId,
    #[error("{0:?} is not the id of its directory")]
    Misplaced(String),
    #[error("{0:?} is the id of an engine of Hearth")]
    ReservedId(String),
    #[error("{0:?} is not a name: 1 to {NAME_LIMIT} characters, none of which is hidden")]
    InvalidName(String),
    #[error("an engine with a network is not supported yet")]
    Network,
    #[error("import_dir is not a plain relative path")]
    InvalidImportDir,
    #[error("only an engine of Hearth can have {0}")]
    ReservedKey(&'static str),
    #[error("only an engine of Hearth can run {0}")]
    ReservedSystem(SystemId),
    #[error("system {0} is listed and has no table, or the reverse")]
    UndeclaredSystem(String),
    #[error("{0:?} is not an extension: 1 to {EXTENSION_LIMIT} lowercase letters and digits")]
    InvalidExtension(String),
    #[error("system {0} has no extension, or one twice")]
    Extensions(SystemId),
    #[error("Hearth has another use for the extension {0:?}")]
    ReservedExtension(String),
    #[error("the extension {extension:?} is also declared by engine {other}")]
    ExtensionDeclaredTwice { extension: String, other: String },
    #[error("the program is not in {{engine_dir}}")]
    ProgramOutside,
    #[error("the argument {0:?} has a brace without its other")]
    UnbalancedBrace(String),
    #[error("the argument {0:?} starts with the name of the player, which could be an option")]
    PlayerFirst(String),
}

/// The keys that only the manifest of a player engine has.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnKeys {
    id: String,
    name: String,
    #[serde(default)]
    network: bool,
    import_dir: Option<String>,
    #[serde(default)]
    system: HashMap<String, SystemTable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SystemTable {
    name: String,
    extensions: Vec<String>,
}

impl Engine {
    /// Parses the manifest of an engine that the player brings, which is in `dirs` once
    /// installed. `known_extensions` are those the library has a use for.
    pub fn parse_player(
        manifest: &str,
        dirs: &PlayerEngineDirs,
        known_extensions: &[&str],
    ) -> Result<Self, ManifestError> {
        let mut table: Table =
            toml::from_str(manifest).map_err(|error| ManifestError::Syntax(error.to_string()))?;
        match table
            .remove("format")
            .and_then(|format| format.as_integer())
        {
            Some(FORMAT) => {}
            Some(format) if format > FORMAT => {
                return Err(PlayerEngineError::NeedsNewerHearth.into());
            }
            _ => return Err(ManifestError::Syntax(format!("format is not {FORMAT}"))),
        }
        let own: Table = OWN_KEYS
            .into_iter()
            .filter_map(|key| table.remove_entry(key))
            .collect();
        let own: OwnKeys = read(own)?;
        let manifest: Manifest = read(table)?;

        if !is_engine_id(&own.id) {
            return Err(ManifestError::InvalidId(own.id));
        }
        if own.id.len() > ID_LIMIT {
            return Err(PlayerEngineError::LongId.into());
        }
        if own.network {
            return Err(PlayerEngineError::Network.into());
        }
        for (key, value) in [
            ("install", &manifest.install),
            ("prepare", &manifest.prepare),
        ] {
            if value.is_some() {
                return Err(PlayerEngineError::ReservedKey(key).into());
            }
        }
        let import_dir = own
            .import_dir
            .map(|dir| match is_storable(&dir) {
                true => Ok(PathBuf::from(dir)),
                false => Err(PlayerEngineError::InvalidImportDir),
            })
            .transpose()?;
        let systems = manifest.systems()?;
        if systems.contains(&SystemId::Native) {
            return Err(PlayerEngineError::ReservedSystem(SystemId::Native).into());
        }
        let player = PlayerEngine {
            name: name(own.name)?,
            dir: directory(&dirs.engines, &own.id)?,
            data_dir: directory(&dirs.data, &own.id)?,
            import_dir,
            systems: declared(&systems, own.system, known_extensions)?,
        };
        let command = command(manifest.exec.clone(), &player)?;
        Self::new(&own.id, manifest, systems, command, Some(player))
    }
}

fn read<T: DeserializeOwned>(table: Table) -> Result<T, ManifestError> {
    table
        .try_into()
        .map_err(|error| ManifestError::Syntax(error.to_string()))
}

fn directory(parent: &Path, id: &str) -> Result<String, ManifestError> {
    let dir = parent.join(id);
    dir.to_str()
        .map(str::to_owned)
        .ok_or_else(|| ManifestError::Unreadable(format!("{} is not UTF-8", dir.display())))
}

fn name(name: String) -> Result<String, PlayerEngineError> {
    let is_plain = !name.trim().is_empty()
        && name.trim() == name
        && name.chars().count() <= NAME_LIMIT
        && !name.chars().any(|c| c.is_control() || is_bidi_format(c));
    if is_plain {
        Ok(name)
    } else {
        Err(PlayerEngineError::InvalidName(name))
    }
}

/// The systems among `listed` that Hearth does not know, each with its table of `tables`.
fn declared(
    listed: &[SystemId],
    mut tables: HashMap<String, SystemTable>,
    known_extensions: &[&str],
) -> Result<Vec<DeclaredConsole>, PlayerEngineError> {
    let mut systems = Vec::new();
    let mut extensions = HashSet::new();
    for &system in listed.iter().filter(|system| system.is_declared()) {
        let table = tables
            .remove(system.as_str())
            .ok_or_else(|| PlayerEngineError::UndeclaredSystem(system.to_string()))?;
        if table.extensions.is_empty() {
            return Err(PlayerEngineError::Extensions(system));
        }
        for extension in &table.extensions {
            let is_valid = (1..=EXTENSION_LIMIT).contains(&extension.len())
                && extension
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
            if !is_valid {
                return Err(PlayerEngineError::InvalidExtension(extension.clone()));
            }
            if known_extensions.contains(&extension.as_str()) {
                return Err(PlayerEngineError::ReservedExtension(extension.clone()));
            }
            if !extensions.insert(extension.clone()) {
                return Err(PlayerEngineError::Extensions(system));
            }
        }
        systems.push(DeclaredConsole {
            system,
            name: name(table.name)?,
            extensions: table.extensions,
        });
    }
    match tables.into_keys().next() {
        Some(unlisted) => Err(PlayerEngineError::UndeclaredSystem(unlisted)),
        None => Ok(systems),
    }
}

/// The program of `exec`, which is one of the engine's own files, and its arguments.
fn command(exec: Vec<String>, player: &PlayerEngine) -> Result<(String, Vec<Arg>), ManifestError> {
    let mut exec = exec;
    let program = exec.first_mut().ok_or(ManifestError::EmptyExec)?;
    let path = program
        .strip_prefix("{engine_dir}/")
        .filter(|path| is_storable(path) && !path.contains(['{', '}']))
        .ok_or(PlayerEngineError::ProgramOutside)?;
    *program = format!("{}/{path}", player.dir);
    command_line(exec, |arg| argument(arg, player))
}

/// An argument whose placeholders, unlike those of Hearth's own engines, can be a part of it.
fn argument(text: String, player: &PlayerEngine) -> Result<Arg, ManifestError> {
    let unbalanced = || PlayerEngineError::UnbalancedBrace(text.clone());
    let mut parts = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find(['{', '}']) {
        let (before, placeholder) = rest.split_at(start);
        if !before.is_empty() {
            parts.push(Arg::Literal(before.to_owned()));
        }
        let end = placeholder.find('}').ok_or_else(unbalanced)?;
        let (placeholder, after) = placeholder.split_at(end + 1);
        if !placeholder.starts_with('{') {
            return Err(unbalanced().into());
        }
        parts.push(match placeholder {
            "{engine_dir}" => Arg::Literal(player.dir.clone()),
            "{engine_data}" => Arg::Literal(player.data_dir.clone()),
            _ => Arg::parse(placeholder.to_owned())?,
        });
        rest = after;
    }
    if !rest.is_empty() || parts.is_empty() {
        parts.push(Arg::Literal(rest.to_owned()));
    }
    if parts.first() == Some(&Arg::Player) {
        return Err(PlayerEngineError::PlayerFirst(text).into());
    }
    Ok(match parts.len() {
        1 => parts.remove(0),
        _ => Arg::Joined(parts),
    })
}

/// The engines that the player brought, and those the player chose for the systems that
/// several run.
#[derive(Clone, Default, Debug)]
pub struct PlayerEngines {
    /// By id.
    engines: Vec<Engine>,
    chosen: HashMap<SystemId, String>,
    refused: Vec<RefusedManifest>,
}

impl PlayerEngines {
    /// Loads the engines installed in `dirs`, beside `shipped`, those of the image. `chosen`
    /// has the id of the engine that the player wants for a system. An engine whose manifest
    /// cannot be used is refused and logged; the others load. There are none while the
    /// directory of the engines is missing.
    pub fn load(
        dirs: &PlayerEngineDirs,
        shipped: &Engines,
        known_extensions: &[&str],
        chosen: HashMap<SystemId, String>,
    ) -> io::Result<Self> {
        let entries = match fs::read_dir(&dirs.engines) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut parsed = Vec::new();
        let mut refused = Vec::new();
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path().join(ENGINE_MANIFEST);
            let engine = fs::read_to_string(&path)
                .map_err(|error| ManifestError::Unreadable(error.to_string()))
                .and_then(|manifest| Engine::parse_player(&manifest, dirs, known_extensions));
            let error = match engine {
                Ok(engine) if engine.id() != id => {
                    PlayerEngineError::Misplaced(engine.id().to_owned()).into()
                }
                Ok(engine) if shipped.has_engine(&id) => {
                    PlayerEngineError::ReservedId(engine.id().to_owned()).into()
                }
                Ok(engine) => {
                    parsed.push((path, engine));
                    continue;
                }
                Err(error) => error,
            };
            refused.push(RefusedManifest { path, error });
        }
        parsed.sort_by(|(a, _), (b, _)| a.cmp(b));
        let conflicts: Vec<_> = parsed
            .iter()
            .map(|(_, engine)| {
                parsed
                    .iter()
                    .filter(|(_, other)| other.id() != engine.id())
                    .find_map(|(_, other)| conflict(engine, other))
            })
            .collect();
        let mut engines = Vec::new();
        for ((path, engine), conflict) in parsed.into_iter().zip(conflicts) {
            match conflict {
                Some(error) => refused.push(RefusedManifest { path, error }),
                None => engines.push(engine),
            }
        }
        refused.sort_by(|a, b| a.path.cmp(&b.path));
        for manifest in &refused {
            tracing::warn!(path = %manifest.path.display(), "player engine refused: {}", manifest.error);
        }
        Ok(Self {
            engines,
            chosen,
            refused,
        })
    }

    /// The engines accepted, by id.
    pub fn engines(&self) -> &[Engine] {
        &self.engines
    }

    /// The manifests refused at load time, by path.
    pub fn refused(&self) -> &[RefusedManifest] {
        &self.refused
    }

    pub(crate) fn chosen_for(&self, system: SystemId) -> Option<&Engine> {
        let id = self.chosen.get(&system)?;
        self.running(system).find(|engine| engine.id() == id)
    }

    pub(crate) fn first_for(&self, system: SystemId) -> Option<&Engine> {
        self.running(system).next()
    }

    fn running(&self, system: SystemId) -> impl Iterator<Item = &Engine> {
        self.engines
            .iter()
            .filter(move |engine| engine.systems().contains(&system))
    }

    /// The systems that the engines declare.
    pub(crate) fn declared_systems(&self) -> impl Iterator<Item = SystemId> {
        self.engines
            .iter()
            .filter_map(Engine::player)
            .flat_map(|player| &player.systems)
            .map(|console| console.system)
    }
}

/// Why `engine` and `other` cannot both be loaded: a system or an extension that both declare.
fn conflict(engine: &Engine, other: &Engine) -> Option<ManifestError> {
    let theirs = other.player()?.systems();
    engine.player()?.systems().iter().find_map(|console| {
        if theirs.iter().any(|their| their.system == console.system) {
            return Some(ManifestError::SystemClaimedTwice {
                system: console.system,
                other: other.id().to_owned(),
            });
        }
        let extension = console.extensions.iter().find(|extension| {
            theirs
                .iter()
                .any(|their| their.extensions.contains(extension))
        })?;
        Some(
            PlayerEngineError::ExtensionDeclaredTwice {
                extension: extension.clone(),
                other: other.id().to_owned(),
            }
            .into(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Control, Placeholders};
    use crate::{ButtonMarks, ControllerHints, PictureSettings, ProgramSettings};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const EXAMPLE: &str = r#"
format = 1
id = "example-runner"
name = "Example Runner"
control = "none"
import_dir = "user/files"
systems = ["x-example", "gba"]
exec = ["{engine_dir}/bin/runner", "--data={engine_data}/state", "--saves", "{save_dir}", "--name={player}", "{content}"]

[system.x-example]
name = "Example System"
extensions = ["exa", "ex2"]
"#;

    const KNOWN: [&str; 2] = ["gba", "zip"];

    fn dirs(root: &Path) -> PlayerEngineDirs {
        PlayerEngineDirs {
            engines: root.join("engines"),
            data: root.join("engine-data"),
        }
    }

    fn parse(manifest: &str) -> Result<Engine, ManifestError> {
        Engine::parse_player(manifest, &dirs(Path::new("/data")), &KNOWN)
    }

    /// The error of the example with `from` replaced by `to`.
    fn refusal(from: &str, to: &str) -> Result<ManifestError, String> {
        if !EXAMPLE.contains(from) {
            return Err(format!("the example lacks {from:?}"));
        }
        match parse(&EXAMPLE.replacen(from, to, 1)) {
            Err(error) => Ok(error),
            Ok(_) => Err(format!("accepted with {to:?}")),
        }
    }

    #[test]
    fn reads_the_example() -> TestResult {
        let system: SystemId = "x-example".parse()?;
        let engine = parse(EXAMPLE)?;
        assert_eq!(engine.id(), "example-runner");
        assert_eq!(engine.systems(), [system, SystemId::Gba]);
        assert_eq!(engine.control(), Control::None);
        assert_eq!(engine.program(), "/data/engines/example-runner/bin/runner");
        let player = engine.player().ok_or("not a player engine")?;
        assert_eq!(player.name(), "Example Runner");
        assert_eq!(player.dir(), "/data/engines/example-runner");
        assert_eq!(player.data_dir(), "/data/engine-data/example-runner");
        assert_eq!(player.import_dir(), Some(Path::new("user/files")));
        assert_eq!(
            player.systems(),
            [DeclaredConsole {
                system,
                name: "Example System".to_owned(),
                extensions: vec!["exa".to_owned(), "ex2".to_owned()],
            }]
        );
        let command = engine.command(&Placeholders {
            system,
            content: "/games/a {system}.exa",
            files: "/games",
            installed: false,
            save_dir: "/saves/a",
            picture: PictureSettings::default(),
            vibration: true,
            gpu_power: None,
            gpu: None,
            vulkan: None,
            program: &ProgramSettings {
                language: "fr",
                interface_size: "large",
                reduced_motion: false,
                controller: ControllerHints {
                    marks: ButtonMarks::Xbox,
                    confirms_right: false,
                },
                player: "{content}".to_owned(),
            },
        });
        assert_eq!(
            command,
            [
                "/data/engines/example-runner/bin/runner",
                "--data=/data/engine-data/example-runner/state",
                "--saves",
                "/saves/a",
                "--name={content}",
                "/games/a {system}.exa",
            ]
        );
        Ok(())
    }

    #[test]
    fn an_engine_serves_the_control_interface_unless_it_says_otherwise() -> TestResult {
        let engine = parse(&EXAMPLE.replace("control = \"none\"\n", ""))?;
        assert_eq!(engine.control(), Control::Game1);
        Ok(())
    }

    #[test]
    fn a_later_format_needs_a_newer_hearth() -> TestResult {
        assert_eq!(
            refusal("format = 1", "format = 2\nunheard-of = true")?,
            PlayerEngineError::NeedsNewerHearth.into()
        );
        for other in ["", "format = 0", "format = \"1\""] {
            assert!(matches!(
                refusal("format = 1", other)?,
                ManifestError::Syntax(_)
            ));
        }
        Ok(())
    }

    #[test]
    fn refuses_what_a_player_engine_cannot_be() -> TestResult {
        let long_id = "a".repeat(33);
        let long_name = "a".repeat(61);
        let cases = [
            (
                "example-runner",
                long_id.as_str(),
                PlayerEngineError::LongId,
            ),
            (
                "control = \"none\"",
                "network = true",
                PlayerEngineError::Network,
            ),
            (
                "control = \"none\"",
                "install = [\"/bin/sh\"]",
                PlayerEngineError::ReservedKey("install"),
            ),
            (
                "control = \"none\"",
                "prepare = [\"/bin/sh\"]",
                PlayerEngineError::ReservedKey("prepare"),
            ),
            (
                "\"gba\"",
                "\"native\"",
                PlayerEngineError::ReservedSystem(SystemId::Native),
            ),
            ("user/files", "../a", PlayerEngineError::InvalidImportDir),
            ("user/files", "/a", PlayerEngineError::InvalidImportDir),
            (
                "Example Runner",
                &long_name,
                PlayerEngineError::InvalidName(long_name.clone()),
            ),
            (
                "Example Runner",
                " a",
                PlayerEngineError::InvalidName(" a".to_owned()),
            ),
            (
                "Example System",
                "",
                PlayerEngineError::InvalidName(String::new()),
            ),
            (
                "[system.x-example]",
                "[system.x-other]",
                PlayerEngineError::UndeclaredSystem("x-example".to_owned()),
            ),
            (
                "\"x-example\", ",
                "",
                PlayerEngineError::UndeclaredSystem("x-example".to_owned()),
            ),
            (
                "\"exa\"",
                "\"zip\"",
                PlayerEngineError::ReservedExtension("zip".to_owned()),
            ),
            (
                "\"exa\"",
                "\"EXA\"",
                PlayerEngineError::InvalidExtension("EXA".to_owned()),
            ),
            (
                "\"exa\"",
                "\"ex2\"",
                PlayerEngineError::Extensions("x-example".parse()?),
            ),
            (
                "[\"exa\", \"ex2\"]",
                "[]",
                PlayerEngineError::Extensions("x-example".parse()?),
            ),
        ];
        for (from, to, error) in cases {
            assert_eq!(refusal(from, to)?, error.into(), "{to}");
        }
        assert_eq!(
            refusal("example-runner", "a/b")?,
            ManifestError::InvalidId("a/b".to_owned())
        );
        assert_eq!(
            refusal(
                "[system.x-example]",
                "[saves.gba]\nmedia = [\"battery-ram\"]\nresume_points = false\n[system.x-example]"
            )?,
            ManifestError::SavesWithoutControl
        );
        Ok(())
    }

    #[test]
    fn refuses_unknown_keys_wherever_they_are() -> TestResult {
        for (from, to) in [
            ("control", "controls"),
            ("[system.x-example]", "[system.x-example]\nscreens = 2"),
        ] {
            assert!(
                matches!(refusal(from, to)?, ManifestError::Syntax(_)),
                "{to}"
            );
        }
        Ok(())
    }

    #[test]
    fn the_program_is_one_of_the_engines_files() -> TestResult {
        for program in [
            "/usr/bin/sh",
            "bin/runner",
            "{engine_data}/runner",
            "{engine_dir}",
            "{engine_dir}/../other/runner",
            "{engine_dir}/{player}",
        ] {
            assert_eq!(
                refusal("{engine_dir}/bin/runner", program)?,
                PlayerEngineError::ProgramOutside.into(),
                "{program}"
            );
        }
        Ok(())
    }

    #[test]
    fn refuses_arguments_that_cannot_be_filled() -> TestResult {
        for argument in ["{content", "content}", "a}{content}"] {
            assert_eq!(
                refusal("{content}", argument)?,
                PlayerEngineError::UnbalancedBrace(argument.to_owned()).into()
            );
        }
        assert_eq!(
            refusal("{content}", "--x={unheard-of}")?,
            ManifestError::UnknownPlaceholder("{unheard-of}".to_owned())
        );
        for argument in ["{player}", "{player}.txt"] {
            assert_eq!(
                refusal("--name={player}", argument)?,
                PlayerEngineError::PlayerFirst(argument.to_owned()).into()
            );
        }
        Ok(())
    }

    /// An engine for the systems `x-<name>` and `gba`, whose games end with `extension`.
    fn install(dirs: &PlayerEngineDirs, id: &str, name: &str, extension: &str) -> io::Result<()> {
        let dir = dirs.engines.join(id);
        fs::create_dir_all(&dir)?;
        fs::write(
            dir.join(ENGINE_MANIFEST),
            format!(
                "format = 1\nid = \"{id}\"\nname = \"{id}\"\nsystems = [\"x-{name}\", \"gba\"]\n\
                 exec = [\"{{engine_dir}}/run\"]\n\
                 [system.x-{name}]\nname = \"{name}\"\nextensions = [\"{extension}\"]\n"
            ),
        )
    }

    fn shipped() -> Result<Engines, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        for (id, system) in [("mgba", "gba"), ("mesen", "nes")] {
            let manifest = format!("systems = [\"{system}\"]\nexec = [\"/usr/bin/{id}\"]\n");
            fs::write(dir.path().join(format!("{id}.toml")), manifest)?;
        }
        Ok(Engines::load(dir.path())?)
    }

    #[test]
    fn an_engine_of_the_player_runs_a_known_system_only_when_chosen() -> TestResult {
        let root = tempfile::tempdir()?;
        let dirs = dirs(root.path());
        install(&dirs, "one", "a", "exa")?;
        install(&dirs, "two", "b", "exb")?;
        let id = |engines: &Engines, system: SystemId| {
            engines
                .for_system(system)
                .map(|engine| engine.id().to_owned())
        };
        for (chosen, runs) in [
            (None, "mgba"),
            (Some("two"), "two"),
            (Some("removed"), "mgba"),
        ] {
            let shipped = shipped()?;
            let chosen = chosen.map(|id| (SystemId::Gba, id.to_owned()));
            let player =
                PlayerEngines::load(&dirs, &shipped, &KNOWN, chosen.into_iter().collect())?;
            let engines = shipped.with_player_engines(player);
            assert_eq!(id(&engines, SystemId::Gba).as_deref(), Some(runs));
            let own = engines.shipped_for(SystemId::Gba).map(Engine::id);
            assert_eq!(own, Some("mgba"));
            assert_eq!(id(&engines, SystemId::Nes).as_deref(), Some("mesen"));
            assert_eq!(id(&engines, "x-a".parse()?).as_deref(), Some("one"));
            assert_eq!(id(&engines, "x-c".parse()?), None);
            let systems: Vec<_> = engines.systems().map(|system| system.to_string()).collect();
            assert_eq!(systems, ["gba", "nes", "x-a", "x-b"]);
        }
        Ok(())
    }

    #[test]
    fn engines_that_cannot_be_told_apart_are_all_refused() -> TestResult {
        let root = tempfile::tempdir()?;
        let dirs = dirs(root.path());
        install(&dirs, "alone", "alone", "exc")?;
        install(&dirs, "extension-1", "a", "exa")?;
        install(&dirs, "extension-2", "b", "exa")?;
        install(&dirs, "system-1", "c", "exd")?;
        install(&dirs, "system-2", "c", "exe")?;
        let player = PlayerEngines::load(&dirs, &shipped()?, &KNOWN, HashMap::new())?;
        let ids: Vec<_> = player.engines().iter().map(Engine::id).collect();
        assert_eq!(ids, ["alone"]);
        let twice = |other: &str| {
            ManifestError::from(PlayerEngineError::ExtensionDeclaredTwice {
                extension: "exa".to_owned(),
                other: other.to_owned(),
            })
        };
        let claimed = |other: &str| -> Result<_, crate::UnknownSystem> {
            Ok(ManifestError::SystemClaimedTwice {
                system: "x-c".parse()?,
                other: other.to_owned(),
            })
        };
        let errors: Vec<_> = player
            .refused()
            .iter()
            .map(|refused| refused.error.clone())
            .collect();
        assert_eq!(
            errors,
            [
                twice("extension-2"),
                twice("extension-1"),
                claimed("system-2")?,
                claimed("system-1")?,
            ]
        );
        Ok(())
    }

    #[test]
    fn an_engine_has_the_id_of_its_directory_and_none_of_hearths() -> TestResult {
        let root = tempfile::tempdir()?;
        let dirs = dirs(root.path());
        install(&dirs, "mgba", "a", "exa")?;
        install(&dirs, "moved", "b", "exb")?;
        fs::rename(dirs.engines.join("moved"), dirs.engines.join("other"))?;
        fs::create_dir(dirs.engines.join("empty"))?;
        fs::write(dirs.engines.join("file"), "")?;
        let player = PlayerEngines::load(&dirs, &shipped()?, &KNOWN, HashMap::new())?;
        assert!(player.engines().is_empty());
        let [empty, reserved, misplaced] = player.refused() else {
            return Err(format!("refused: {:?}", player.refused()).into());
        };
        assert!(matches!(empty.error, ManifestError::Unreadable(_)));
        assert_eq!(
            reserved.error,
            PlayerEngineError::ReservedId("mgba".to_owned()).into()
        );
        assert_eq!(
            misplaced.error,
            PlayerEngineError::Misplaced("moved".to_owned()).into()
        );
        Ok(())
    }

    #[test]
    fn no_engine_was_brought_while_there_is_no_directory() -> TestResult {
        let root = tempfile::tempdir()?;
        let player = PlayerEngines::load(&dirs(root.path()), &shipped()?, &KNOWN, HashMap::new())?;
        assert!(player.engines().is_empty() && player.refused().is_empty());
        Ok(())
    }
}
