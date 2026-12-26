//! Fetches the sources that a recipe names and checks them against the hashes it gives.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

use super::checkout::{Checkout, Submodule, is_remote};
use super::recipe::{Hash, Source};
use super::{Exceptions, Proton, limited};
use crate::{output, run_command};

/// Signatures of other sources. The hash of what they sign is enough here.
const SIGNATURES: [&str; 3] = [".sig", ".asc", ".sign"];

pub struct Fetcher<'a> {
    exceptions: &'a Exceptions,
}

/// A source in a repository, `git+https://example.org/tool.git?signed#tag=v1.2`.
#[derive(PartialEq, Eq, Debug)]
struct Repository {
    address: String,
    /// The kind of reference, such as `tag`, and its name. Without one, the source is a
    /// submodule of another, whose commit pins it.
    reference: Option<(String, String)>,
}

impl<'a> Fetcher<'a> {
    pub fn new(exceptions: &'a Exceptions) -> Self {
        Self { exceptions }
    }

    /// Puts `sources` in `directory`, beside the recipe. `proton` is what the recipe of Proton
    /// leaves to know. `work` is for files on the way.
    pub fn fetch(
        &self,
        sources: &[Source],
        proton: Option<&Proton>,
        directory: &Path,
        work: &Path,
    ) -> Result<()> {
        if let Some(proton) = proton {
            for address in proton.sources(sources)? {
                download(&address, &place(directory, last(&address))?)?;
            }
        }
        let mut checkouts = Vec::new();
        let mut submodules = Vec::new();
        for source in sources {
            let address = &source.address;
            if proton.is_some_and(|proton| proton.leaves_out(address)) {
                continue;
            }
            if !address.contains("://") {
                ensure!(
                    directory.join(address).is_file(),
                    "the recipe lacks its file {address}"
                );
            } else if let Some(moved) = self.exceptions.moved.get(address) {
                let hash = Hash {
                    program: "sha256sum",
                    value: moved.sha256.clone(),
                };
                let file = place(directory, last(&moved.address))?;
                checked_download(&moved.address, &hash, &file)?;
            } else if let Some(address) = address.strip_prefix("git+") {
                let repository = Repository::parse(address)?;
                let name = source.name.clone().unwrap_or_else(|| repository.name());
                let Some((kind, reference)) = &repository.reference else {
                    submodules.push((name, repository));
                    continue;
                };
                let git_dir = work.join(format!("git-{}", checkouts.len()));
                let checkout = Checkout::fetch(&repository.address, kind, reference, git_dir)
                    .with_context(|| format!("failed to fetch {address}"))?;
                if let Some(hash) = &source.hash {
                    checkout
                        .check(hash)
                        .with_context(|| format!("{address} is not what the recipe names"))?;
                }
                let directory = place(directory, &name)?;
                checkout.copy(&directory)?;
                if let Some(proton) = proton {
                    checkout.copy_submodules(&directory, &proton.unused, work)?;
                }
                checkouts.push(checkout);
            } else if let Some(address) = address.strip_prefix("hg+") {
                let repository = Repository::parse(address)?;
                let name = source.name.clone().unwrap_or_else(|| repository.name());
                let directory = place(directory, &name)?;
                mercurial(&repository, source.hash.as_ref(), &name, &directory, work)
                    .with_context(|| format!("failed to fetch {address}"))?;
            } else {
                file(source, directory)?;
            }
        }
        place_submodules(&submodules, checkouts, directory, work)
    }
}

fn file(source: &Source, directory: &Path) -> Result<()> {
    let address = &source.address;
    let name = source.name.as_deref().unwrap_or_else(|| last(address));
    let Some(hash) = &source.hash else {
        if SIGNATURES.iter().any(|end| name.ends_with(end)) {
            return Ok(());
        }
        bail!("the recipe has no hash that can be trusted for {address}");
    };
    checked_download(address, hash, &place(directory, name)?)
}

/// The path of `name` in `directory`, where nothing is yet. Recipes choose these names.
fn place(directory: &Path, name: &str) -> Result<PathBuf> {
    let mut components = Path::new(name).components();
    ensure!(
        matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none(),
        "{name} is not the name of a file"
    );
    let path = directory.join(name);
    ensure!(
        path.symlink_metadata().is_err(),
        "two sources are named {name}"
    );
    Ok(path)
}

