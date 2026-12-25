//! The crates linked into programs, by Cargo's resolution of their lock file.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use super::files::{copy, files_under};
use super::rule;
use crate::spawn_error;

/// The crates that programs are built from, each with its licence texts.
pub struct Graph {
    pub crates: Vec<Crate>,
    /// Directories of the crates of the programs' own workspace.
    pub own: Vec<PathBuf>,
    /// The crates that `crates.toml` names and no program is built from.
    pub unused: BTreeSet<String>,
}

/// A crate from outside of the workspace.
pub struct Crate {
    /// Name and version, as in `serde-1.0.228`.
    id: String,
    /// Each text, and the path it is installed at in the crate's directory.
    texts: Vec<(PathBuf, PathBuf)>,
}

/// `crates.toml`: the texts of the crates published without one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Supplements {
    text: Vec<Supplement>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Supplement {
    /// The text, beside `crates.toml`.
    file: PathBuf,
    crates: Vec<String>,
    /// The address it was copied from, in the crates' repository.
    #[serde(rename = "source")]
    _source: String,
}

/// The part of `cargo metadata` used here.
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    license: Option<String>,
    manifest_path: PathBuf,
    /// Where it comes from, unless it is a crate of the workspace.
    source: Option<String>,
}

impl Graph {
    /// The crates that `packages` of the workspace at `workspace` are
    /// built from. Fails for a crate whose licence the rule refuses, or which has
    /// no licence text, neither in its own files nor in `supplements`.
    pub fn load(workspace: &Path, packages: &[&str], supplements: &Path) -> Result<Self> {
        let metadata = cargo(
            workspace,
            &["metadata", "--locked", "--format-version", "1"],
        )?;
        let metadata: Metadata =
            serde_json::from_slice(&metadata).context("unexpected output of `cargo metadata`")?;
        let mut tree = vec!["tree", "--locked", "--edges", "normal", "--prefix", "none"];
        for package in packages {
            tree.extend(["--package", package]);
        }
        let tree = String::from_utf8(cargo(workspace, &tree)?)
            .context("unexpected output of `cargo tree`")?;
        Self::resolve(&metadata.packages, &linked(&tree)?, supplements)
    }

    fn resolve(
        packages: &[Package],
        linked: &BTreeSet<(&str, &str)>,
        supplements: &Path,
    ) -> Result<Self> {
        let path = supplements.join("crates.toml");
        let text = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        let Supplements { text } =
            toml::from_str(&text).with_context(|| path.display().to_string())?;
        let supplied: BTreeMap<&str, &Path> = text
            .iter()
            .flat_map(|text| {
                let file = text.file.as_path();
                text.crates.iter().map(move |name| (name.as_str(), file))
            })
            .collect();

        let mut used = BTreeSet::new();
        let mut crates = Vec::new();
        let mut own = Vec::new();
        let mut problems = Vec::new();
        for (name, version) in linked {
            let id = format!("{name}-{version}");
            let mut found = packages
                .iter()
                .filter(|package| package.name == *name && package.version == *version);
            let (Some(package), None) = (found.next(), found.next()) else {
                bail!("{id} is not one package of the lock file");
            };
            let directory = package
                .manifest_path
                .parent()
                .with_context(|| format!("{id} has no directory"))?;
            if package.source.is_none() {
                own.push(directory.to_owned());
                continue;
            }
            match &package.license {
                Some(license) => {
                    if let Err(error) = rule::check_crate(license) {
                        problems.push(format!("{id}: {error}"));
                    }
                }
                None => problems.push(format!("{id} declares no licence")),
            }
            used.insert(*name);
            let texts = texts(directory)?;
            let mut installed: Vec<_> = texts
                .iter()
                .map(|text| (directory.join(text), text.clone()))
                .collect();
            match (texts.iter().any(|text| is_own(text)), supplied.get(name)) {
                (true, None) => {}
                (false, Some(file)) => {
                    let from = supplements.join(file);
                    if !from.is_file() {
                        problems.push(format!("{} is missing", from.display()));
                    }
                    installed.push((from, file.to_path_buf()));
                }
                (false, None) => problems.push(format!(
                    "{id} is published without its licence text: add it to {}",
                    path.display()
                )),
                (true, Some(_)) => problems.push(format!(
                    "{id} is now published with its licence text: remove it from {}",
                    path.display()
                )),
            }
            crates.push(Crate {
                id,
                texts: installed,
            });
        }
        ensure!(problems.is_empty(), "{}", problems.join("\n"));
        let unused = supplied
            .keys()
            .filter(|name| !used.contains(*name))
            .map(|name| (*name).to_owned())
            .collect();
        Ok(Self {
            crates,
            own,
            unused,
        })
    }

