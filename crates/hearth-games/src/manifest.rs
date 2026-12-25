//! Engine manifests: `/usr/share/hearth/engines/<id>.toml`.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use hearth_machine_report::Machine;
use serde::{Deserialize, Serialize};

use crate::buttons::{ButtonsError, ConsoleButtons, ControllerHints};
use crate::requirements::Requirements;

/// Directory of the engine manifests shipped by the image.
pub const ENGINES_DIR: &str = "/usr/share/hearth/engines";

/// A system Hearth runs games for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SystemId {
    Gba,
    Gb,
    Gbc,
    Nes,
    Snes,
    Md,
    Ps1,
    Nds,
    N3ds,
    Psp,
    /// Windows games.
    Pc,
    /// Native games and apps, installed from recipes.
    Native,
}

impl SystemId {
    pub const ALL: [Self; 12] = [
        Self::Gba,
        Self::Gb,
        Self::Gbc,
        Self::Nes,
        Self::Snes,
        Self::Md,
        Self::Ps1,
        Self::Nds,
        Self::N3ds,
        Self::Psp,
        Self::Pc,
        Self::Native,
    ];

    /// The id used in manifests and in the `{system}` placeholder.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gba => "gba",
            Self::Gb => "gb",
            Self::Gbc => "gbc",
            Self::Nes => "nes",
            Self::Snes => "snes",
            Self::Md => "md",
            Self::Ps1 => "ps1",
            Self::Nds => "nds",
            Self::N3ds => "3ds",
            Self::Psp => "psp",
            Self::Pc => "pc",
            Self::Native => "native",
        }
    }
}

impl fmt::Display for SystemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("unknown system id {0:?}")]
pub struct UnknownSystem(pub String);

impl FromStr for SystemId {
    type Err = UnknownSystem;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|system| system.as_str() == s)
            .ok_or_else(|| UnknownSystem(s.to_owned()))
    }
}

/// One argument of an engine's command line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Arg {
    Literal(String),
    Content,
    ContentDir,
    System,
    SaveDir,
    Picture,
    Surround,
    FillScreen,
    Vibration,
    Installed,
    Gpu,
    GpuPower,
    Vulkan,
    Language,
    InterfaceSize,
    ReducedMotion,
    ButtonLabels,
    ConfirmButton,
    Player,
}

/// One argument of the command line that installs or updates a game.
#[derive(Clone, PartialEq, Eq, Debug)]
enum InstallArg {
    Literal(String),
    Installer,
    InstallerKind,
    StagingDir,
    /// Of the game that is updated.
    ContentDir,
}

impl InstallArg {
    fn parse(arg: String) -> Result<Self, ManifestError> {
        match Self::parse_update(arg)? {
            Self::ContentDir => Err(ManifestError::UnknownPlaceholder(
                "{content_dir}".to_owned(),
            )),
            arg => Ok(arg),
        }
    }

    fn parse_update(arg: String) -> Result<Self, ManifestError> {
        Ok(match arg.as_str() {
            "{installer}" => Self::Installer,
            "{installer_kind}" => Self::InstallerKind,
            "{staging_dir}" => Self::StagingDir,
            "{content_dir}" => Self::ContentDir,
            _ if is_placeholder(&arg) => return Err(ManifestError::UnknownPlaceholder(arg)),
            _ => Self::Literal(arg),
        })
    }
}

/// One argument of the command line that prepares the player's files.
#[derive(Clone, PartialEq, Eq, Debug)]
enum PrepareArg {
    Literal(String),
    Content,
    ContentDir,
}

impl PrepareArg {
    fn parse(arg: String) -> Result<Self, ManifestError> {
        Ok(match arg.as_str() {
            "{content}" => Self::Content,
            "{content_dir}" => Self::ContentDir,
            _ if is_placeholder(&arg) => return Err(ManifestError::UnknownPlaceholder(arg)),
            _ => Self::Literal(arg),
        })
    }
}

fn is_placeholder(arg: &str) -> bool {
    arg.starts_with('{') && arg.ends_with('}')
}

/// The tool an installer was made with, which says how to have it install unattended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallerKind {
    Nsis,
    InnoSetup,
    /// A package of Windows Installer.
    Msi,
}

impl InstallerKind {
    /// The value of the `{installer_kind}` placeholder.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nsis => "nsis",
            Self::InnoSetup => "inno",
            Self::Msi => "msi",
        }
    }
}

impl Arg {
    fn parse(arg: String) -> Result<Self, ManifestError> {
        Ok(match arg.as_str() {
            "{content}" => Self::Content,
            "{content_dir}" => Self::ContentDir,
            "{system}" => Self::System,
            "{save_dir}" => Self::SaveDir,
            "{picture}" => Self::Picture,
            "{surround}" => Self::Surround,
            "{fill_screen}" => Self::FillScreen,
            "{vibration}" => Self::Vibration,
            "{installed}" => Self::Installed,
            "{gpu}" => Self::Gpu,
            "{gpu_power}" => Self::GpuPower,
            "{vulkan}" => Self::Vulkan,
            "{language}" => Self::Language,
            "{interface_size}" => Self::InterfaceSize,
            "{reduced_motion}" => Self::ReducedMotion,
            "{button_labels}" => Self::ButtonLabels,
            "{confirm_button}" => Self::ConfirmButton,
            "{player}" => Self::Player,
            _ if is_placeholder(&arg) => return Err(ManifestError::UnknownPlaceholder(arg)),
            _ => Self::Literal(arg),
        })
    }
}

