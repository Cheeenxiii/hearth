//! The files of one commit of a Git repository.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};

use super::limited;
use super::recipe::Hash;
use crate::{output, run_command, spawn_error};

/// The commit of a Git repository.
pub struct Checkout {
    /// Where it was fetched from.
    address: String,
    /// Git's own files, outside the sources.
    git_dir: PathBuf,
    /// What Git calls it there.
    revision: String,
}

impl Checkout {
    pub fn fetch(address: &str, kind: &str, reference: &str, git_dir: PathBuf) -> Result<Self> {
        run_command(
            Command::new("git")
                .args(["init", "--quiet", "--bare"])
                .arg(&git_dir),
        )?;
        // As `makepkg` does: an archive then has every file, unchanged, even those that the
        // project leaves out of its releases.
        let info = git_dir.join("info");
        fs::create_dir_all(&info)?;
        fs::write(info.join("attributes"), "* -export-subst -export-ignore\n")?;
        let checkout = Self {
            address: address.to_owned(),
            git_dir,
            revision: "FETCH_HEAD".to_owned(),
        };
        // A recipe may call a commit a tag.
        let named = match kind {
            "tag" if !is_commit(reference) => format!("refs/tags/{reference}"),
            "tag" | "commit" if is_hexadecimal(reference) => reference.to_owned(),
            _ => bail!("{kind} {reference} does not name one version"),
        };
        let fetch = |arguments: &[&str]| {
            let mut command = checkout.git();
            command
                .args([
                    "-c",
                    "http.lowSpeedLimit=1000",
                    "-c",
                    "http.lowSpeedTime=300",
                ])
                .args(["fetch", "--quiet", "--no-tags"])
                .args(arguments);
            command
        };
        if run_command(&mut fetch(&[
            "--depth",
            "1",
            "--end-of-options",
            address,
            &named,
        ]))
        .is_ok()
        {
            return Ok(checkout);
        }
        // Some servers only give whole histories, or no commit by its hash.
        run_command(&mut fetch(&["--end-of-options", address, "+refs/*:refs/*"]))?;
        let commit = format!("{named}^{{commit}}");
        run_command(checkout.git().args(["cat-file", "-e", &commit]))?;
        Ok(Self {
            revision: named,
            ..checkout
        })
    }

    /// A commit of the repository whose files Git keeps in `git_dir`.
    pub fn local(git_dir: &Path, commit: &str) -> Self {
        Self {
            address: String::new(),
            git_dir: git_dir.to_owned(),
            revision: commit.to_owned(),
        }
    }

    fn git(&self) -> Command {
        let mut command = limited("git");
        command.arg("--git-dir").arg(&self.git_dir);
        command
    }

