//! `cargo xtask image`: builds the disk image with mkosi.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;

use crate::arch::Arch;
use crate::boot_key::BootKey;
use crate::family::Family;
use crate::{recreate_dir, repo_root, run_command, update};

#[derive(clap::Args)]
pub struct Args {
    /// Image variant to build.
    #[arg(long, value_enum, default_value_t = Variant::Prod)]
    variant: Variant,
    /// Family of machines whose own packages the image has, a directory of `image/arm64`
    /// (ADR 0069).
    #[arg(long, value_name = "NAME")]
    family: Option<String>,
    /// Directory for mkosi's temporary files [default: mkosi's, /var/tmp].
    /// It must allow overlay mounts, which an overlay file system such as a
    /// container's root does not, and lie outside the repository.
    #[arg(long, value_name = "DIR")]
    workspace_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum Variant {
    Prod,
    Dev,
}

impl Variant {
    fn name(self) -> &'static str {
        match self {
            Self::Prod => "prod",
            Self::Dev => "dev",
        }
    }

    /// The mkosi profile enabled for this variant, if any.
    fn profile(self) -> Option<&'static str> {
        match self {
            Self::Prod => None,
            Self::Dev => Some("dev"),
        }
    }
}

/// Files made for the image rather than kept under `image/`, relative to the repository root.
const GENERATED_TREE: &str = "out/mkosi/generated";

/// Directories used by mkosi, relative to the repository root.
const MKOSI_DIRS: [&str; 2] = ["out/mkosi/packages", "out/mkosi/build"];

/// Package databases of the pinned snapshot, relative to the repository root.
const DATABASES_DIR: &str = "out/mkosi/databases";

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    let family = args.family.as_deref();
    let output_dir = output_dir(&root, family, args.variant.name());
    build(
        &root,
        &output_dir,
        args.workspace_dir.as_deref(),
        args.variant,
        family,
        None,
        None,
    )
}

/// Where the build `name` of the image goes, or of that of `family` if there is one.
pub fn output_dir(root: &Path, family: Option<&str>, name: &str) -> PathBuf {
    root.join("out/image")
        .join(family.unwrap_or_default())
        .join(name)
}

/// Builds the image, that of `family` if there is one, into `output_dir`, as `version` instead of
/// the one in `image/mkosi.version` if there is one. The system accepts the updates signed with a
/// key of `update_keyring`, or with the test key without one.
pub fn build(
    root: &Path,
    output_dir: &Path,
    workspace_dir: Option<&Path>,
    variant: Variant,
    family: Option<&str>,
    version: Option<&str>,
    update_keyring: Option<&Path>,
) -> Result<()> {
    let image_dir = root.join("image");

    // mkosi requires these to exist; image/mkosi.conf points its cache and
    // build directories at MKOSI_DIRS.
    let dirs = MKOSI_DIRS.iter().map(|dir| root.join(dir));
    for dir in dirs.chain(workspace_dir.map(Path::to_owned)) {
        fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
    }

    let databases = Databases::open(root, &image_dir)?;
    databases.check_keyring()?;
    if let Some(family) = family {
        Family::open(root, family)?.build(&databases.distribution)?;
    }
    let generated = root.join(GENERATED_TREE);
    update::install_keyring(root, &generated, update_keyring)?;
    let boot_key = BootKey::open(root)?;
    // The partitions' file names hold their UUIDs, so an earlier build's would stay.
    recreate_dir(output_dir)?;
    run_command(Command::new("mkosi").args(mkosi_args(
        &Inputs {
            image_dir: &image_dir,
            generated: &generated,
            boot_key: &boot_key,
            databases: &databases,
        },
        output_dir,
        workspace_dir,
        variant,
        family,
        version,
    )))?;
    databases.mark_complete()?;

    let image = output_dir.join("hearth.raw");
    if !image.is_file() {
        bail!("mkosi succeeded but {} is missing", image.display());
    }
    println!("image: {}", image.display());
    Ok(())
}

/// The package databases that `[Distribution]` chooses, in `image/mkosi.conf` and in the
/// file for this processor. Those of a snapshot never change, so a build that has them does
/// not ask the Arch Linux Archive for them again.
struct Databases {
    dir: PathBuf,
    distribution: String,
    complete: bool,
}