/// The values of the placeholders of `exec` for one game.
pub(crate) struct Placeholders<'a> {
    pub system: SystemId,
    pub content: &'a str,
    /// The directory of the game's files, or `content` for a game of one file.
    pub files: &'a str,
    /// Whether an installer wrote that directory.
    pub installed: bool,
    pub save_dir: &'a str,
    pub picture: PictureSettings,
    pub vibration: bool,
    /// In billions of operations a second, if it is known.
    pub gpu_power: Option<u32>,
    /// What the GPU and its driver call themselves, if it is known.
    pub gpu: Option<&'a str>,
    /// Whether a driver offers Vulkan, if it is known.
    pub vulkan: Option<bool>,
    pub program: &'a ProgramSettings,
}

/// The settings of the console that a native program can follow, as its recipe asks.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ProgramSettings {
    /// The code of a language, such as `fr`.
    pub language: &'static str,
    /// The size of Hearth's interface: `standard`, `large` or `larger`.
    pub interface_size: &'static str,
    pub reduced_motion: bool,
    pub controller: ControllerHints,
    /// The name of the profile that plays.
    pub player: String,
}

/// How the game's pixels are drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Picture {
    /// Sharp-bilinear: crisp pixels at any size.
    #[default]
    Sharp,
    /// Plain bilinear.
    Soft,
    /// The screen the game's system was made for.
    Original,
}

impl Picture {
    /// The value of the `{picture}` placeholder.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sharp => "sharp",
            Self::Soft => "soft",
            Self::Original => "original",
        }
    }
}

/// What fills the screen around the picture.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Surround {
    #[default]
    Black,
    /// The game's own frame, blurred and darkened.
    Blurred,
}

impl Surround {
    /// The value of the `{surround}` placeholder.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::Blurred => "blurred",
        }
    }
}

/// The shell's picture settings, which games start with.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PictureSettings {
    pub picture: Picture,
    pub surround: Surround,
    /// Whether the picture is stretched to the whole screen.
    pub fill_screen: bool,
}

/// A medium on which a system's games keep their saves.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SaveMedium {
    /// Battery-backed RAM, written byte by byte.
    BatteryRam,
    /// EEPROM or flash, written by commands.
    CommandChip,
    MemoryCard,
    /// The console's own storage.
    SystemStorage,
}

/// How an engine keeps one system's saves.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemSaves {
    /// The media the system's games use; each game uses one of them.
    pub media: Vec<SaveMedium>,
    /// Whether the engine can save a point to resume the game from.
    pub resume_points: bool,
}

/// An engine, as described by its manifest.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Engine {
    id: String,
    systems: Vec<SystemId>,
    saves: HashMap<SystemId, SystemSaves>,
    buttons: HashMap<SystemId, ConsoleButtons>,
    requirements: Requirements,
    /// Absolute path of the program, `exec[0]`.
    program: String,
    /// `exec[1..]`.
    args: Vec<Arg>,
    /// The program that installs games, by its absolute path, and its arguments.
    install: Option<(String, Vec<InstallArg>)>,
    /// The program that runs an installer over a game, in the same way.
    update: Option<(String, Vec<InstallArg>)>,
    /// The program that prepares the player's files, in the same way.
    prepare: Option<(String, Vec<PrepareArg>)>,
}

