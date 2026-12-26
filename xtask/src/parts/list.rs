//! `parts.toml`, and the versions that the files it names pin.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use super::{Follow, Image, Part, VERSION};
use crate::cores::{self, Component, libraries};

/// The actions and workflows of CI.
pub const CI: &str = ".github";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(rename = "core")]
    cores: Vec<CoreEntry>,
    #[serde(rename = "library")]
    libraries: Vec<RecipeEntry>,
    #[serde(rename = "part")]
    pub parts: Vec<Entry>,
}

/// A core of `cores/`: its recipe says the rest.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CoreEntry {
    name: String,
    follow: Follow,
}

/// What is built from a recipe, which says the rest: a library of `libraries/`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecipeEntry {
    name: String,
    #[serde(default)]
    images: Vec<Image>,
    follow: Follow,
    /// What shows that a new version works, for whoever updates it.
    test: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub name: String,
    source: Option<String>,
    version: Pin,
    commit: Option<Pin>,
    pub patches: Option<PathBuf>,
    /// The other commits and digests that files name for this part: the text around
    /// each.
    #[serde(default)]
    pub digests: BTreeMap<PathBuf, Vec<String>>,
    #[serde(default)]
    images: Vec<Image>,
    follow: Follow,
    /// What shows that a new version works, for whoever updates it.
    test: String,
}

/// Where a version is: the files that hold it, and the text around it in each.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    files: Vec<PathBuf>,
    text: String,
}

impl List {
    pub fn read(root: &Path) -> Result<Self> {
        toml::from_str(&read(root, Path::new("parts.toml"))?).context("parts.toml")
    }

    /// The parts with their versions.
    pub fn parts(self, root: &Path) -> Result<Vec<Part>> {
        let cores = cores::all(root)?.into_iter().map(|core| core.component);
        let entries = self
            .cores
            .into_iter()
            .map(|CoreEntry { name, follow }| RecipeEntry {
                name,
                images: vec![Image::X86_64, Image::Arm64],
                follow,
                test: "the tests of the cores".to_owned(),
            });
        let mut parts = built("cores", cores, entries)?;
        parts.extend(built("libraries", libraries::all(root)?, self.libraries)?);
        for entry in self.parts {
            let name = entry.name.clone();
            parts.push(entry.part(root).with_context(|| name)?);
        }
        parts.extend(actions(root)?);
        let mut names = BTreeSet::new();
        for part in &parts {
            ensure!(
                names.insert(&part.name),
                "two parts are named {}",
                part.name
            );
        }
        Ok(parts)
    }
}

/// The parts built from the recipes of `directory`, each with its entry.
fn built(
    directory: &str,
    components: impl IntoIterator<Item = Component>,
    entries: impl IntoIterator<Item = RecipeEntry>,
) -> Result<Vec<Part>> {
    let mut components: BTreeMap<_, _> = components
        .into_iter()
        .map(|component| (component.name.clone(), component))
        .collect();
    let mut parts = Vec::new();
    for RecipeEntry {
        name,
        images,
        follow,
        test,
    } in entries
    {
        let Component {
            recipe, patches, ..
        } = components
            .remove(&name)
            .with_context(|| format!("parts.toml names {name}, which is not in {directory}/"))?;
        parts.push(Part {
            name,
            source: Some(recipe.source),
            version: recipe.commit.clone(),
            commit: Some(recipe.commit),
            submodules: recipe.submodules,
            images,
            patches,
            follow,
            test,
        });
    }
    if let Some(name) = components.keys().next() {
        bail!("{directory}/{name} is not in parts.toml");
    }
    Ok(parts)
}

impl Entry {
    fn part(self, root: &Path) -> Result<Part> {
        let version = self.version.read(root)?;
        let commit = self.commit.map(|pin| pin.read(root)).transpose()?;
        if let Some(commit) = &commit {
            ensure!(
                cores::is_full_commit(commit),
                "{commit:?} is not a full commit"
            );
        }
        ensure!(
            self.images.is_empty() || (self.source.is_some() && commit.is_some()),
            "a part of an image needs the address and the commit of its source"
        );
        ensure!(
            self.source.is_some()
                || !matches!(self.follow, Follow::Releases(_) | Follow::Branch(_)),
            "it follows a source that it does not name"
        );
        let patches = self
            .patches
            .map(|directory| cores::patches(&root.join(directory)));
        Ok(Part {
            name: self.name,
            source: self.source,
            version,
            commit,
            submodules: false,
            images: self.images,
            patches: patches.transpose()?.unwrap_or_default(),
            follow: self.follow,
            test: self.test,
        })
    }
}

impl Pin {
    fn read(&self, root: &Path) -> Result<String> {
        let mut found = BTreeSet::new();
        for file in &self.files {
            let versions = versions(&read(root, file)?, &self.text)?;
            ensure!(
                !versions.is_empty(),
                "{} has no {:?}",
                file.display(),
                self.text
            );
            found.extend(versions);
        }
        one(&found).with_context(|| format!("{:?}", self.text))
    }
}