    /// Installs the texts of every crate under `licenses`, in `crates/<id>/`.
    pub fn install(&self, licenses: &Path) -> Result<()> {
        for krate in &self.crates {
            let to = licenses.join("crates").join(&krate.id);
            for (from, name) in &krate.texts {
                copy(from, &to.join(name), 0o644)?;
            }
        }
        Ok(())
    }
}

/// The names and versions of the packages in the output of `cargo tree`.
fn linked(tree: &str) -> Result<BTreeSet<(&str, &str)>> {
    tree.lines()
        // An empty line separates the trees of two programs.
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut words = line.split(' ');
            words
                .next()
                .zip(words.next().and_then(|version| version.strip_prefix('v')))
                .with_context(|| format!("unexpected line of `cargo tree`: {line:?}"))
        })
        .collect()
}

/// The licence texts and notices among the files of a crate, those of the code it
/// bundles included.
fn texts(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files = files_under(directory)?;
    files.retain(|file| is_text(file));
    Ok(files)
}

/// Whether a licence text is the crate's, and not that of code it bundles: it is
/// at the crate's root, or in the `LICENSES` directory there.
fn is_own(text: &Path) -> bool {
    text.parent()
        .is_some_and(|parent| parent == Path::new("") || parent == Path::new("LICENSES"))
}

/// Whether a file is a licence text or a notice, by its name.
fn is_text(file: &Path) -> bool {
    let is_code = file
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| ["rs", "c", "h", "cc", "cpp", "hpp", "toml"].contains(&extension));
    let in_licenses = file
        .parent()
        .is_some_and(|parent| parent.ends_with("LICENSES"));
    let name = file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let is_named = [
        "license",
        "licence",
        "copying",
        "copyright",
        "notice",
        "unlicense",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix));
    !is_code && (in_licenses || is_named)
}

/// The directory of the Rust toolchain in use.
pub fn sysroot() -> Result<PathBuf> {
    let sysroot = output(Command::new("rustc").args(["--print", "sysroot"]))?;
    let sysroot = String::from_utf8(sysroot).context("unexpected output of `rustc`")?;
    Ok(PathBuf::from(sysroot.trim_end()))
}

fn cargo(workspace: &Path, args: &[&str]) -> Result<Vec<u8>> {
    output(Command::new("cargo").current_dir(workspace).args(args))
}

/// Runs a command and returns what it prints. Fails on a non-zero exit status.
fn output(command: &mut Command) -> Result<Vec<u8>> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|error| spawn_error(&program, error))?;
    ensure!(
        output.status.success(),
        "`{program}` failed with {}",
        output.status
    );
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = "\
app v0.1.0 (/src/app)
full v1.0.0
macros v2.0.0 (proc-macro)
full v1.0.0 (*)

