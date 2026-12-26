//! The recipe that a package was built from, a `PKGBUILD` with its files, and the sources it
//! names.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use anyhow::{Context, Result, bail};

use super::checkout::Checkout;
use super::fetch::last;
use super::packages::{Built, Distribution};
use super::{EXTENSION, lock};
use crate::{output, run_command, spawn_error};

/// Arch Linux has a repository for each recipe, with a tag for each version.
const ARCH: &str = "https://gitlab.archlinux.org/archlinux/packaging/packages";

/// Arch Linux ARM has one for all the recipes it changes, without tags. It builds the other
/// packages from those of Arch Linux.
const ARCH_LINUX_ARM: &str = "https://github.com/archlinuxarm/PKGBUILDs.git";

/// CachyOS has one too, for the packages that it adds.
const CACHYOS: &str = "https://github.com/CachyOS/CachyOS-PKGBUILDS.git";

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Package {
    base: String,
    version: String,
    recipe: Recipe,
}

/// Where the recipe is.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Recipe {
    Arch,
    ArchLinuxArm {
        /// The state of the repository that the package was built from.
        commit: String,
        directory: String,
    },
    /// At a commit, in the directory that has the name of the package.
    CachyOs(String),
}

impl Package {
    pub fn cachyos(base: &str, version: &str, commit: &str) -> Self {
        Self {
            base: base.to_owned(),
            version: version.to_owned(),
            recipe: Recipe::CachyOs(commit.to_owned()),
        }
    }

    /// Whether it is Proton, whose build fetches submodules by itself. The other recipes name
    /// each of them.
    pub fn is_proton(&self) -> bool {
        matches!(self.recipe, Recipe::CachyOs(_))
    }

    /// The commit of the recipe, unless the version tells it.
    pub fn commit(&self) -> &str {
        match &self.recipe {
            Recipe::Arch => "",
            Recipe::ArchLinuxArm { commit, .. } | Recipe::CachyOs(commit) => commit,
        }
    }

    /// The version as Arch Linux tags it: Git, and the files of some systems, refuse a colon.
    fn tag(&self) -> String {
        self.version.replace(':', "-")
    }

    pub fn title(&self) -> String {
        let origin = match self.recipe {
            Recipe::Arch => "arch",
            Recipe::ArchLinuxArm { .. } => "arch-linux-arm",
            Recipe::CachyOs(_) => "cachyos",
        };
        format!("{origin}/{}-{}{EXTENSION}", self.base, self.tag())
    }
}

/// The hash of a source, by the program that computes it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hash {
    pub program: &'static str,
    pub value: String,
}

/// A source as a recipe names it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Source {
    /// The name of its file or directory, if the recipe gives one.
    pub name: Option<String>,
    /// Its address, or the name of a file of the recipe.
    pub address: String,
    pub hash: Option<Hash>,
}

pub struct Recipes {
    /// The clone of Arch Linux ARM's repository. It fetches the files of a commit when they are
    /// read, which only one process can do at a time.
    arch_linux_arm: Mutex<PathBuf>,
    changes: Changes,
}

/// The changes to the recipes of Arch Linux ARM, by their name, the latest first.
type Changes = BTreeMap<String, Vec<Change>>;

/// What a commit did to a recipe.
#[derive(PartialEq, Eq, Debug)]
struct Change {
    commit: String,
    /// In seconds since 1970.
    date: u64,
    /// Where the recipe is from then on, unless the commit removed it.
    directory: Option<String>,
}

impl Recipes {
    /// Clones the repository of Arch Linux ARM into `clone`.
    pub fn new(clone: PathBuf) -> Result<Self> {
        run_command(
            Command::new("git")
                .args(["clone", "--quiet", "--bare", "--filter=blob:none"])
                .arg(ARCH_LINUX_ARM)
                .arg(&clone),
        )?;
        let log = output(
            Command::new("git")
                .arg("--git-dir")
                .arg(&clone)
                .args(["log", "--format=@%H %ct", "--name-status", "--no-renames"])
                .args(["HEAD", "--", ":(glob)*/*/PKGBUILD"]),
        )?;
        Ok(Self {
            changes: changes(&String::from_utf8_lossy(&log))?,
            arch_linux_arm: Mutex::new(clone),
        })
    }

    /// Finds the recipe of a package.
    pub fn locate(&self, distribution: Distribution, built: Built) -> Package {
        let recipe = match distribution {
            Distribution::Arch => Recipe::Arch,
            Distribution::ArchLinuxArm => self.arch_linux_arm(&built),
        };
        let version = match recipe {
            Recipe::Arch => recipe_version(&built.version).to_owned(),
            _ => built.version,
        };
        Package {
            base: built.base,
            version,
            recipe,
        }
    }

    /// The recipe of Arch Linux ARM as it was when the package was built, or that of Arch Linux
    /// if there was none.
    fn arch_linux_arm(&self, built: &Built) -> Recipe {
        self.changes
            .get(&built.base)
            .and_then(|changes| changes.iter().find(|change| change.date <= built.date))
            .and_then(|change| {
                Some(Recipe::ArchLinuxArm {
                    commit: change.commit.clone(),
                    directory: change.directory.clone()?,
                })
            })
            .unwrap_or(Recipe::Arch)
    }

