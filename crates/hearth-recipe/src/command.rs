//! The command lines of a recipe, and what takes the place of their placeholders.

use std::collections::BTreeMap;

use hearth_games::DRIVES_DIR;

use crate::Recipe;

/// Where a program sees its own directory.
pub const PROGRAM: &str = "/run/hearth/program";
/// Where a program sees its home directory.
pub const HOME: &str = "/run/hearth/home";
/// Where a program sees the player's files that have no place of their own.
pub const FILES: &str = "/run/hearth/files";

/// A setting of the console that a program can be told as it starts.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Setting {
    Language,
    InterfaceSize,
    ReducedMotion,
    ButtonLabels,
    ConfirmButton,
    Picture,
    Surround,
    FillScreen,
    Vibration,
    /// The name of the profile, which the player typed.
    Player,
}

impl Setting {
    const ALL: [Self; 10] = [
        Self::Language,
        Self::InterfaceSize,
        Self::ReducedMotion,
        Self::ButtonLabels,
        Self::ConfirmButton,
        Self::Picture,
        Self::Surround,
        Self::FillScreen,
        Self::Vibration,
        Self::Player,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Language => "language",
            Self::InterfaceSize => "interface_size",
            Self::ReducedMotion => "reduced_motion",
            Self::ButtonLabels => "button_labels",
            Self::ConfirmButton => "confirm_button",
            Self::Picture => "picture",
            Self::Surround => "surround",
            Self::FillScreen => "fill_screen",
            Self::Vibration => "vibration",
            Self::Player => "player",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|setting| setting.as_str() == name)
    }

    /// Whether only an app may have it: the buttons a game shows are those of its recipe.
    pub(crate) fn is_for_apps(self) -> bool {
        matches!(self, Self::ButtonLabels | Self::ConfirmButton)
    }
}

/// The value of each setting, as Hearth writes it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SettingValues {
    pub language: String,
    pub interface_size: String,
    pub reduced_motion: String,
    pub button_labels: String,
    pub confirm_button: String,
    pub picture: String,
    pub surround: String,
    pub fill_screen: String,
    pub vibration: String,
    pub player: String,
}

impl SettingValues {
    fn get(&self, setting: Setting) -> &str {
        match setting {
            Setting::Language => &self.language,
            Setting::InterfaceSize => &self.interface_size,
            Setting::ReducedMotion => &self.reduced_motion,
            Setting::ButtonLabels => &self.button_labels,
            Setting::ConfirmButton => &self.confirm_button,
            Setting::Picture => &self.picture,
            Setting::Surround => &self.surround,
            Setting::FillScreen => &self.fill_screen,
            Setting::Vibration => &self.vibration,
            Setting::Player => &self.player,
        }
    }
}

/// An argument or a variable with its placeholders.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Template(Vec<Part>);

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    Text(String),
    Program,
    Home,
    Drives,
    /// The player's file with this id.
    File(String),
    Setting(Setting),
}

impl Template {
    /// Reads a text whose placeholders are names between braces, and says what is wrong with
    /// one that has others.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        let mut parts = Vec::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once('{') {
            let (name, after) = after
                .split_once('}')
                .ok_or("has a brace that does not close")?;
            if !before.is_empty() {
                parts.push(Part::Text(before.to_owned()));
            }
            parts.push(match name {
                "program" => Part::Program,
                "home" => Part::Home,
                "drives" => Part::Drives,
                _ => match (name.strip_prefix("file:"), Setting::parse(name)) {
                    (Some(id), _) => Part::File(id.to_owned()),
                    (None, Some(setting)) => Part::Setting(setting),
                    (None, None) => return Err(format!("has an unknown placeholder: {{{name}}}")),
                },
            });
            rest = after;
        }
        if !rest.is_empty() {
            parts.push(Part::Text(rest.to_owned()));
        }
        let has_brace = |part: &Part| matches!(part, Part::Text(text) if text.contains('}'));
        if parts.iter().any(has_brace) {
            return Err("has a brace that does not open".to_owned());
        }
        Ok(Self(parts))
    }

    pub(crate) fn parts(&self) -> &[Part] {
        &self.0
    }

    /// Whether it depends on the player or the console, which a preparation knows nothing of.
    fn is_personal(&self) -> bool {
        self.0
            .iter()
            .any(|part| matches!(part, Part::Setting(_) | Part::Drives))
    }
}

/// A command line of a recipe, ready to run.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Command {
    /// The program first.
    pub arguments: Vec<String>,
    pub environment: BTreeMap<String, String>,
}

impl Recipe {
    /// Whether the program receives the name of the player's profile.
    pub fn receives_player_name(&self) -> bool {
        let templates = self.exec.iter().chain(self.environment.values());
        templates
            .flat_map(Template::parts)
            .any(|part| *part == Part::Setting(Setting::Player))
    }

    /// What starts the program. `files` gives the extension of each of the player's files
    /// that is there, by its id; an argument or a variable that names another is left out.
    pub fn start(
        &self,
        files: &BTreeMap<String, Option<String>>,
        settings: &SettingValues,
    ) -> Command {
        self.command(&self.exec, files, Some(settings))
    }

    /// What prepares the player's files, for a recipe with a preparation. It is the same for
    /// every player, so it has none of the variables that hold a setting.
    pub fn preparation(&self, files: &BTreeMap<String, Option<String>>) -> Option<Command> {
        Some(self.command(self.prepare.as_ref()?, files, None))
    }

    fn command(
        &self,
        exec: &[Template],
        files: &BTreeMap<String, Option<String>>,
        settings: Option<&SettingValues>,
    ) -> Command {
        let fill = |template: &Template| self.fill(template, files, settings);
        let app_dir = self
            .app_dir()
            .map(|directory| ("APPDIR".to_owned(), directory));
        Command {
            arguments: exec.iter().filter_map(fill).collect(),
            environment: self
                .environment
                .iter()
                .filter(|(_, value)| settings.is_some() || !value.is_personal())
                .filter_map(|(name, value)| Some((name.clone(), fill(value)?)))
                .chain(app_dir)
                .collect(),
        }
    }

    /// Where the program finds what an AppImage holds, which its launch script is told when it
    /// runs packed.
    fn app_dir(&self) -> Option<String> {
        let image = self
            .downloads
            .iter()
            .find(|download| download.is_app_image())?;
        Some(match &image.into {
            Some(directory) => format!("{PROGRAM}/{directory}"),
            None => PROGRAM.to_owned(),
        })
    }

    /// The text of `template`; none when it names a file that is not there, or a setting
    /// without `settings`.
    fn fill(
        &self,
        template: &Template,
        files: &BTreeMap<String, Option<String>>,
        settings: Option<&SettingValues>,
    ) -> Option<String> {
        let mut text = String::new();
        for part in template.parts() {
            match part {
                Part::Text(part) => text.push_str(part),
                Part::Program => text.push_str(PROGRAM),
                Part::Home => text.push_str(HOME),
                Part::Drives => text.push_str(DRIVES_DIR),
                Part::File(id) => {
                    text.extend([FILES, "/", id]);
                    if let Some(extension) = files.get(id)? {
                        text.extend([".", extension]);
                    }
                }
                Part::Setting(setting) => {
                    let value = settings?.get(*setting);
                    text.push_str(match self.words.get(setting) {
                        Some(words) => words.by_value.get(value).unwrap_or(&words.other),
                        None => value,
                    });
                }
            }
        }
        Some(text)
    }
}