tool v0.1.0 (/src/tool)
bare v0.3.0
";

    struct Fixture {
        root: tempfile::TempDir,
        packages: Vec<Package>,
    }

    impl Fixture {
        /// The packages of [`TREE`], of which `bare` only has the text of code it bundles.
        fn new() -> Result<Self> {
            let root = tempfile::tempdir()?;
            let mut packages = Vec::new();
            for (name, version, text) in [
                ("app", "0.1.0", None),
                ("tool", "0.1.0", None),
                ("full", "1.0.0", Some("LICENSE-MIT")),
                ("macros", "2.0.0", Some("LICENSES/MIT.txt")),
                ("bare", "0.3.0", Some("vendor/LICENSE")),
                ("unused", "1.0.0", None),
            ] {
                let directory = root.path().join(name);
                fs::create_dir(&directory)?;
                fs::write(directory.join("license.rs"), "")?;
                if let Some(text) = text {
                    let text = directory.join(text);
                    fs::create_dir_all(text.parent().context("no parent")?)?;
                    fs::write(text, name)?;
                }
                packages.push(Package {
                    name: name.to_owned(),
                    version: version.to_owned(),
                    license: Some("MIT OR Apache-2.0".to_owned()),
                    manifest_path: directory.join("Cargo.toml"),
                    source: (!["app", "tool"].contains(&name)).then(|| "registry".to_owned()),
                });
            }
            fs::write(root.path().join("bare.txt"), "bare")?;
            Ok(Self { root, packages })
        }

        fn resolve(&self, listed: &[&str]) -> Result<Graph> {
            let text: String = listed
                .iter()
                .map(|name| {
                    format!("[[text]]\nfile = \"bare.txt\"\ncrates = [\"{name}\"]\nsource = \"\"\n")
                })
                .collect();
            let text = if listed.is_empty() {
                "text = []"
            } else {
                &text
            };
            fs::write(self.root.path().join("crates.toml"), text)?;
            Graph::resolve(&self.packages, &linked(TREE)?, self.root.path())
        }

        fn error(&self, listed: &[&str]) -> String {
            self.resolve(listed)
                .err()
                .map_or_else(|| "accepted".to_owned(), |error| format!("{error:#}"))
        }
    }

    #[test]
    fn every_linked_crate_is_installed_with_its_texts() -> Result<()> {
        let fixture = Fixture::new()?;
        let graph = fixture.resolve(&["bare"])?;
        assert_eq!(
            graph.own,
            ["app", "tool"].map(|name| fixture.root.path().join(name))
        );
        let licenses = tempfile::tempdir()?;
        graph.install(licenses.path())?;
        assert_eq!(
            files_under(licenses.path())?,
            [
                "crates/bare-0.3.0/bare.txt",
                "crates/bare-0.3.0/vendor/LICENSE",
                "crates/full-1.0.0/LICENSE-MIT",
                "crates/macros-2.0.0/LICENSES/MIT.txt",
            ]
            .map(PathBuf::from)
        );
        Ok(())
    }

    #[test]
    fn a_crate_without_a_text_is_refused() -> Result<()> {
        let error = Fixture::new()?.error(&[]);
        assert!(error.contains("bare-0.3.0 is published without"), "{error}");
        Ok(())
    }

    #[test]
    fn a_listed_text_that_is_missing_is_refused() -> Result<()> {
        let fixture = Fixture::new()?;
        fs::remove_file(fixture.root.path().join("bare.txt"))?;
        let error = fixture.error(&["bare"]);
        assert!(error.contains("bare.txt is missing"), "{error}");
        Ok(())
    }

    #[test]
    fn a_listed_text_that_is_not_needed_is_told() -> Result<()> {
        let fixture = Fixture::new()?;
        let error = fixture.error(&["bare", "full"]);
        assert!(error.contains("full-1.0.0 is now published"), "{error}");
        let graph = fixture.resolve(&["bare", "unused"])?;
        assert_eq!(graph.unused, BTreeSet::from(["unused".to_owned()]));
        Ok(())
    }

    #[test]
    fn a_crate_with_a_refused_licence_or_none_is_refused() -> Result<()> {
        let mut fixture = Fixture::new()?;
        for package in &mut fixture.packages {
            match package.name.as_str() {
                "full" => package.license = Some("GPL-2.0-only".to_owned()),
                "macros" => package.license = None,
                _ => {}
            }
        }
        let error = fixture.error(&["bare"]);
        assert!(error.contains("full-1.0.0: licence"), "{error}");
        assert!(
            error.contains("macros-2.0.0 declares no licence"),
            "{error}"
        );
        Ok(())
    }
}
