//! `cargo xtask update`: builds a version of the system and makes from it the files that a
//! player puts on a USB drive (ADR 0028).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::arch::Arch;
use crate::family::image_id;
use crate::image::{self, Variant};
use crate::{recreate_dir, repo_root, run_command, spawn_error};

/// Name of the files' list of hashes, and of its detached signature.
pub const CHECKSUMS: &str = "SHA256SUMS";
pub const SIGNATURE: &str = "SHA256SUMS.gpg";

/// The build of the image that an update is made from, as `image::output_dir` names it.
pub const BUILD: &str = "update";
/// The update, relative to the repository root.
pub const UPDATE_DIR: &str = "out/update";

#[derive(clap::Args)]
pub struct Args {
    /// Version of the system in the update, newer than the one it replaces.
    version: String,
    /// Family of machines whose image is updated, as in `cargo xtask image`.
    #[arg(long, value_name = "NAME")]
    family: Option<String>,
    /// Directory for mkosi's temporary files, as in `cargo xtask image`.
    #[arg(long, value_name = "DIR")]
    workspace_dir: Option<PathBuf>,
    /// Public keys, as `gpg --export` writes them, whose updates the system of this update
    /// accepts in its turn [default: the test key]. The test key signs the update itself.
    #[arg(long, value_name = "PATH")]
    update_keyring: Option<PathBuf>,
}

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    let installed = fs::read_to_string(root.join("image/mkosi.version"))
        .context("failed to read image/mkosi.version")?;
    run_command(Command::new("systemd-analyze").args([
        "compare-versions",
        &args.version,
        "gt",
        installed.trim(),
    ]))
    .with_context(|| format!("{} is not newer than {}", args.version, installed.trim()))?;
    let family = args.family.as_deref();
    let output_dir = image::output_dir(&root, family, BUILD);
    image::build(
        &root,
        &output_dir,
        args.workspace_dir.as_deref(),
        Variant::Prod,
        family,
        Some(&args.version),
        args.update_keyring.as_deref(),
    )?;

    let update_dir = root.join(UPDATE_DIR);
    recreate_dir(&update_dir)?;
    let names = file_names(&output_dir)?;
    let files = update_files(&names, &image_id(family), Arch::HOST, &args.version)?;
    for (built, published) in &files {
        let (built, published) = (output_dir.join(built), update_dir.join(published));
        if published
            .extension()
            .is_some_and(|extension| extension == "zst")
        {
            compress(&built, &published)?;
        } else {
            fs::copy(&built, &published)
                .with_context(|| format!("failed to copy {}", built.display()))?;
        }
    }

    let published: Vec<_> = files.into_iter().map(|(_, published)| published).collect();
    sign_list(&update_dir, &published, &key_dir(&root))?;
    println!("update: {}", update_dir.display());
    Ok(())
}

/// Writes the list of hashes of `files`, which are in `dir`, and signs it with the key in the
/// GnuPG directory `home`.
pub fn sign_list(dir: &Path, files: &[String], home: &Path) -> Result<()> {
    let checksums = Command::new("sha256sum")
        .args(files)
        .current_dir(dir)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|err| spawn_error("sha256sum", err))?;
    if !checksums.status.success() {
        bail!("`sha256sum` failed with {}", checksums.status);
    }
    fs::write(dir.join(CHECKSUMS), checksums.stdout)
        .with_context(|| format!("failed to write {CHECKSUMS}"))?;
    sign(&dir.join(CHECKSUMS), &dir.join(SIGNATURE), home)
}

/// Writes the detached signature of `file` by the key in the GnuPG directory `home`.
pub fn sign(file: &Path, signature: &Path, home: &Path) -> Result<()> {
    run_command(
        gpg(home)
            .args(["--detach-sign", "--output"])
            .arg(signature)
            .arg(file),
    )
}

/// Compresses `file` into `compressed`, as systemd-sysupdate reads it.
pub fn compress(file: &Path, compressed: &Path) -> Result<()> {
    run_command(
        Command::new("zstd")
            .args(["--quiet", "--force", "-T0", "-10", "-o"])
            .arg(compressed)
            .arg(file),
    )
}

/// The names of the files in `dir`, sorted.
pub fn file_names(dir: &Path) -> Result<Vec<String>> {
    let mut names = fs::read_dir(dir)
        .and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
                .collect::<std::io::Result<Vec<_>>>()
        })
        .with_context(|| format!("failed to list {}", dir.display()))?;
    names.sort_unstable();
    Ok(names)
}

/// The name of the kernel image of `version` for `arch` in an update of `image`.
pub fn kernel_image(image: &str, version: &str, arch: Arch) -> String {
    format!("{image}_{version}.{}.efi", arch.name())
}