    /// Copies the recipe of `package` into `directory`, and returns the sources it names.
    /// `work` is for files on the way.
    pub fn copy(&self, package: &Package, directory: &Path, work: &Path) -> Result<Vec<Source>> {
        match &package.recipe {
            Recipe::Arch => {
                let address = format!("{ARCH}/{}.git", package.base.replace('+', "plus"));
                Checkout::fetch(&address, "tag", &package.tag(), work.join("recipe"))?
                    .copy(directory)?;
            }
            Recipe::ArchLinuxArm {
                commit,
                directory: path,
            } => {
                let clone = lock(&self.arch_linux_arm);
                Checkout::local(&clone, commit).copy_part(path, directory)?;
            }
            Recipe::CachyOs(commit) => {
                Checkout::fetch(CACHYOS, "commit", commit, work.join("recipe"))?
                    .copy_part(&package.base, directory)?;
            }
        }
        let description = describe(directory)?;
        let (version, sources) = parse(&description)?;
        if recipe_version(&version) != recipe_version(&package.version) {
            bail!("the recipe found is of version {version}");
        }
        Ok(sources)
    }
}

/// Reads a history in the format that `Recipes::new` asks for.
fn changes(log: &str) -> Result<Changes> {
    let mut changes = Changes::new();
    let mut current = None;
    for line in log.lines().filter(|line| !line.is_empty()) {
        if let Some(header) = line.strip_prefix('@') {
            let (commit, date) = header.split_once(' ').context("a commit has no date")?;
            current = Some((commit, date.parse().context("a commit has no date")?));
            continue;
        }
        let (status, path) = line.split_once('\t').context("a change has no path")?;
        let (commit, date) = current.context("a change has no commit")?;
        let place = path.strip_suffix("/PKGBUILD").unwrap_or(path);
        let directory = (status != "D").then(|| place.to_owned());
        let of_recipe: &mut Vec<Change> = changes.entry(last(place).to_owned()).or_default();
        match of_recipe.last_mut() {
            // A commit that moves a recipe removes it from one place and adds it in another.
            Some(Change {
                commit: same,
                directory: found,
                ..
            }) if same == commit => {
                if found.is_none() {
                    *found = directory;
                }
            }
            _ => of_recipe.push(Change {
                commit: commit.to_owned(),
                date,
                directory,
            }),
        }
    }
    // Git follows the parents of a commit, whose dates are not always in order.
    for of_recipe in changes.values_mut() {
        of_recipe.sort_by_key(|change| std::cmp::Reverse(change.date));
    }
    Ok(changes)
}

/// A version without the decimal that tells apart the builds of one recipe, as in `1.2-3.1`.
fn recipe_version(version: &str) -> &str {
    match version.rsplit_once('-') {
        Some((start, release)) => {
            let release = release.split('.').next().unwrap_or(release);
            &version[..start.len() + 1 + release.len()]
        }
        None => version,
    }
}

/// What `makepkg` reads in the recipe of `directory`. A recipe is a script: it runs without
/// this process's rights and environment.
fn describe(directory: &Path) -> Result<String> {
    let result = Command::new("setpriv")
        .args(["--reuid=nobody", "--regid=nobody", "--clear-groups", "--no-new-privs", "--"])
        .args([
            "env",
            "--ignore-environment",
            "PATH=/usr/bin",
            "LANG=C.UTF-8",
        ])
        // It checks that it could write there, and writes nothing.
        .args(["BUILDDIR=/tmp", "PKGDEST=/tmp", "SRCDEST=/tmp"])
        .args(["SRCPKGDEST=/tmp", "LOGDEST=/tmp", "makepkg", "--printsrcinfo"])
        .current_dir(directory)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| spawn_error("setpriv", err))?;
    if !result.status.success() {
        bail!(
            "`makepkg` cannot read the recipe: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        );
    }
    String::from_utf8(result.stdout).context("the recipe is not UTF-8")
}

/// The programs that compute the hashes a recipe may give, the strongest first. `cksum` and
/// MD5 are not among them: a source that has nothing better is refused.
const HASHES: [(&str, &str); 5] = [
    ("b2sums", "b2sum"),
    ("sha512sums", "sha512sum"),
    ("sha384sums", "sha384sum"),
    ("sha256sums", "sha256sum"),
    ("sha1sums", "sha1sum"),
];