impl Proton {
    /// The addresses of the sources of the files among `files` that come already built. Every
    /// file is either one of these or left out, so that none is published alone.
    fn sources(&self, files: &[Source]) -> Result<BTreeSet<String>> {
        let files: Vec<&str> = files
            .iter()
            .map(|source| source.address.as_str())
            .filter(|address| address.contains("://") && !address.starts_with("git+"))
            .collect();
        for start in self
            .left_out
            .iter()
            .chain(self.built.iter().map(|built| &built.address))
        {
            ensure!(
                files.iter().any(|file| file.starts_with(start)),
                "the recipe takes nothing from {start}"
            );
        }
        files
            .into_iter()
            .filter(|file| !self.leaves_out(file))
            .map(|file| {
                self.built
                    .iter()
                    .filter(|built| file.starts_with(&built.address))
                    .find_map(|built| {
                        let start = built.files.iter().find_map(|end| file.strip_suffix(end))?;
                        Some(format!("{start}{}", built.sources))
                    })
                    .with_context(|| format!("nothing says where the sources of {file} are"))
            })
            .collect()
    }

    fn leaves_out(&self, address: &str) -> bool {
        self.left_out.iter().any(|start| address.starts_with(start))
    }
}

/// Writes in `directory` the files of a repository of Mercurial, checked as `makepkg` does.
fn mercurial(
    repository: &Repository,
    hash: Option<&Hash>,
    name: &str,
    directory: &Path,
    work: &Path,
) -> Result<()> {
    let Some((kind, reference)) = &repository.reference else {
        bail!("it names no version");
    };
    ensure!(
        matches!(kind.as_str(), "tag" | "revision"),
        "a {kind} does not name one version"
    );
    // Mercurial puts everything in a directory that has the name of the clone, and the hash
    // depends on it.
    let clone = work.join("mercurial").join(name);
    fs::create_dir_all(work.join("mercurial"))?;
    run_command(
        limited("hg")
            .args(["clone", "--quiet", "--noupdate", "--"])
            .arg(&repository.address)
            .arg(&clone),
    )?;
    let archive = work.join("mercurial.tar");
    run_command(
        Command::new("hg")
            .arg("--repository")
            .arg(&clone)
            .args(["archive", "--type=tar", &format!("--rev={reference}"), "--"])
            .arg("-")
            .stdout(File::create(&archive)?),
    )?;
    if let Some(hash) = hash {
        hash.check(&output(Command::new(hash.program).arg(&archive))?)?;
    }
    fs::create_dir(directory)?;
    run_command(
        Command::new("tar")
            .args(["--extract", "--strip-components=1", "--file"])
            .arg(&archive)
            .arg("--directory")
            .arg(directory),
    )
}

/// Puts each of `submodules` in `directory`, at the commit that one of `checkouts`, or another
/// submodule, has for it. If they have several, the others go beside it, under their commit.
fn place_submodules(
    submodules: &[(String, Repository)],
    mut checkouts: Vec<Checkout>,
    directory: &Path,
    work: &Path,
) -> Result<()> {
    if submodules.is_empty() {
        return Ok(());
    }
    let mut placed: Vec<Vec<String>> = vec![Vec::new(); submodules.len()];
    let mut read = 0;
    while let Some(checkout) = checkouts.get(read) {
        read += 1;
        for pin in checkout.submodules()? {
            let wanted = submodules
                .iter()
                .zip(&mut placed)
                .find(|((_, repository), commits)| {
                    repository.is(&pin) && !commits.contains(&pin.commit)
                });
            let Some(((name, repository), commits)) = wanted else {
                continue;
            };
            let name = if commits.is_empty() {
                name.clone()
            } else {
                format!("{name}-{}", pin.commit)
            };
            let git_dir = work.join(format!("git-{}", checkouts.len()));
            let submodule = Checkout::fetch(&repository.address, "commit", &pin.commit, git_dir)
                .with_context(|| {
                    format!("failed to fetch {} of {}", pin.commit, repository.address)
                })?;
            submodule.copy(&place(directory, &name)?)?;
            checkouts.push(submodule);
            commits.push(pin.commit);
        }
    }
    for ((name, _), commits) in submodules.iter().zip(&placed) {
        ensure!(
            !commits.is_empty(),
            "no source says at which commit {name} is"
        );
    }
    Ok(())
}