    /// Checks the hash that `makepkg` gives a commit: that of its archive.
    pub fn check(&self, hash: &Hash) -> Result<()> {
        let mut git = self
            .git()
            .args(["-c", "core.abbrev=no", "archive", "--format=tar"])
            .arg(&self.revision)
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|err| spawn_error("git", err))?;
        let archive = git.stdout.take().context("`git` has no output")?;
        let computed = output(Command::new(hash.program).stdin(archive));
        ensure!(git.wait()?.success(), "`git archive` failed");
        hash.check(&computed?)
    }

    /// Writes the files of the commit.
    pub fn copy(&self, directory: &Path) -> Result<()> {
        self.copy_tree(&self.revision, directory)
    }

    /// Writes those of one of its directories.
    pub fn copy_part(&self, path: &str, directory: &Path) -> Result<()> {
        self.copy_tree(&format!("{}:{path}", self.revision), directory)
    }

    fn copy_tree(&self, tree: &str, directory: &Path) -> Result<()> {
        fs::create_dir_all(directory)
            .with_context(|| format!("failed to create {}", directory.display()))?;
        let mut git = self
            .git()
            .args(["archive", "--format=tar", tree])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|err| spawn_error("git", err))?;
        let archive = git.stdout.take().context("`git` has no output")?;
        let extracted = run_command(
            Command::new("tar")
                .args(["--extract", "--directory"])
                .arg(directory)
                .stdin(archive),
        );
        ensure!(git.wait()?.success(), "`git archive` failed");
        extracted
    }

    /// Writes the files of the commit's submodules, and of theirs, in `directory`, which has
    /// those of the commit, but for the submodules in the directories `unused`. `work` is for
    /// files on the way.
    pub fn copy_submodules(&self, directory: &Path, unused: &[String], work: &Path) -> Result<()> {
        let mut submodules = self.submodules()?;
        for unused in unused {
            let count = submodules.len();
            submodules.retain(|submodule| !Path::new(&submodule.path).starts_with(unused));
            ensure!(submodules.len() < count, "no submodule is in {unused}");
        }
        for submodule in submodules {
            let address = submodule.address.with_context(|| {
                format!("{} does not say where {} is", self.address, submodule.path)
            })?;
            ensure!(is_remote(&address), "{address} is not on a server");
            let git_dir = tempfile::tempdir_in(work)?;
            let checkout = Self::fetch(
                &address,
                "commit",
                &submodule.commit,
                git_dir.path().join("git"),
            )
            .with_context(|| format!("failed to fetch {address}"))?;
            let directory = inside(directory, &submodule.path)?;
            checkout.copy(&directory)?;
            checkout.copy_submodules(&directory, &[], work)?;
        }
        Ok(())
    }

    /// The submodules of the commit.
    pub fn submodules(&self) -> Result<Vec<Submodule>> {
        let tree = output(self.git().args(["ls-tree", "-r", "-z", &self.revision]))?;
        let tree = String::from_utf8_lossy(&tree);
        // `<mode> <type> <hash>\t<path>`
        let entries: Vec<(&str, &str)> = tree
            .split('\0')
            .filter_map(|entry| entry.strip_prefix("160000 commit "))
            .filter_map(|entry| entry.split_once('\t'))
            .collect();
        let described = tree
            .split('\0')
            .any(|entry| entry.ends_with("\t.gitmodules"));
        if entries.is_empty() || !described {
            return Ok(submodules(&self.address, &entries, ""));
        }
        let modules = output(self.git().args([
            "config",
            "-z",
            "--blob",
            &format!("{}:.gitmodules", self.revision),
            "--get-regexp",
            r"^submodule\..*\.(path|url)$",
        ]))?;
        Ok(submodules(
            &self.address,
            &entries,
            &String::from_utf8_lossy(&modules),
        ))
    }
}

/// A repository whose commit another one records.
#[derive(PartialEq, Eq, Debug)]
pub struct Submodule {
    pub path: String,
    /// Unless the repository leaves it out.
    pub address: Option<String>,
    pub commit: String,
}

/// The submodules of the repository at `parent`: `entries` has the commits and the paths,
/// `modules` the values `submodule.<name>.path` and `submodule.<name>.url`, each after the
/// line of its name and before a zero.
fn submodules(parent: &str, entries: &[(&str, &str)], modules: &str) -> Vec<Submodule> {
    let values = |field: &'static str| {
        modules.split('\0').filter_map(move |entry| {
            let (key, value) = entry.split_once('\n')?;
            Some((key.strip_suffix(field)?, value))
        })
    };
    entries
        .iter()
        .map(|(commit, path)| {
            let address = values(".path")
                .find(|(_, value)| value == path)
                .and_then(|(module, _)| values(".url").find(|(name, _)| *name == module));
            Submodule {
                path: (*path).to_owned(),
                address: address.map(|(_, address)| resolve(parent, address)),
                commit: (*commit).to_owned(),
            }
        })
        .collect()
}

/// The address of a submodule, which may be relative to that of the repository.
fn resolve(parent: &str, address: &str) -> String {
    let mut base = parent.trim_end_matches('/');
    let mut rest = address;
    loop {
        if let Some(next) = rest.strip_prefix("../") {
            base = base.rsplit_once('/').map_or(base, |(start, _)| start);
            rest = next;
        } else if let Some(next) = rest.strip_prefix("./") {
            rest = next;
        } else if rest == address {
            return address.to_owned();
        } else {
            return format!("{base}/{rest}");
        }
    }
}

/// The path of a submodule in `directory`, where a repository must not reach further.
fn inside(directory: &Path, path: &str) -> Result<PathBuf> {
    let mut whole = directory.to_owned();
    for component in Path::new(path).components() {
        ensure!(
            matches!(component, Component::Normal(_)),
            "a submodule is outside of its repository, in {path}"
        );
        whole.push(component);
        ensure!(
            !whole.is_symlink(),
            "a submodule is behind a link, in {path}"
        );
    }
    Ok(whole)
}

/// Whether Git would ask a server for `address`, and run nothing that it names.
pub fn is_remote(address: &str) -> bool {
    ["https://", "http://", "git://"]
        .iter()
        .any(|scheme| address.starts_with(scheme))
}