impl Engine {
    /// Parses the manifest of engine `id`.
    pub fn parse(id: &str, manifest: &str) -> Result<Self, ManifestError> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            systems: Vec<String>,
            exec: Vec<String>,
            install: Option<Vec<String>>,
            update: Option<Vec<String>>,
            prepare: Option<Vec<String>>,
            #[serde(default)]
            saves: HashMap<String, SystemSaves>,
            #[serde(default)]
            buttons: HashMap<String, ConsoleButtons>,
            #[serde(default)]
            requires: Requirements,
        }

        if !is_engine_id(id) {
            return Err(ManifestError::InvalidId(id.to_owned()));
        }
        let raw: Raw =
            toml::from_str(manifest).map_err(|error| ManifestError::Syntax(error.to_string()))?;
        if raw.systems.is_empty() {
            return Err(ManifestError::NoSystem);
        }
        let mut systems = Vec::with_capacity(raw.systems.len());
        for system in raw.systems {
            let system = system.parse().map_err(ManifestError::UnknownSystem)?;
            if systems.contains(&system) {
                return Err(ManifestError::RepeatedSystem(system));
            }
            systems.push(system);
        }
        let mut saves = HashMap::with_capacity(raw.saves.len());
        for (system, system_saves) in raw.saves {
            let system: SystemId = system.parse().map_err(ManifestError::UnknownSystem)?;
            if !systems.contains(&system) {
                return Err(ManifestError::SavesOfUnlistedSystem(system));
            }
            if system_saves.media.is_empty() {
                return Err(ManifestError::NoSaveMedium(system));
            }
            saves.insert(system, system_saves);
        }
        let mut buttons = HashMap::with_capacity(raw.buttons.len());
        for (system, console) in raw.buttons {
            let system: SystemId = system.parse().map_err(ManifestError::UnknownSystem)?;
            if !systems.contains(&system) {
                return Err(ManifestError::ButtonsOfUnlistedSystem(system));
            }
            console
                .check()
                .map_err(|error| ManifestError::Buttons { system, error })?;
            buttons.insert(system, console);
        }
        let (program, args) = command_line(raw.exec, Arg::parse)?;
        let install = raw
            .install
            .map(|install| command_line(install, InstallArg::parse))
            .transpose()?;
        let update = raw
            .update
            .map(|update| command_line(update, InstallArg::parse_update))
            .transpose()?;
        let prepare = raw
            .prepare
            .map(|prepare| command_line(prepare, PrepareArg::parse))
            .transpose()?;
        Ok(Self {
            id: id.to_owned(),
            systems,
            saves,
            buttons,
            requirements: raw.requires,
            program,
            args,
            install,
            update,
            prepare,
        })
    }

    /// The engine id: the manifest's file stem.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn systems(&self) -> &[SystemId] {
        &self.systems
    }

    /// How the engine keeps `system`'s saves, if its manifest says.
    pub fn saves(&self, system: SystemId) -> Option<&SystemSaves> {
        self.saves.get(&system)
    }

    /// The buttons of `system`, if the manifest places them.
    pub fn buttons(&self, system: SystemId) -> Option<&ConsoleButtons> {
        self.buttons.get(&system)
    }

    /// The fixed values that follow each occurrence of `flag` in the engine's
    /// arguments: `--option k=v` gives `k=v`. An occurrence followed by a
    /// placeholder gives none.
    pub fn flag_values(&self, flag: &str) -> Vec<&str> {
        self.fixed_flags()
            .filter_map(|(name, value)| (name == flag).then_some(value))
            .collect()
    }

    /// The flags (`--<name>`) of the engine's arguments that a fixed value
    /// follows, with that value, in order.
    pub fn fixed_flags(&self) -> impl Iterator<Item = (&str, &str)> {
        self.args.windows(2).filter_map(|pair| match pair {
            [Arg::Literal(name), Arg::Literal(value)] if name.starts_with("--") => {
                Some((name.as_str(), value.as_str()))
            }
            _ => None,
        })
    }

    /// Whether the engine runs installers.
    pub fn installs(&self) -> bool {
        self.install.is_some()
    }

    /// Whether the engine runs installers over a game.
    pub fn updates(&self) -> bool {
        self.update.is_some()
    }

    /// Whether the engine prepares the player's files.
    pub fn prepares(&self) -> bool {
        self.prepare.is_some()
    }

    /// Absolute path of the engine's program.
    pub(crate) fn program(&self) -> &str {
        &self.program
    }

    /// The program that installs games, or that updates the one in `content_dir`, and its
    /// command line for `installer`, program first, placeholders replaced; `None` if the engine
    /// does not.
    pub(crate) fn install_command(
        &self,
        kind: InstallerKind,
        installer: &str,
        staging_dir: &str,
        content_dir: Option<&str>,
    ) -> Option<(&str, Vec<String>)> {
        let (program, args) = match content_dir {
            None => self.install.as_ref()?,
            Some(_) => self.update.as_ref()?,
        };
        let args = args.iter().map(|arg| match arg {
            InstallArg::Literal(arg) => arg.clone(),
            InstallArg::Installer => installer.to_owned(),
            InstallArg::InstallerKind => kind.as_str().to_owned(),
            InstallArg::StagingDir => staging_dir.to_owned(),
            InstallArg::ContentDir => content_dir.unwrap_or_default().to_owned(),
        });
        Some((
            program,
            std::iter::once(program.clone()).chain(args).collect(),
        ))
    }

    /// The program that prepares the player's files and its command line for the game
    /// `content` in `content_dir`, as [`install_command`](Self::install_command) gives them.
    pub(crate) fn prepare_command(
        &self,
        content: &str,
        content_dir: &str,
    ) -> Option<(&str, Vec<String>)> {
        let (program, args) = self.prepare.as_ref()?;
        let args = args.iter().map(|arg| match arg {
            PrepareArg::Literal(arg) => arg.clone(),
            PrepareArg::Content => content.to_owned(),
            PrepareArg::ContentDir => content_dir.to_owned(),
        });
        Some((
            program,
            std::iter::once(program.clone()).chain(args).collect(),
        ))
    }

    /// The command line for one game, program first, placeholders replaced.
    pub(crate) fn command(&self, values: &Placeholders<'_>) -> Vec<String> {
        let args = self.args.iter().map(|arg| match arg {
            Arg::Literal(arg) => arg.clone(),
            Arg::Content => values.content.to_owned(),
            Arg::ContentDir => values.files.to_owned(),
            Arg::System => values.system.as_str().to_owned(),
            Arg::SaveDir => values.save_dir.to_owned(),
            Arg::Picture => values.picture.picture.as_str().to_owned(),
            Arg::Surround => values.picture.surround.as_str().to_owned(),
            Arg::FillScreen => values.picture.fill_screen.to_string(),
            Arg::Vibration => values.vibration.to_string(),
            Arg::Installed => values.installed.to_string(),
            Arg::Gpu => known(values.gpu),
            Arg::GpuPower => known(values.gpu_power),
            Arg::Vulkan => known(values.vulkan),
            Arg::Language => values.program.language.to_owned(),
            Arg::InterfaceSize => values.program.interface_size.to_owned(),
            Arg::ReducedMotion => values.program.reduced_motion.to_string(),
            Arg::ButtonLabels => values.program.controller.marks.as_str().to_owned(),
            Arg::ConfirmButton => values.program.controller.confirm_button().to_owned(),
            Arg::Player => values.program.player.clone(),
        });
        std::iter::once(self.program.clone()).chain(args).collect()
    }
}

/// The value of a placeholder that the drivers may not tell.
fn known(value: Option<impl ToString>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |value| value.to_string())
}