/// The version of a recipe that `makepkg` described, and its sources for every processor.
fn parse(description: &str) -> Result<(String, Vec<Source>)> {
    // The packages come after what they are built from, each with fields of its own.
    let fields: Vec<(&str, &str)> = description
        .lines()
        .filter_map(|line| line.trim().split_once(" = "))
        .take_while(|(name, _)| *name != "pkgname")
        .collect();
    let field = |name: &str| {
        fields
            .iter()
            .find(|(field, _)| *field == name)
            .map(|(_, value)| *value)
    };
    let values = |name: &str| -> Vec<&str> {
        fields
            .iter()
            .filter(|(field, _)| *field == name)
            .map(|(_, value)| *value)
            .collect()
    };

    let (Some(version), Some(release)) = (field("pkgver"), field("pkgrel")) else {
        bail!("the recipe has no version");
    };
    let epoch = field("epoch").map_or_else(String::new, |epoch| format!("{epoch}:"));
    let version = format!("{epoch}{version}-{release}");

    let mut arrays: Vec<&str> = fields
        .iter()
        .filter_map(|(name, _)| name.strip_prefix("source"))
        .collect();
    arrays.dedup();
    let mut sources = Vec::new();
    for processor in arrays {
        let hashes: Vec<_> = HASHES
            .iter()
            .map(|(name, program)| (*program, values(&format!("{name}{processor}"))))
            .collect();
        for (index, source) in values(&format!("source{processor}")).iter().enumerate() {
            let (name, address) = match source.split_once("::") {
                Some((name, address)) => (Some(name.to_owned()), address),
                None => (None, *source),
            };
            let hash = hashes.iter().find_map(|(program, values)| {
                let value = values.get(index).filter(|value| **value != "SKIP")?;
                Some(Hash {
                    program,
                    value: (*value).to_owned(),
                })
            });
            sources.push(Source {
                name,
                address: address.to_owned(),
                hash,
            });
        }
    }
    Ok((version, sources))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recipe_is_the_one_of_the_day_of_the_build() -> Result<()> {
        let recipes = Recipes {
            arch_linux_arm: Mutex::default(),
            changes: changes(
                "@d 40\n\nD\textra/tool/PKGBUILD\n\
                 @c 30\n\nD\tcommunity/tool/PKGBUILD\nA\textra/tool/PKGBUILD\n\
                 @b 20\n\nM\tcommunity/tool/PKGBUILD\n\
                 @a 10\n\nA\tcore/other/PKGBUILD\n",
            )?,
        };
        let found = |date| {
            recipes.arch_linux_arm(&Built {
                base: "tool".to_owned(),
                version: "1-1".to_owned(),
                date,
            })
        };
        let theirs = |commit: &str, directory: &str| Recipe::ArchLinuxArm {
            commit: commit.to_owned(),
            directory: directory.to_owned(),
        };
        assert_eq!(found(15), Recipe::Arch);
        assert_eq!(found(25), theirs("b", "community/tool"));
        assert_eq!(found(30), theirs("c", "extra/tool"));
        assert_eq!(found(50), Recipe::Arch);
        Ok(())
    }

    #[test]
    fn a_package_built_again_has_the_version_of_its_recipe() {
        assert_eq!(recipe_version("0.46.4-1.1"), "0.46.4-1");
        assert_eq!(recipe_version("1:26.3.3-12"), "1:26.3.3-12");
        assert_eq!(recipe_version("7"), "7");
    }

    #[test]
    fn a_recipe_gives_its_version_and_the_sources_of_every_processor() -> Result<()> {
        let (version, sources) = parse(
            "pkgbase = tool\n\tpkgver = 1.2\n\tpkgrel = 3\n\tepoch = 1\n\
             \tsource = git+https://example.org/tool.git#tag=v1.2\n\
             \tsource = tool.conf::https://example.org/conf\n\
             \tsha256sums = SKIP\n\tsha256sums = aa\n\
             \tb2sums = SKIP\n\tb2sums = bb\n\
             \tsource_aarch64 = arm.patch\n\tsha256sums_aarch64 = cc\n\n\
             pkgname = tool\n\tsource = not read\n",
        )?;
        assert_eq!(version, "1:1.2-3");
        let hash = |program, value: &str| {
            Some(Hash {
                program,
                value: value.to_owned(),
            })
        };
        assert_eq!(
            sources,
            [
                Source {
                    name: None,
                    address: "git+https://example.org/tool.git#tag=v1.2".to_owned(),
                    hash: None,
                },
                Source {
                    name: Some("tool.conf".to_owned()),
                    address: "https://example.org/conf".to_owned(),
                    hash: hash("b2sum", "bb"),
                },
                Source {
                    name: None,
                    address: "arm.patch".to_owned(),
                    hash: hash("sha256sum", "cc"),
                },
            ]
        );
        assert!(parse("pkgbase = tool\n").is_err());
        Ok(())
    }

    #[test]
    fn the_same_recipe_has_one_name_for_both_processors() {
        let package = |recipe| Package {
            base: "tool".to_owned(),
            version: "1:1.2-3".to_owned(),
            recipe,
        };
        assert_eq!(package(Recipe::Arch).title(), "arch/tool-1-1.2-3.tar.zst");
        let changed = Recipe::ArchLinuxArm {
            commit: "c0".to_owned(),
            directory: "core/tool".to_owned(),
        };
        assert_eq!(
            package(changed).title(),
            "arch-linux-arm/tool-1-1.2-3.tar.zst"
        );
    }
}