fn is_commit(reference: &str) -> bool {
    reference.len() == 40 && is_hexadecimal(reference)
}

fn is_hexadecimal(reference: &str) -> bool {
    !reference.is_empty() && reference.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with a file that its releases leave out, a submodule and a tag.
    fn repository(directory: &Path) -> Result<String> {
        fs::write(directory.join("kept"), "kept")?;
        fs::write(directory.join("left-out"), "left out")?;
        fs::write(directory.join(".gitattributes"), "left-out export-ignore\n")?;
        fs::write(
            directory.join(".gitmodules"),
            "[submodule \"a library\"]\n\tpath = libs/one\n\turl = ../one.git\n",
        )?;
        let git = |arguments: &[&str]| {
            output(
                Command::new("git")
                    .arg("-C")
                    .arg(directory)
                    .args(["-c", "user.name=test", "-c", "user.email=test@example.org"])
                    .args(arguments),
            )
        };
        let one = "1".repeat(40);
        let two = "2".repeat(40);
        git(&["init", "--quiet"])?;
        git(&["add", "--all"])?;
        git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{one},libs/one"),
        ])?;
        git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{two},libs/two"),
        ])?;
        git(&["commit", "--quiet", "--message", "test"])?;
        git(&["tag", "v1"])?;
        Ok(String::from_utf8(git(&["rev-parse", "HEAD"])?)?
            .trim_end()
            .to_owned())
    }

    #[test]
    fn a_commit_has_all_its_files() -> Result<()> {
        let work = tempfile::tempdir()?;
        let source = work.path().join("source");
        fs::create_dir(&source)?;
        let commit = repository(&source)?;
        let address = source.display().to_string();

        for (kind, reference) in [("tag", "v1"), ("commit", &commit), ("tag", &commit)] {
            let work = tempfile::tempdir()?;
            let checkout = Checkout::fetch(&address, kind, reference, work.path().join("git"))?;
            let files = work.path().join("files");
            checkout.copy(&files)?;
            assert!(files.join("kept").is_file());
            assert!(files.join("left-out").is_file());
        }
        for (kind, reference) in [
            ("branch", "main"),
            ("commit", "--all"),
            ("tag", "v2"),
            ("commit", ""),
        ] {
            let git_dir = tempfile::tempdir()?;
            assert!(
                Checkout::fetch(&address, kind, reference, git_dir.path().join("git")).is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn a_submodule_without_an_address_is_not_forgotten() -> Result<()> {
        let work = tempfile::tempdir()?;
        let source = work.path().join("source");
        fs::create_dir(&source)?;
        let commit = repository(&source)?;
        let mut checkout = Checkout::local(&source.join(".git"), &commit);
        "https://example.org/team/tool".clone_into(&mut checkout.address);

        let submodules = checkout.submodules()?;
        let found: Vec<_> = submodules
            .iter()
            .map(|submodule| (submodule.path.as_str(), submodule.address.as_deref()))
            .collect();
        assert_eq!(
            found,
            [
                ("libs/one", Some("https://example.org/team/one.git")),
                ("libs/two", None)
            ]
        );
        let unused = |names: &[&str]| {
            let names: Vec<_> = names.iter().map(|name| (*name).to_owned()).collect();
            checkout.copy_submodules(&work.path().join("files"), &names, work.path())
        };
        assert!(unused(&["libs/one"]).is_err());
        assert!(unused(&["libs", "gone"]).is_err());
        unused(&["libs"])
    }

    #[test]
    fn a_submodule_stays_in_its_repository() -> Result<()> {
        let directory = tempfile::tempdir()?;
        std::os::unix::fs::symlink("/", directory.path().join("link"))?;
        for path in ["../out", "libs/../../out", "/out", "link/out"] {
            assert!(inside(directory.path(), path).is_err(), "{path}");
        }
        assert_eq!(
            inside(directory.path(), "libs/one")?,
            directory.path().join("libs/one")
        );
        Ok(())
    }

    #[test]
    fn an_address_is_relative_to_the_repository() {
        let resolved = |address| resolve("https://example.org/team/tool.git", address);
        assert_eq!(resolved("../../other/lib"), "https://example.org/other/lib");
        assert_eq!(resolved("./lib"), "https://example.org/team/tool.git/lib");
        assert_eq!(resolved("https://a.org/lib"), "https://a.org/lib");
    }
}