impl Databases {
    fn open(root: &Path, image_dir: &Path) -> Result<Self> {
        let mut distribution = String::new();
        for path in ["mkosi.conf".to_owned(), arch_config(Arch::HOST)] {
            let path = image_dir.join(path);
            let config = fs::read_to_string(&path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            distribution.push_str(&section(&config, "[Distribution]"));
        }
        if distribution.is_empty() {
            bail!("{} chooses no distribution", image_dir.display());
        }
        let dir = root.join(DATABASES_DIR);
        let complete =
            fs::read_to_string(Self::marker(&dir)).is_ok_and(|marker| marker == distribution);
        if !complete {
            recreate_dir(&dir)?;
        }
        Ok(Self {
            dir,
            distribution,
            complete,
        })
    }

    /// Holds the `[Distribution]` of the last successful build.
    fn marker(dir: &Path) -> PathBuf {
        dir.join("distribution")
    }

    fn mark_complete(&self) -> Result<()> {
        let marker = Self::marker(&self.dir);
        fs::write(&marker, &self.distribution)
            .with_context(|| format!("failed to write {}", marker.display()))
    }

    /// mkosi keeps pacman's keyring beside the databases and mounts it read-only.
    /// gpg refuses such a keyring once a key in it has expired since the last
    /// check of its trust database, so the check is made here.
    fn check_keyring(&self) -> Result<()> {
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.to_string_lossy().ends_with(".keyring.cache") {
                run_command(
                    Command::new("gpg")
                        .arg("--homedir")
                        .arg(&path)
                        .args(["--batch", "--check-trustdb"]),
                )?;
            }
        }
        Ok(())
    }
}

/// The configuration of the image for `arch` alone, in the image's directory.
fn arch_config(arch: Arch) -> String {
    format!("mkosi.conf.d/{}/mkosi.conf", arch.name())
}

/// The lines of a section of a mkosi configuration file, without its header.
fn section(config: &str, header: &str) -> String {
    config
        .lines()
        .skip_while(|line| *line != header)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What mkosi builds an image from.
struct Inputs<'a> {
    image_dir: &'a Path,
    /// Files to add to the image.
    generated: &'a Path,
    boot_key: &'a BootKey,
    databases: &'a Databases,
}