/// What stands for [`VERSION`] wherever `pattern` is in `text`, whose lines can end
/// anywhere: up to what follows it there, or up to a space if nothing does. A version
/// has no space.
fn versions(text: &str, pattern: &str) -> Result<BTreeSet<String>> {
    let (before, after) = pattern
        .split_once(VERSION)
        .with_context(|| format!("no {VERSION} for the version"))?;
    ensure!(!before.is_empty(), "nothing before the version");
    let text = one_line(text);
    Ok(text
        .match_indices(before)
        .map(|(at, _)| &text[at + before.len()..])
        .filter_map(|rest| match after {
            "" => rest.split(' ').next(),
            after => rest.split_once(after).map(|(version, _)| version),
        })
        .filter(|version| !version.is_empty() && !version.contains(' '))
        .map(str::to_owned)
        .collect())
}

/// `text` with one space for each run of spaces and ends of lines.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn one(versions: &BTreeSet<String>) -> Result<String> {
    match versions.iter().collect::<Vec<_>>()[..] {
        [version] => Ok(version.clone()),
        [] => bail!("no version"),
        _ => bail!("several versions: {versions:?}"),
    }
}

/// The actions that CI uses from other repositories, each at one commit, with its
/// version in a comment.
fn actions(root: &Path) -> Result<Vec<Part>> {
    let mut pins: BTreeMap<String, BTreeSet<(String, String)>> = BTreeMap::new();
    for file in tracked(root, &[CI])? {
        for action in read(root, &file)?.lines().filter_map(used) {
            let (repository, commit, version) =
                pinned(action).with_context(|| format!("{}: {action}", file.display()))?;
            pins.entry(repository)
                .or_default()
                .insert((commit, version));
        }
    }
    pins.into_iter()
        .map(|(repository, pins)| {
            let mut pins = pins.into_iter();
            let (Some((commit, version)), None) = (pins.next(), pins.next()) else {
                bail!("CI uses {repository} at several commits");
            };
            Ok(Part {
                source: Some(format!("https://github.com/{repository}")),
                name: repository,
                version,
                commit: Some(commit),
                submodules: false,
                images: Vec::new(),
                patches: Vec::new(),
                follow: Follow::Releases(format!("v{VERSION}")),
                test: "the workflows that use it".to_owned(),
            })
        })
        .collect()
}

/// The action of another repository that a line uses.
pub fn used(line: &str) -> Option<&str> {
    line.trim_start()
        .trim_start_matches("- ")
        .strip_prefix("uses: ")
        .filter(|action| !action.starts_with("./"))
}

/// The repository, the commit and the version of `owner/repository/path@commit # v1.2.3`.
fn pinned(action: &str) -> Result<(String, String, String)> {
    let (action, version) = action
        .split_once(" # v")
        .context("no version in a comment")?;
    let (path, commit) = action.split_once('@').context("no commit")?;
    ensure!(cores::is_full_commit(commit), "not a full commit");
    let repository: Vec<_> = path.split('/').take(2).collect();
    Ok((
        repository.join("/"),
        commit.to_owned(),
        version.trim().to_owned(),
    ))
}

/// The files that Git tracks and that match `pathspecs`.
pub fn tracked(root: &Path, pathspecs: &[&str]) -> Result<Vec<PathBuf>> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z", "--"])
        .args(pathspecs)
        .output()
        .map_err(|error| crate::spawn_error("git", error))?;
    ensure!(
        output.status.success(),
        "`git ls-files` failed with {}",
        output.status
    );
    Ok(String::from_utf8(output.stdout)?
        .split_terminator('\0')
        .map(PathBuf::from)
        .collect())
}

pub fn read(root: &Path, file: &Path) -> Result<String> {
    fs::read_to_string(root.join(file))
        .with_context(|| format!("failed to read {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_from_the_text_around_it() -> Result<()> {
        let read = |text, pattern| versions(text, pattern).and_then(|versions| one(&versions));
        assert_eq!(read("a\ncommit=12ab # new\n", "commit={}")?, "12ab");
        assert_eq!(read("tag=v11.0-native", "tag=v{}-native")?, "11.0");
        assert_eq!(read("x/1/a x/1/b", "x/{}/")?, "1");
        assert_eq!(read("at\ncommit `12`.", "at commit `{}`")?, "12");
        assert_eq!(read("# a comment\n# 1.2\nIMAGE: x", "# {} IMAGE:")?, "1.2");
        assert!(read("x/1/a x/2/b", "x/{}/").is_err());
        assert!(read("commit=", "commit={}").is_err());
        assert!(read("commit=1", "commit=").is_err());
        assert!(read("commit=1", "{}").is_err());
        Ok(())
    }

    #[test]
    fn an_action_has_a_commit_and_a_version() -> Result<()> {
        let commit = "0057852bfaa89a56745cba8c7296529d2fc39830";
        let action = format!("      - uses: actions/cache/save@{commit} # v4.3.0");
        let action = used(&action).context("not an action")?;
        assert_eq!(
            pinned(action)?,
            ("actions/cache".into(), commit.into(), "4.3.0".into())
        );
        assert!(pinned("actions/cache@v4 # v4.3.0").is_err());
        assert!(pinned(&format!("actions/cache@{commit}")).is_err());
        assert_eq!(used("uses: ./.github/actions/rust-cache"), None);
        Ok(())
    }
}
