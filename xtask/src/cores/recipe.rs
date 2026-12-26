//! A recipe: `cores/<core>/recipe.toml` or `libraries/<library>/recipe.toml`.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use hearth_games::SystemId;
use serde::{Deserialize, Deserializer, de::Error as _};

use crate::licenses::rule;

/// How to fetch, build and license one libretro core, or a library of Hearth's engines.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The systems the core runs, as in the engine manifest; none for a library.
    #[serde(default, deserialize_with = "systems")]
    pub systems: Vec<SystemId>,
    /// Git repository of the source.
    pub source: String,
    /// The full commit the core is built from.
    pub commit: String,
    /// Whether the build needs the source's Git submodules, fetched
    /// recursively at the commits the source records.
    #[serde(default)]
    pub submodules: bool,
    /// SPDX expression of the core's licence and that of everything built into it.
    pub license: String,
    /// Commands run in order from the source directory, as argument vectors.
    /// `{jobs}` stands for the number of parallel jobs.
    pub build: Vec<Vec<String>>,
    /// The built library, relative to the source directory.
    pub output: PathBuf,
    /// Licence files installed beside the library, relative to the source directory.
    pub license_files: Vec<PathBuf>,
    /// The files of its own the core reads while it runs: each file's path in
    /// the source, and its path in the directory the game host gives the core
    /// as its system directory.
    #[serde(default)]
    pub data: BTreeMap<PathBuf, PathBuf>,
    /// The libraries of the image that the built one links against, beside the
    /// runtimes that any may.
    #[serde(default)]
    pub links: Vec<String>,
    /// Files compiled in whose licence could not be checked, relative to the
    /// source directory. The record of what is cleared or left out before a
    /// release.
    #[serde(default)]
    pub unverified: Vec<PathBuf>,
}

fn systems<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<SystemId>, D::Error> {
    Vec::<String>::deserialize(deserializer)?
        .iter()
        .map(|system| system.parse().map_err(D::Error::custom))
        .collect()
}

impl Recipe {
    /// Parses and validates a recipe.
    pub fn parse(text: &str) -> Result<Self> {
        let recipe: Self = toml::from_str(text).context("invalid recipe")?;
        recipe.validate()?;
        Ok(recipe)
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.source.starts_with("https://"),
            "source {:?} is not an https:// URL",
            self.source
        );
        ensure!(
            is_full_commit(&self.commit),
            "commit {:?} is not a full commit hash (40 lowercase hexadecimal digits)",
            self.commit
        );
        rule::check(&self.license)?;
        ensure!(!self.build.is_empty(), "no build command");
        ensure!(
            self.build.iter().all(|command| !command.is_empty()),
            "an empty build command"
        );
        ensure!(
            self.output.file_name().is_some(),
            "output {} is not a file",
            self.output.display()
        );
        ensure!(!self.license_files.is_empty(), "no licence file");
        for path in std::iter::once(&self.output)
            .chain(&self.license_files)
            .chain(&self.unverified)
            .chain(self.data.keys())
        {
            if !is_inside(path) {
                bail!("{} is not a path inside the source", path.display());
            }
        }
        for path in self.data.values() {
            ensure!(
                is_inside(path),
                "{} is not a path inside the core's data",
                path.display()
            );
        }
        Ok(())
    }
}