/// The program of a command line and its arguments, parsed by `parse`.
fn command_line<T>(
    line: Vec<String>,
    parse: impl Fn(String) -> Result<T, ManifestError>,
) -> Result<(String, Vec<T>), ManifestError> {
    let mut line = line.into_iter();
    let program = line.next().ok_or(ManifestError::EmptyExec)?;
    if !Path::new(&program).is_absolute() {
        return Err(ManifestError::RelativeProgram);
    }
    Ok((program, line.map(parse).collect::<Result<_, _>>()?))
}

/// Engine ids name units' app id and the journal; keep them to a portable set.
fn is_engine_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("invalid engine id {0:?}: lowercase letters, digits and '-' only")]
    InvalidId(String),
    #[error("{0}")]
    Syntax(String),
    #[error("no system listed")]
    NoSystem,
    #[error(transparent)]
    UnknownSystem(UnknownSystem),
    #[error("system {0} listed twice")]
    RepeatedSystem(SystemId),
    #[error("saves of system {0}, which is not listed")]
    SavesOfUnlistedSystem(SystemId),
    #[error("no save medium for system {0}")]
    NoSaveMedium(SystemId),
    #[error("buttons of system {0}, which is not listed")]
    ButtonsOfUnlistedSystem(SystemId),
    #[error("buttons of system {system}: {error}")]
    Buttons {
        system: SystemId,
        error: ButtonsError,
    },
    #[error("unknown placeholder {0}")]
    UnknownPlaceholder(String),
    #[error("a command line is empty")]
    EmptyExec,
    #[error("the program, first in a command line, is not an absolute path")]
    RelativeProgram,
    #[error("system {system} is also claimed by engine {other}")]
    SystemClaimedTwice { system: SystemId, other: String },
    #[error("unreadable: {0}")]
    Unreadable(String),
}

/// A manifest the shell refused.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RefusedManifest {
    pub path: PathBuf,
    pub error: ManifestError,
}

/// The engines of the image, by the systems they run.
#[derive(Clone, Default, Debug)]
pub struct Engines {
    by_system: HashMap<SystemId, Engine>,
    refused: Vec<RefusedManifest>,
}

impl Engines {
    /// Loads every `*.toml` manifest in `dir`. A manifest that does not parse, or that
    /// claims a system another manifest claims, is refused and logged; the others load.
    pub fn load(dir: &Path) -> io::Result<Self> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path
                .extension()
                .is_some_and(|extension| extension == "toml")
            {
                paths.push(path);
            }
        }
        paths.sort();
        let mut parsed = Vec::with_capacity(paths.len());
        let mut refused = Vec::new();
        for path in paths {
            match load_one(&path) {
                Ok(engine) => parsed.push((path, engine)),
                Err(error) => refused.push(RefusedManifest { path, error }),
            }
        }
        let engines = Self::from_parsed(parsed, refused);
        for manifest in &engines.refused {
            tracing::error!(path = %manifest.path.display(), "engine manifest refused: {}", manifest.error);
        }
        Ok(engines)
    }

    fn from_parsed(parsed: Vec<(PathBuf, Engine)>, mut refused: Vec<RefusedManifest>) -> Self {
        let mut claims: HashMap<SystemId, Vec<usize>> = HashMap::new();
        for (index, (_, engine)) in parsed.iter().enumerate() {
            for &system in &engine.systems {
                claims.entry(system).or_default().push(index);
            }
        }
        let mut conflict: Vec<Option<ManifestError>> = vec![None; parsed.len()];
        for (&system, claimants) in &claims {
            for &index in claimants {
                if let Some(&other) = claimants.iter().find(|&&other| other != index) {
                    conflict[index].get_or_insert(ManifestError::SystemClaimedTwice {
                        system,
                        other: parsed[other].1.id.clone(),
                    });
                }
            }
        }
        let mut by_system = HashMap::new();
        for ((path, engine), conflict) in parsed.into_iter().zip(conflict) {
            match conflict {
                Some(error) => refused.push(RefusedManifest { path, error }),
                None => {
                    for &system in &engine.systems {
                        by_system.insert(system, engine.clone());
                    }
                }
            }
        }
        refused.sort_by(|a, b| a.path.cmp(&b.path));
        Self { by_system, refused }
    }

    /// The systems whose engine needs something that `machine` lacks.
    pub fn beyond(&self, machine: &Machine) -> Vec<SystemId> {
        SystemId::ALL
            .into_iter()
            .filter(|&system| {
                self.for_system(system).is_some_and(|engine| {
                    !engine.requirements.are_met(machine, std::env::consts::ARCH)
                })
            })
            .collect()
    }

    /// The engine that runs `system`, if one was accepted.
    pub fn for_system(&self, system: SystemId) -> Option<&Engine> {
        self.by_system.get(&system)
    }

    /// The manifests refused at load time, by path.
    pub fn refused(&self) -> &[RefusedManifest] {
        &self.refused
    }
}