impl Repository {
    /// The query, `signed`, may come before or after the reference.
    fn parse(address: &str) -> Result<Self> {
        let address = address.replace("?signed", "");
        let (address, reference) = match address.split_once('#') {
            Some((address, reference)) => (address, reference.split_once('=')),
            None => (address.as_str(), None),
        };
        ensure!(is_remote(address), "{address} is not on a server");
        Ok(Self {
            address: address.to_owned(),
            reference: reference.map(|(kind, name)| (kind.to_owned(), name.to_owned())),
        })
    }

    fn name(&self) -> String {
        last(&self.address).trim_end_matches(".git").to_owned()
    }

    /// Whether `submodule` is this repository. The name tells: a recipe may take it from
    /// another server.
    fn is(&self, submodule: &Submodule) -> bool {
        submodule
            .address
            .as_deref()
            .is_some_and(|address| last(address).trim_end_matches(".git") == self.name())
    }
}

impl Hash {
    /// Compares it with the output of its program.
    pub fn check(&self, computed: &[u8]) -> Result<()> {
        let computed = String::from_utf8_lossy(computed);
        let computed = computed.split_whitespace().next().unwrap_or_default();
        ensure!(
            computed == self.value,
            "its hash is {computed}, not {}",
            self.value
        );
        Ok(())
    }
}

fn checked_download(address: &str, hash: &Hash, file: &Path) -> Result<()> {
    download(address, file)?;
    let computed = output(Command::new(hash.program).arg(file))?;
    hash.check(&computed)
        .with_context(|| format!("{address} is not the expected file"))
}

fn download(address: &str, file: &Path) -> Result<()> {
    run_command(
        Command::new("curl")
            .args(["--fail", "--silent", "--show-error", "--location"])
            .args(["--proto", "=https,http,ftp", "--retry", "5", "--globoff"])
            .args([
                "--connect-timeout",
                "30",
                "--speed-limit",
                "1000",
                "--speed-time",
                "120",
            ])
            .arg("--output")
            .arg(file)
            .arg("--url")
            .arg(address),
    )
    .with_context(|| format!("failed to fetch {address}"))
}