fn mkosi_args(
    inputs: &Inputs<'_>,
    output_dir: &Path,
    workspace_dir: Option<&Path>,
    variant: Variant,
    family: Option<&str>,
    version: Option<&str>,
) -> Vec<String> {
    let mut args = vec![
        "--directory".to_owned(),
        inputs.image_dir.display().to_string(),
        "--extra-tree".to_owned(),
        inputs.generated.display().to_string(),
        "--secure-boot-key".to_owned(),
        inputs.boot_key.private_key.display().to_string(),
        "--secure-boot-certificate".to_owned(),
        inputs.boot_key.certificate.display().to_string(),
        "--output-directory".to_owned(),
        output_dir.display().to_string(),
        "--cache-directory".to_owned(),
        inputs.databases.dir.display().to_string(),
    ];
    if inputs.databases.complete {
        args.extend(["--cache-only".to_owned(), "metadata".to_owned()]);
    }
    if let Some(dir) = workspace_dir {
        args.extend([
            "--workspace-directory".to_owned(),
            dir.display().to_string(),
        ]);
    }
    // The profile of a family has its name.
    for profile in variant.profile().into_iter().chain(family) {
        args.extend(["--profile".to_owned(), profile.to_owned()]);
    }
    if let Some(version) = version {
        args.extend(["--image-version".to_owned(), version.to_owned()]);
    }
    args.extend(["--force".to_owned(), "build".to_owned()]);
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boot_key() -> BootKey {
        BootKey {
            private_key: "/r/key.pem".into(),
            certificate: "/r/certificate.pem".into(),
        }
    }

    fn args(
        workspace_dir: Option<&str>,
        variant: Variant,
        family: Option<&str>,
        version: Option<&str>,
    ) -> Vec<String> {
        let databases = Databases {
            dir: PathBuf::from("/r/databases"),
            distribution: String::new(),
            complete: false,
        };
        mkosi_args(
            &Inputs {
                image_dir: Path::new("/r/image"),
                generated: Path::new("/r/generated"),
                boot_key: &boot_key(),
                databases: &databases,
            },
            Path::new("/r/o"),
            workspace_dir.map(Path::new),
            variant,
            family,
            version,
        )
    }

    #[test]
    fn prod_build_has_no_profile() {
        assert_eq!(
            args(None, Variant::Prod, None, None),
            [
                "--directory",
                "/r/image",
                "--extra-tree",
                "/r/generated",
                "--secure-boot-key",
                "/r/key.pem",
                "--secure-boot-certificate",
                "/r/certificate.pem",
                "--output-directory",
                "/r/o",
                "--cache-directory",
                "/r/databases",
                "--force",
                "build",
            ]
        );
    }

    /// The first boot copies the image's `/etc` to the state partition, which no update
    /// reaches (ADR 0019). The initrd has its own `/etc`, which every update replaces and no
    /// boot copies.
    #[test]
    fn the_image_configures_nothing_in_etc() -> Result<()> {
        let image = repo_root().join("image");
        let mut found = Vec::new();
        let mut pending = vec![image.clone()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                if !entry.file_type()?.is_dir() {
                    continue;
                }
                if entry.file_name() == "etc" {
                    found.push(entry.path().strip_prefix(&image)?.to_owned());
                } else {
                    pending.push(entry.path());
                }
            }
        }
        assert_eq!(found, [Path::new("mkosi.initrd.conf/mkosi.extra/etc")]);
        Ok(())
    }

    /// What systemd-tmpfiles makes of the `/etc` in `root` at boot, with the image's own rules.
    fn boot_etc(root: &Path) -> Result<()> {
        let factory = root.join("usr/share/factory/etc");
        fs::create_dir_all(factory.join("pam.d"))?;
        fs::create_dir_all(factory.join("udisks2"))?;
        fs::write(factory.join("pam.d/other"), "factory")?;
        let rules = repo_root().join("image/mkosi.extra/usr/lib/tmpfiles.d/hearth-etc.conf");
        run_command(
            Command::new("systemd-tmpfiles")
                .args(["--create", "--remove", "--boot", "--root"])
                .arg(root)
                .arg(rules),
        )?;

        let etc = root.join("etc");
        assert!(!etc.join("pam.d/hearth-session").exists());
        assert_eq!(
            fs::read_link(etc.join("udisks2/mount_options.conf"))?,
            Path::new("/usr/lib/hearth/mount_options.conf")
        );
        Ok(())
    }

    #[test]
    fn the_first_boot_fills_etc() -> Result<()> {
        let root = tempfile::tempdir()?;
        boot_etc(root.path())?;
        let other = root.path().join("etc/pam.d/other");
        assert_eq!(fs::read_to_string(other)?, "factory");
        Ok(())
    }

    #[test]
    fn a_boot_takes_back_the_policies_an_earlier_version_left_in_etc() -> Result<()> {
        let root = tempfile::tempdir()?;
        let etc = root.path().join("etc");
        for (dir, name) in [
            ("pam.d", "hearth-session"),
            ("pam.d", "other"),
            ("udisks2", "mount_options.conf"),
        ] {
            fs::create_dir_all(etc.join(dir))?;
            fs::write(etc.join(dir).join(name), "earlier")?;
        }
        boot_etc(root.path())?;
        assert_eq!(fs::read_to_string(etc.join("pam.d/other"))?, "earlier");
        Ok(())
    }

    #[test]
    fn dev_build_enables_dev_profile() {
        let args = args(None, Variant::Dev, None, None);
        assert_eq!(args[12..], ["--profile", "dev", "--force", "build"]);
    }

    #[test]
    fn a_family_enables_its_profile_beside_that_of_the_variant() {
        let args = args(None, Variant::Dev, Some("h700"), None);
        assert_eq!(
            args[12..],
            ["--profile", "dev", "--profile", "h700", "--force", "build"]
        );
    }

    #[test]
    fn workspace_directory_and_version_are_passed_through() {
        let args = args(Some("/tmp/w"), Variant::Prod, None, Some("1.2"));
        assert_eq!(
            args[12..16],
            ["--workspace-directory", "/tmp/w", "--image-version", "1.2"]
        );
    }

    #[test]
    fn complete_databases_are_not_fetched_again() {
        let databases = Databases {
            dir: PathBuf::from("/r/databases"),
            distribution: String::new(),
            complete: true,
        };
        let args = mkosi_args(
            &Inputs {
                image_dir: Path::new("/r/image"),
                generated: Path::new("/r/generated"),
                boot_key: &boot_key(),
                databases: &databases,
            },
            Path::new("/r/o"),
            None,
            Variant::Prod,
            None,
            None,
        );
        assert_eq!(args[12..], ["--cache-only", "metadata", "--force", "build"]);
    }

    #[test]
    fn another_snapshot_or_repository_starts_with_no_databases() -> Result<()> {
        let root = tempfile::tempdir()?;
        let config = root.path().join("mkosi.conf");
        let arch_config = root.path().join(arch_config(Arch::HOST));
        fs::create_dir_all(arch_config.with_file_name(""))?;
        fs::write(&arch_config, "[Content]\n")?;
        let open = |distribution: &str| {
            fs::write(
                &config,
                format!("[Distribution]\n{distribution}\n\n[Build]\n"),
            )?;
            Databases::open(root.path(), root.path())
        };

        let first = open("Snapshot=2026/12/20")?;
        assert!(!first.complete);
        let database = first.dir.join("extra.db");
        fs::write(&database, "")?;
        assert!(!open("Snapshot=2026/12/20")?.complete);

        fs::write(&database, "")?;
        first.mark_complete()?;
        assert!(open("Snapshot=2026/12/20")?.complete);
        assert!(database.exists());

        assert!(!open("Snapshot=2026/12/20\nRepositories=multilib")?.complete);
        assert!(!database.exists());
        Ok(())
    }

    #[test]
    fn section_ends_at_the_next_header() {
        let config = "# Hearth\n\n[Distribution]\nSnapshot=1\n[Output]\nFormat=disk\n";
        assert_eq!(section(config, "[Distribution]"), "Snapshot=1");
    }
}