pub fn is_full_commit(commit: &str) -> bool {
    commit.len() == 40
        && commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether `path` is relative and stays under its root.
fn is_inside(path: &Path) -> bool {
    path.components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECIPE: &str = r#"
systems = ["gba"]
source = "https://example.org/core"
commit = "0756cfb071bf1031b60777cfa02efa360a015c32"
license = "MPL-2.0 AND BSD-3-Clause"
build = [["make", "-j{jobs}"], ["strip", "core.so"]]
output = "build/core.so"
license_files = ["LICENSE", "third-party/LICENSE.txt"]
unverified = ["src/font.c"]
"#;

    fn error(text: &str) -> String {
        Recipe::parse(text)
            .err()
            .map_or_else(|| "accepted".to_owned(), |error| format!("{error:#}"))
    }

    #[test]
    fn a_recipe_is_parsed() -> Result<()> {
        let recipe = Recipe::parse(RECIPE)?;
        assert_eq!(recipe.systems, [SystemId::Gba]);
        assert!(!recipe.submodules);
        assert_eq!(recipe.build[0], ["make", "-j{jobs}"]);
        assert_eq!(recipe.output, Path::new("build/core.so"));
        assert_eq!(recipe.license_files.len(), 2);
        assert_eq!(recipe.unverified, [Path::new("src/font.c")]);
        Ok(())
    }

    #[test]
    fn a_recipe_asks_for_the_submodules() -> Result<()> {
        assert!(Recipe::parse(&format!("submodules = true\n{RECIPE}"))?.submodules);
        Ok(())
    }

    #[test]
    fn a_short_or_uppercase_commit_is_refused() {
        let short = RECIPE.replace("0756cfb071bf1031b60777cfa02efa360a015c32", "0756cfb");
        assert!(error(&short).contains("full commit"), "{}", error(&short));
        let upper = RECIPE.replace("0756cfb0", "0756CFB0");
        assert!(error(&upper).contains("full commit"));
        let branch = RECIPE.replace("0756cfb071bf1031b60777cfa02efa360a015c32", "master");
        assert!(error(&branch).contains("full commit"));
    }

    #[test]
    fn a_refused_licence_is_refused() {
        let recipe = RECIPE.replace("MPL-2.0 AND BSD-3-Clause", "GPL-2.0-only");
        assert!(error(&recipe).contains("ADR 0022"), "{}", error(&recipe));
    }

    #[test]
    fn an_unknown_system_or_key_is_refused() {
        assert!(error(&RECIPE.replace("gba", "atari")).contains("atari"));
        assert!(error(&format!("{RECIPE}extra = 1")).contains("extra"));
    }

    #[test]
    fn a_missing_key_is_refused() {
        assert!(
            error(&RECIPE.replace("source = \"https://example.org/core\"\n", ""))
                .contains("source")
        );
    }

    #[test]
    fn a_source_that_is_not_https_is_refused() {
        assert!(error(&RECIPE.replace("https://", "git://")).contains("https://"));
    }

    #[test]
    fn build_commands_must_exist_and_be_non_empty() {
        assert!(
            error(&RECIPE.replace(r#"[["make", "-j{jobs}"], ["strip", "core.so"]]"#, "[]"))
                .contains("no build command")
        );
        assert!(
            error(&RECIPE.replace(r#"["strip", "core.so"]"#, "[]")).contains("empty build command")
        );
    }

    #[test]
    fn paths_must_stay_inside_the_source() {
        assert!(
            error(&RECIPE.replace("build/core.so", "/usr/lib/core.so"))
                .contains("inside the source")
        );
        assert!(
            error(&RECIPE.replace("\"LICENSE\"", "\"../LICENSE\"")).contains("inside the source")
        );
        assert!(error(&RECIPE.replace("src/font.c", "/etc/font.c")).contains("inside the source"));
    }

    #[test]
    fn a_recipe_installs_the_data_of_the_core() -> Result<()> {
        let data = |from: &str, to: &str| format!("{RECIPE}[data]\n{from:?} = {to:?}\n");
        let recipe = Recipe::parse(&data("assets/games.ini", "Core/games.ini"))?;
        assert_eq!(
            recipe.data[Path::new("assets/games.ini")],
            Path::new("Core/games.ini")
        );
        assert!(error(&data("../games.ini", "games.ini")).contains("inside the source"));
        assert!(error(&data("games.ini", "/games.ini")).contains("inside the core's data"));
        Ok(())
    }

    #[test]
    fn unverified_files_are_optional() -> Result<()> {
        let recipe = RECIPE.replace("unverified = [\"src/font.c\"]\n", "");
        assert!(Recipe::parse(&recipe)?.unverified.is_empty());
        Ok(())
    }

    #[test]
    fn at_least_one_licence_file_is_needed() {
        let recipe = RECIPE.replace(r#"["LICENSE", "third-party/LICENSE.txt"]"#, "[]");
        assert!(error(&recipe).contains("no licence file"));
    }
}