/// The built files that make up the update of `image` to `version` for `arch`, with their names
/// in the update, where the partitions are compressed. They are those that `SplitName=` names
/// after their type.
fn update_files(
    built: &[String],
    image: &str,
    arch: Arch,
    version: &str,
) -> Result<Vec<(String, String)>> {
    let mut files = vec![("hearth.efi".to_owned(), kernel_image(image, version, arch))];
    let system = format!("usr-{}", arch.name());
    for partition in [format!("{system}-verity"), system] {
        let prefix = format!("hearth.{partition}.");
        let mut matching = built.iter().filter(|name| name.starts_with(&prefix));
        let (Some(name), None) = (matching.next(), matching.next()) else {
            bail!("mkosi did not write exactly one file for the partition {partition}");
        };
        files.push((
            name.clone(),
            format!(
                "{}.zst",
                name.replacen("hearth.", &format!("{image}_{version}."), 1)
            ),
        ));
    }
    Ok(files)
}

/// Puts `keyring` into `tree`, a tree of files to add to the image, where systemd-sysupdate
/// looks for the keys it accepts, or the test key without one.
pub fn install_keyring(root: &Path, tree: &Path, keyring: Option<&Path>) -> Result<()> {
    let keyring_dir = tree.join("usr/lib/systemd");
    recreate_dir(&keyring_dir)?;
    let installed = keyring_dir.join("import-pubring.pgp");
    match keyring {
        Some(keyring) => {
            fs::copy(keyring, &installed)
                .with_context(|| format!("failed to copy {}", keyring.display()))?;
            Ok(())
        }
        None => export_test_key(root, &installed),
    }
}

/// Writes the public half of the test key to `keyring`. The key is made on first use and
/// stays in `out/`: it signs test updates only.
fn export_test_key(root: &Path, keyring: &Path) -> Result<()> {
    let home = key_dir(root);
    if !home.exists() {
        // Renamed once the key is in it, so that an interrupted run leaves no home without.
        let new = home.with_extension("new");
        recreate_dir(&new)?;
        run_command(Command::new("chmod").arg("0700").arg(&new))?;
        run_command(gpg(&new).args([
            "--passphrase",
            "",
            "--quick-generate-key",
            "Hearth test updates",
            "ed25519",
            "sign",
            "never",
        ]))?;
        fs::rename(&new, &home).with_context(|| format!("failed to create {}", home.display()))?;
    }
    run_command(gpg(&home).args(["--export", "--output"]).arg(keyring))?;
    // gpg succeeds without writing anything when it has no key to export.
    if !keyring.is_file() {
        bail!("no update key in {}", home.display());
    }
    Ok(())
}

fn key_dir(root: &Path) -> PathBuf {
    root.join("out/update-key")
}

fn gpg(home: &Path) -> Command {
    let mut command = Command::new("gpg");
    command.args(["--batch", "--quiet", "--homedir"]).arg(home);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_holds_the_keyring_it_is_given() -> Result<()> {
        let root = tempfile::tempdir()?;
        let keyring = root.path().join("update.pgp");
        fs::write(&keyring, "keys")?;
        let tree = root.path().join("tree");
        install_keyring(root.path(), &tree, Some(&keyring))?;
        let installed = tree.join("usr/lib/systemd/import-pubring.pgp");
        assert_eq!(fs::read_to_string(installed)?, "keys");
        assert!(!key_dir(root.path()).exists());
        Ok(())
    }

    #[test]
    fn update_takes_the_kernel_image_and_both_partitions() {
        let built = [
            "hearth.efi",
            "hearth.esp.raw",
            "hearth.raw",
            "hearth.usr-x86-64-verity.f0.raw",
            "hearth.usr-x86-64.a2.raw",
        ]
        .map(str::to_owned);
        let names = |files: Vec<(String, String)>| -> Vec<String> {
            files.into_iter().map(|(_, published)| published).collect()
        };
        assert_eq!(
            update_files(&built, "hearth-f", Arch::X86_64, "1.2")
                .map(names)
                .ok(),
            Some(vec![
                "hearth-f_1.2.x86-64.efi".to_owned(),
                "hearth-f_1.2.usr-x86-64-verity.f0.raw.zst".to_owned(),
                "hearth-f_1.2.usr-x86-64.a2.raw.zst".to_owned(),
            ])
        );
        assert!(update_files(&built[..4], "hearth", Arch::X86_64, "1.2").is_err());
        assert!(update_files(&built, "hearth", Arch::Arm64, "1.2").is_err());
    }
}