fn load_one(path: &Path) -> Result<Engine, ManifestError> {
    let id = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| ManifestError::InvalidId(path.display().to_string()))?;
    let manifest =
        fs::read_to_string(path).map_err(|error| ManifestError::Unreadable(error.to_string()))?;
    Engine::parse(id, manifest.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ButtonMarks;
    use crate::buttons::Position;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const EXAMPLE: &str = r#"
systems = ["gba"]
exec = ["/usr/bin/hearth-emu", "--system", "{system}", "--save-dir", "{save_dir}", "{content}"]

[saves.gba]
media = ["battery-ram", "command-chip"]
resume_points = false
"#;

    fn write(dir: &Path, name: &str, contents: &str) -> io::Result<()> {
        fs::write(dir.join(name), contents)
    }

    fn manifest(systems: &str) -> String {
        format!("systems = [{systems}]\nexec = [\"/usr/bin/engine\"]\n")
    }

    fn program() -> ProgramSettings {
        ProgramSettings {
            language: "fr",
            interface_size: "large",
            reduced_motion: false,
            controller: ControllerHints {
                marks: ButtonMarks::Nintendo,
                confirms_right: true,
            },
            player: "-Zoé".to_owned(),
        }
    }

    #[test]
    fn the_engine_for_native_programs_gets_the_settings_a_recipe_asks_for() -> TestResult {
        let engine = Engine::parse("native", include_str!("../../../image/native/engine.toml"))?;
        assert_eq!(engine.systems(), [SystemId::Native]);
        let command = engine.command(&Placeholders {
            system: SystemId::Native,
            content: "/games/a/recipe.toml",
            files: "/games/a",
            installed: false,
            save_dir: "/saves/a",
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(
            command.join(" "),
            "/usr/bin/hearth-native run --save-dir /saves/a --content-dir /games/a \
             --language fr --interface-size large --reduced-motion false \
             --button-labels nintendo --confirm-button right --picture sharp \
             --surround black --fill-screen false --vibration true --player -Zoé \
             /games/a/recipe.toml"
        );
        Ok(())
    }

    #[test]
    fn flag_values_are_the_fixed_arguments_after_a_flag() -> TestResult {
        let engine = Engine::parse(
            "core",
            r#"
systems = ["nes"]
exec = [
    "/usr/bin/hearth-emu", "--core", "/usr/lib/core.so", "--system", "{system}",
    "--option", "a=1", "--option", "b=2", "{content}",
]
"#,
        )?;
        assert_eq!(engine.flag_values("--option"), ["a=1", "b=2"]);
        assert_eq!(engine.flag_values("--core"), ["/usr/lib/core.so"]);
        assert!(engine.flag_values("--system").is_empty());
        assert!(engine.flag_values("--absent").is_empty());
        assert_eq!(
            engine.fixed_flags().collect::<Vec<_>>(),
            [
                ("--core", "/usr/lib/core.so"),
                ("--option", "a=1"),
                ("--option", "b=2")
            ]
        );
        Ok(())
    }

    #[test]
    fn system_ids_round_trip() -> TestResult {
        let expected = [
            "gba", "gb", "gbc", "nes", "snes", "md", "ps1", "nds", "3ds", "psp", "pc", "native",
        ];
        assert_eq!(SystemId::ALL.map(SystemId::as_str), expected);
        for system in SystemId::ALL {
            assert_eq!(system.as_str().parse::<SystemId>()?, system);
            assert_eq!(system.to_string(), system.as_str());
        }
        assert_eq!("3ds".parse::<SystemId>()?, SystemId::N3ds);
        Ok(())
    }

    #[test]
    fn the_engine_for_windows_games_gets_the_directory_of_the_game() -> TestResult {
        let engine = Engine::parse("proton", include_str!("../../../image/proton/engine.toml"))?;
        assert_eq!(engine.systems(), [SystemId::Pc]);
        let command = engine.command(&Placeholders {
            system: SystemId::Pc,
            content: "/games/a/bin/a.exe",
            files: "/games/a",
            installed: true,
            save_dir: "/saves/a",
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(
            command,
            [
                "/usr/bin/hearth-pc",
                "run",
                "--proton",
                "/usr/lib/hearth/proton",
                "--save-dir",
                "/saves/a",
                "--content-dir",
                "/games/a",
                "--installed",
                "true",
                "--vibration",
                "true",
                "--gpu",
                "unknown",
                "--gpu-power",
                "unknown",
                "--pixel-power",
                "225",
                "--vulkan",
                "unknown",
                "/games/a/bin/a.exe",
            ]
        );
        let install = engine.install_command(
            InstallerKind::InnoSetup,
            "/installer/setup.exe",
            "/incoming/a",
            None,
        );
        let line = [
            "/usr/bin/hearth-pc",
            "install",
            "--proton",
            "/usr/lib/hearth/proton",
            "--kind",
            "inno",
            "--staging-dir",
            "/incoming/a",
            "/installer/setup.exe",
        ];
        assert_eq!(
            install,
            Some(("/usr/bin/hearth-pc", line.map(str::to_owned).to_vec()))
        );
        let update = engine.install_command(
            InstallerKind::Nsis,
            "/installer/patch.exe",
            "/incoming/a",
            Some("/games/a/setup"),
        );
        let line = [
            "/usr/bin/hearth-pc",
            "install",
            "--proton",
            "/usr/lib/hearth/proton",
            "--kind",
            "nsis",
            "--staging-dir",
            "/incoming/a",
            "--content-dir",
            "/games/a/setup",
            "/installer/patch.exe",
        ];
        assert_eq!(
            update,
            Some(("/usr/bin/hearth-pc", line.map(str::to_owned).to_vec()))
        );
        Ok(())
    }

    #[test]
    fn unknown_system_id_is_rejected() {
        assert_eq!(
            "GBA".parse::<SystemId>(),
            Err(UnknownSystem("GBA".to_owned()))
        );
        assert!("".parse::<SystemId>().is_err());
    }

    #[test]
    fn parses_the_example_manifest() -> TestResult {
        let engine = Engine::parse("hearth-emu", EXAMPLE)?;
        assert_eq!(engine.id(), "hearth-emu");
        assert_eq!(engine.systems(), [SystemId::Gba]);
        assert_eq!(
            engine.saves(SystemId::Gba),
            Some(&SystemSaves {
                media: vec![SaveMedium::BatteryRam, SaveMedium::CommandChip],
                resume_points: false,
            })
        );
        let command = engine.command(&Placeholders {
            system: SystemId::Gba,
            content: "/games/a.gba",
            files: "/games/a.gba",
            installed: false,
            save_dir: "/saves/a",
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(
            command,
            [
                "/usr/bin/hearth-emu",
                "--system",
                "gba",
                "--save-dir",
                "/saves/a",
                "/games/a.gba"
            ]
        );
        Ok(())
    }

    #[test]
    fn parses_a_manifest_with_a_core() -> TestResult {
        let engine = Engine::parse(
            "retro",
            r#"
systems = ["nes", "snes", "3ds"]
exec = ["/usr/bin/hearth-emu", "--core", "/usr/lib/libretro/mgba_libretro.so", "{content}"]
"#,
        )?;
        assert_eq!(
            engine.systems(),
            [SystemId::Nes, SystemId::Snes, SystemId::N3ds]
        );
        let command = engine.command(&Placeholders {
            system: SystemId::Nes,
            content: "/g.nes",
            files: "/g.nes",
            installed: false,
            save_dir: "/s",
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(
            command,
            [
                "/usr/bin/hearth-emu",
                "--core",
                "/usr/lib/libretro/mgba_libretro.so",
                "/g.nes"
            ]
        );
        Ok(())
    }

    #[test]
    fn refuses_an_unknown_key() {
        let manifest = format!("{EXAMPLE}extra = 1\n");
        assert!(matches!(
            Engine::parse("e", &manifest),
            Err(ManifestError::Syntax(_))
        ));
    }

    #[test]
    fn a_system_without_saves_has_none() -> TestResult {
        let engine = Engine::parse("e", &manifest("\"gba\", \"nes\""))?;
        assert_eq!(engine.saves(SystemId::Nes), None);
        Ok(())
    }

    #[test]
    fn refuses_saves_of_an_unlisted_system() {
        let manifest = format!(
            "{}[saves.nes]\nmedia = [\"battery-ram\"]\nresume_points = false\n",
            manifest("\"gba\"")
        );
        assert_eq!(
            Engine::parse("e", &manifest),
            Err(ManifestError::SavesOfUnlistedSystem(SystemId::Nes))
        );
    }

    #[test]
    fn refuses_saves_without_a_medium() {
        let manifest = format!(
            "{}[saves.gba]\nmedia = []\nresume_points = false\n",
            manifest("\"gba\"")
        );
        assert_eq!(
            Engine::parse("e", &manifest),
            Err(ManifestError::NoSaveMedium(SystemId::Gba))
        );
    }

    #[test]
    fn refuses_an_unknown_save_medium() {
        let manifest = format!(
            "{}[saves.gba]\nmedia = [\"tape\"]\nresume_points = false\n",
            manifest("\"gba\"")
        );
        assert!(matches!(
            Engine::parse("e", &manifest),
            Err(ManifestError::Syntax(_))
        ));
    }

    #[test]
    fn a_system_whose_buttons_are_not_placed_has_none() -> TestResult {
        let placed = format!(
            "{}[buttons.gba.original]\na = \"east\"\n",
            manifest("\"gba\", \"nes\"")
        );
        let engine = Engine::parse("e", &placed)?;
        assert!(engine.buttons(SystemId::Gba).is_some());
        assert_eq!(engine.buttons(SystemId::Nes), None);
        Ok(())
    }

    #[test]
    fn refuses_buttons_of_an_unlisted_system_or_at_one_place() {
        let of_nes = format!(
            "{}[buttons.nes.original]\na = \"east\"\n",
            manifest("\"gba\"")
        );
        assert_eq!(
            Engine::parse("e", &of_nes),
            Err(ManifestError::ButtonsOfUnlistedSystem(SystemId::Nes))
        );
        let shared = format!(
            "{}[buttons.gba.original]\na = \"east\"\nb = \"east\"\n",
            manifest("\"gba\"")
        );
        assert_eq!(
            Engine::parse("e", &shared),
            Err(ManifestError::Buttons {
                system: SystemId::Gba,
                error: ButtonsError::SharedOriginalPlace(Position::East)
            })
        );
    }

    #[test]
    fn refuses_malformed_toml() {
        assert!(matches!(
            Engine::parse("e", "systems = ["),
            Err(ManifestError::Syntax(_))
        ));
    }

    #[test]
    fn refuses_an_unknown_system() {
        assert_eq!(
            Engine::parse("e", &manifest("\"gba\", \"saturn\"")),
            Err(ManifestError::UnknownSystem(UnknownSystem(
                "saturn".to_owned()
            )))
        );
    }

    #[test]
    fn refuses_a_repeated_system() {
        assert_eq!(
            Engine::parse("e", &manifest("\"gba\", \"nes\", \"gba\"")),
            Err(ManifestError::RepeatedSystem(SystemId::Gba))
        );
    }

    #[test]
    fn refuses_no_system() {
        assert_eq!(
            Engine::parse("e", &manifest("")),
            Err(ManifestError::NoSystem)
        );
    }

    #[test]
    fn refuses_an_empty_exec() {
        assert_eq!(
            Engine::parse("e", "systems = [\"gba\"]\nexec = []\n"),
            Err(ManifestError::EmptyExec)
        );
    }

    #[test]
    fn refuses_a_relative_program() {
        for program in ["hearth-emu", "./hearth-emu", "{content}"] {
            let manifest = format!("systems = [\"gba\"]\nexec = [\"{program}\"]\n");
            assert_eq!(
                Engine::parse("e", &manifest),
                Err(ManifestError::RelativeProgram),
                "{program}"
            );
        }
    }

    #[test]
    fn installs_only_with_a_command_of_its_own_placeholders() -> TestResult {
        let engine = Engine::parse("e", EXAMPLE)?;
        assert!(!engine.installs() && !engine.updates());
        for content_dir in [None, Some("/g")] {
            let command = engine.install_command(InstallerKind::Msi, "/i", "/s", content_dir);
            assert_eq!(command, None);
        }
        let manifest = "systems = [\"pc\"]\nexec = [\"/bin/e\"]\ninstall = ";
        for (install, error) in [
            ("[]", ManifestError::EmptyExec),
            ("[\"e\"]", ManifestError::RelativeProgram),
            (
                "[\"/bin/e\", \"{content}\"]",
                ManifestError::UnknownPlaceholder("{content}".to_owned()),
            ),
            (
                "[\"/bin/e\", \"{content_dir}\"]",
                ManifestError::UnknownPlaceholder("{content_dir}".to_owned()),
            ),
        ] {
            assert_eq!(
                Engine::parse("e", &format!("{manifest}{install}\n")),
                Err(error)
            );
        }
        Ok(())
    }

    #[test]
    fn prepares_with_a_command_of_its_own_placeholders() -> TestResult {
        let engine = Engine::parse("e", EXAMPLE)?;
        assert!(!engine.prepares());
        assert_eq!(engine.prepare_command("/a/recipe.toml", "/a"), None);
        let manifest = "systems = [\"native\"]\nexec = [\"/bin/e\"]\nprepare = ";
        let command = r#"["/bin/p", "--in", "{content_dir}", "{content}"]"#;
        let engine = Engine::parse("e", &format!("{manifest}{command}\n"))?;
        let line = ["/bin/p", "--in", "/a", "/a/recipe.toml"];
        assert_eq!(
            engine.prepare_command("/a/recipe.toml", "/a"),
            Some(("/bin/p", line.map(str::to_owned).to_vec()))
        );
        assert_eq!(
            Engine::parse("e", &format!("{manifest}[\"/bin/p\", \"{{player}}\"]\n")),
            Err(ManifestError::UnknownPlaceholder("{player}".to_owned()))
        );
        Ok(())
    }

    #[test]
    fn refuses_an_unknown_placeholder() {
        let manifest = "systems = [\"gba\"]\nexec = [\"/bin/e\", \"{foo}\"]\n";
        assert_eq!(
            Engine::parse("e", manifest),
            Err(ManifestError::UnknownPlaceholder("{foo}".to_owned()))
        );
    }

    #[test]
    fn refuses_an_invalid_engine_id() {
        for id in ["", "Emu", "a_b", "a.b", "a/b", "..", "é"] {
            assert_eq!(
                Engine::parse(id, EXAMPLE),
                Err(ManifestError::InvalidId(id.to_owned())),
                "{id:?}"
            );
        }
        assert!(Engine::parse("hearth-emu-2", EXAMPLE).is_ok());
    }

    #[test]
    fn passes_an_argument_that_only_contains_a_placeholder_unchanged() -> TestResult {
        let engine = Engine::parse(
            "e",
            "systems = [\"gba\"]\nexec = [\"/bin/e\", \"--x={content}\", \"{content}\"]\n",
        )?;
        let command = engine.command(&Placeholders {
            system: SystemId::Gba,
            content: "/g.gba",
            files: "/g.gba",
            installed: false,
            save_dir: "/s",
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(command, ["/bin/e", "--x={content}", "/g.gba"]);
        Ok(())
    }

    #[test]
    fn command_substitutes_every_placeholder() -> TestResult {
        let engine = Engine::parse(
            "e",
            "systems = [\"nds\"]\nexec = [\"/bin/e\", \"{system}\", \"{save_dir}\", \"{content_dir}\", \"{content}\"]\n",
        )?;
        let command = engine.command(&Placeholders {
            system: SystemId::Nds,
            content: "/games/a/b c.nds",
            files: "/games/a",
            installed: false,
            save_dir: "/saves/x",
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(
            command,
            ["/bin/e", "nds", "/saves/x", "/games/a", "/games/a/b c.nds"]
        );
        Ok(())
    }

    #[test]
    fn command_substitutes_the_picture_settings() -> TestResult {
        let engine = Engine::parse(
            "e",
            "systems = [\"gba\"]\nexec = [\"/bin/e\", \"{picture}\", \"{surround}\", \"{fill_screen}\"]\n",
        )?;
        let defaults = engine.command(&Placeholders {
            system: SystemId::Gba,
            content: "/g",
            files: "/g",
            installed: false,
            save_dir: "/s",
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(defaults, ["/bin/e", "sharp", "black", "false"]);
        let chosen = PictureSettings {
            picture: Picture::Soft,
            surround: Surround::Blurred,
            fill_screen: true,
        };
        let command = engine.command(&Placeholders {
            system: SystemId::Gba,
            content: "/g",
            files: "/g",
            installed: false,
            save_dir: "/s",
            picture: chosen,
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(command, ["/bin/e", "soft", "blurred", "true"]);
        Ok(())
    }

    #[test]
    fn command_substitutes_what_the_drivers_tell() -> TestResult {
        let engine = Engine::parse(
            "e",
            "systems = [\"psp\"]\nexec = [\"/bin/e\", \"{gpu}\", \"{gpu_power}\", \"{vulkan}\"]\n",
        )?;
        for (gpu, gpu_power, vulkan, arguments) in [
            (
                Some("A GPU, 1.0"),
                Some(1638),
                Some(false),
                ["A GPU, 1.0", "1638", "false"],
            ),
            (None, None, None, ["unknown"; 3]),
        ] {
            let command = engine.command(&Placeholders {
                system: SystemId::Psp,
                content: "/g",
                files: "/g",
                installed: false,
                save_dir: "/s",
                picture: PictureSettings::default(),
                vibration: true,
                gpu,
                gpu_power,
                vulkan,
                program: &program(),
            });
            assert_eq!(command[1..], arguments);
        }
        Ok(())
    }

    #[test]
    fn command_substitutes_the_vibration_setting() -> TestResult {
        let engine = Engine::parse(
            "e",
            "systems = [\"gba\"]\nexec = [\"/bin/e\", \"--vibration\", \"{vibration}\"]\n",
        )?;
        let on = engine.command(&Placeholders {
            system: SystemId::Gba,
            content: "/g",
            files: "/g",
            installed: false,
            save_dir: "/s",
            picture: PictureSettings::default(),
            vibration: true,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(on, ["/bin/e", "--vibration", "true"]);
        let off = engine.command(&Placeholders {
            system: SystemId::Gba,
            content: "/g",
            files: "/g",
            installed: false,
            save_dir: "/s",
            picture: PictureSettings::default(),
            vibration: false,
            gpu: None,
            gpu_power: None,
            vulkan: None,
            program: &program(),
        });
        assert_eq!(off, ["/bin/e", "--vibration", "false"]);
        Ok(())
    }

    #[test]
    fn load_ignores_files_that_are_not_toml() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), "a.toml", &manifest("\"gba\""))?;
        write(dir.path(), "b.txt", "not a manifest")?;
        write(dir.path(), "c.toml.bak", "not a manifest")?;
        write(dir.path(), "README", "not a manifest")?;
        let engines = Engines::load(dir.path())?;
        assert!(engines.refused().is_empty());
        assert_eq!(engines.for_system(SystemId::Gba).map(Engine::id), Some("a"));
        Ok(())
    }

    #[test]
    fn load_fails_when_the_directory_is_missing() -> TestResult {
        let dir = tempfile::tempdir()?;
        assert!(Engines::load(&dir.path().join("absent")).is_err());
        Ok(())
    }

    #[test]
    fn load_refuses_a_broken_manifest_and_keeps_the_others() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), "good.toml", &manifest("\"gba\""))?;
        write(dir.path(), "broken.toml", "systems = [\"gba\"]\n")?;
        let engines = Engines::load(dir.path())?;
        assert_eq!(
            engines.for_system(SystemId::Gba).map(Engine::id),
            Some("good")
        );
        let [refused] = engines.refused() else {
            return Err("expected exactly one refused manifest".into());
        };
        assert_eq!(refused.path, dir.path().join("broken.toml"));
        assert!(matches!(refused.error, ManifestError::Syntax(_)));
        Ok(())
    }

    #[test]
    fn load_refuses_both_manifests_claiming_the_same_system() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), "one.toml", &manifest("\"gba\", \"nes\""))?;
        write(dir.path(), "two.toml", &manifest("\"gba\""))?;
        write(dir.path(), "three.toml", &manifest("\"md\""))?;
        let engines = Engines::load(dir.path())?;

        assert!(engines.for_system(SystemId::Gba).is_none());
        assert!(engines.for_system(SystemId::Nes).is_none());
        assert_eq!(
            engines.for_system(SystemId::Md).map(Engine::id),
            Some("three")
        );
        assert_eq!(
            engines.refused(),
            [
                RefusedManifest {
                    path: dir.path().join("one.toml"),
                    error: ManifestError::SystemClaimedTwice {
                        system: SystemId::Gba,
                        other: "two".to_owned(),
                    },
                },
                RefusedManifest {
                    path: dir.path().join("two.toml"),
                    error: ManifestError::SystemClaimedTwice {
                        system: SystemId::Gba,
                        other: "one".to_owned(),
                    },
                },
            ]
        );
        Ok(())
    }

    #[test]
    fn load_sorts_refused_manifests_by_path() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), "m-broken.toml", "")?;
        write(dir.path(), "a-dup.toml", &manifest("\"gba\""))?;
        write(dir.path(), "z-dup.toml", &manifest("\"gba\""))?;
        write(dir.path(), "b-broken.toml", "")?;
        let engines = Engines::load(dir.path())?;
        let names: Vec<_> = engines
            .refused()
            .iter()
            .filter_map(|refused| refused.path.file_name()?.to_str())
            .collect();
        assert_eq!(
            names,
            ["a-dup.toml", "b-broken.toml", "m-broken.toml", "z-dup.toml"]
        );
        Ok(())
    }

    #[test]
    fn load_refuses_a_manifest_whose_stem_is_not_an_engine_id() -> TestResult {
        let dir = tempfile::tempdir()?;
        write(dir.path(), "Bad_Name.toml", &manifest("\"gba\""))?;
        let engines = Engines::load(dir.path())?;
        assert!(engines.for_system(SystemId::Gba).is_none());
        assert!(matches!(
            engines.refused(),
            [RefusedManifest {
                error: ManifestError::InvalidId(_),
                ..
            }]
        ));
        Ok(())
    }
}