/// What follows the last slash of an address.
pub fn last(address: &str) -> &str {
    let address = address.trim_end_matches('/');
    address.rsplit('/').next().unwrap_or(address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo_root;

    #[test]
    fn a_repository_is_read_wherever_its_query_is() -> Result<()> {
        let expected = Repository {
            address: "https://example.org/tool.git".to_owned(),
            reference: Some(("tag".to_owned(), "v1.2".to_owned())),
        };
        for address in [
            "https://example.org/tool.git?signed#tag=v1.2",
            "https://example.org/tool.git#tag=v1.2?signed",
        ] {
            assert_eq!(Repository::parse(address)?, expected);
        }
        assert_eq!(expected.name(), "tool");
        assert_eq!(
            Repository::parse("https://example.org/lib")?.reference,
            None
        );
        assert!(Repository::parse("--upload-pack=command").is_err());
        assert!(Repository::parse("ext::command#tag=v1").is_err());
        Ok(())
    }

    fn git(directory: &Path, arguments: &[&str]) -> Result<String> {
        let printed = output(
            Command::new("git")
                .arg("-C")
                .arg(directory)
                .args(["-c", "user.name=test", "-c", "user.email=test@example.org"])
                .args(arguments),
        )?;
        Ok(String::from_utf8(printed)?.trim_end().to_owned())
    }

    /// Commits everything, and gives the commit.
    fn commit(directory: &Path) -> Result<String> {
        git(directory, &["add", "--all"])?;
        git(directory, &["commit", "--quiet", "--message", "test"])?;
        git(directory, &["rev-parse", "HEAD"])
    }

    /// A repository with the submodule `lib` at `pinned`.
    fn with_lib(directory: &Path, pinned: &str) -> Result<Checkout> {
        git(directory, &["init", "--quiet"])?;
        fs::write(
            directory.join(".gitmodules"),
            "[submodule \"lib\"]\n\tpath = lib\n\turl = https://example.org/lib\n",
        )?;
        git(directory, &["add", ".gitmodules"])?;
        let entry = format!("160000,{pinned},lib");
        git(directory, &["update-index", "--add", "--cacheinfo", &entry])?;
        git(directory, &["commit", "--quiet", "--message", "test"])?;
        let commit = git(directory, &["rev-parse", "HEAD"])?;
        Ok(Checkout::local(&directory.join(".git"), &commit))
    }

    #[test]
    fn a_submodule_is_placed_at_every_commit_wanted() -> Result<()> {
        let work = tempfile::tempdir()?;
        let path = |name: &str| work.path().join(name);
        for name in ["lib", "one", "two", "work"] {
            fs::create_dir(path(name))?;
        }
        git(&path("lib"), &["init", "--quiet"])?;
        fs::write(path("lib/old"), "old")?;
        let first = commit(&path("lib"))?;
        fs::write(path("lib/new"), "new")?;
        let second = commit(&path("lib"))?;

        let checkouts = vec![
            with_lib(&path("one"), &first)?,
            with_lib(&path("two"), &second)?,
        ];
        let repository = |name: &str| Repository {
            address: path(name).display().to_string(),
            reference: None,
        };
        let files = path("files");
        let wanted = [("lib".to_owned(), repository("lib"))];
        place_submodules(&wanted, checkouts, &files, &path("work"))?;
        assert!(files.join("lib/old").is_file());
        assert!(!files.join("lib/new").exists());
        assert!(files.join(format!("lib-{second}/new")).is_file());

        let orphan = [("gone".to_owned(), repository("gone"))];
        assert!(place_submodules(&orphan, Vec::new(), &files, &path("work")).is_err());
        Ok(())
    }

    #[test]
    fn a_source_stays_in_its_directory() -> Result<()> {
        let directory = tempfile::tempdir()?;
        std::os::unix::fs::symlink("/gone", directory.path().join("link"))?;
        for name in ["../out", "/out", "..", "a/b", "", "link"] {
            assert!(place(directory.path(), name).is_err(), "{name}");
        }
        assert_eq!(
            place(directory.path(), "tool.tar")?,
            directory.path().join("tool.tar")
        );
        Ok(())
    }

    #[test]
    fn a_file_already_built_has_its_sources() -> Result<()> {
        let proton = Exceptions::read(&repo_root())?.proton;
        let gecko = "https://dl.winehq.org/wine/wine-gecko/2.47.4/wine-gecko-2.47.4";
        let mono = "https://github.com/madewokherd/wine-mono/releases/download/wine-mono-11.3.0";
        let mut files: Vec<String> = proton
            .left_out
            .iter()
            .map(|start| format!("{start}file"))
            .collect();
        files.push(format!("{gecko}-x86.tar.xz"));
        files.push(format!("{gecko}-x86_64.tar.xz"));
        files.push(format!("{mono}-x86.tar.xz"));
        let sources = |files: &[String]| {
            let files: Vec<Source> = files
                .iter()
                .map(|address| Source {
                    name: None,
                    address: address.clone(),
                    hash: None,
                })
                .collect();
            proton.sources(&files)
        };
        let expected = [format!("{gecko}-src.tar.xz"), format!("{mono}-src.tar.xz")];
        assert_eq!(sources(&files)?, BTreeSet::from(expected));

        assert!(sources(&files[1..]).is_err(), "nothing is left out in vain");
        for unknown in [
            format!("{gecko}-x86.tar.zst"),
            "https://example.org/tool.zip".to_owned(),
        ] {
            files.push(unknown);
            assert!(sources(&files).is_err());
            files.pop();
        }
        Ok(())
    }

    #[test]
    fn a_source_with_another_hash_is_refused() -> Result<()> {
        let hash = Hash {
            program: "sha256sum",
            value: "aa".to_owned(),
        };
        hash.check(b"aa  tool.tar\n")?;
        assert!(hash.check(b"ab  tool.tar\n").is_err());
        assert!(hash.check(b"").is_err());
        Ok(())
    }
}
