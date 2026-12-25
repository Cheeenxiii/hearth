//! `cargo xtask update`: builds a version of the system and makes from it the files that a
//! player puts on a USB drive (ADR 0028).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::arch::Arch;
use crate::image::{self, Variant};
use crate::{recreate_dir, repo_root, run_command, spawn_error};

/// Name of the files' list of hashes, and of its detached signature.
const CHECKSUMS: &str = "SHA256SUMS";
const SIGNATURE: &str = "SHA256SUMS.gpg";

#[derive(clap::Args)]
pub struct Args {
    /// Version of the system in the update, newer than the one it replaces.
    version: String,
    /// Directory for mkosi's temporary files, as in `cargo xtask image`.
    #[arg(long, value_name = "DIR")]
    workspace_dir: Option<PathBuf>,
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
    let output_dir = root.join("out/image/update");
    image::build(
        &root,
        &output_dir,
        args.workspace_dir.as_deref(),
        Variant::Prod,
        None,
        Some(&args.version),
    )?;

    let update_dir = root.join("out/update");
    recreate_dir(&update_dir)?;
    let names = fs::read_dir(&output_dir)
        .and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
                .collect::<std::io::Result<Vec<_>>>()
        })
        .with_context(|| format!("failed to list {}", output_dir.display()))?;
    let files = update_files(&names, Arch::HOST, &args.version)?;
    for (built, published) in &files {
        fs::copy(output_dir.join(built), update_dir.join(published))
            .with_context(|| format!("failed to copy {built}"))?;
    }

    let checksums = Command::new("sha256sum")
        .args(files.iter().map(|(_, published)| published))
        .current_dir(&update_dir)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|err| spawn_error("sha256sum", err))?;
    if !checksums.status.success() {
        bail!("`sha256sum` failed with {}", checksums.status);
    }
    fs::write(update_dir.join(CHECKSUMS), checksums.stdout)
        .with_context(|| format!("failed to write {CHECKSUMS}"))?;
    run_command(
        gpg(&key_dir(&root))
            .args(["--detach-sign", "--output"])
            .arg(update_dir.join(SIGNATURE))
            .arg(update_dir.join(CHECKSUMS)),
    )?;
    println!("update: {}", update_dir.display());
    Ok(())
}

/// The built files that make up the update to `version` for `arch`, with their names in the
/// update. The partitions are those that `SplitName=` names after their type.
fn update_files(built: &[String], arch: Arch, version: &str) -> Result<Vec<(String, String)>> {
    let mut files = vec![("hearth.efi".to_owned(), format!("hearth_{version}.efi"))];
    let system = format!("usr-{}", arch.name());
    for partition in [format!("{system}-verity"), system] {
        let prefix = format!("hearth.{partition}.");
        let mut matching = built.iter().filter(|name| name.starts_with(&prefix));
        let (Some(name), None) = (matching.next(), matching.next()) else {
            bail!("mkosi did not write exactly one file for the partition {partition}");
        };
        files.push((
            name.clone(),
            name.replacen("hearth.", &format!("hearth_{version}."), 1),
        ));
    }
    Ok(files)
}

/// Exports the public half of the update key into `tree`, a tree of files to add to the
/// image, where systemd-sysupdate looks for it. The key is made on first use and stays in
/// `out/`: it signs test updates only.
pub fn export_key(root: &Path, tree: &Path) -> Result<()> {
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
    let keyring_dir = tree.join("usr/lib/systemd");
    recreate_dir(&keyring_dir)?;
    let keyring = keyring_dir.join("import-pubring.pgp");
    run_command(gpg(&home).args(["--export", "--output"]).arg(&keyring))?;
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
            update_files(&built, Arch::X86_64, "1.2").map(names).ok(),
            Some(vec![
                "hearth_1.2.efi".to_owned(),
                "hearth_1.2.usr-x86-64-verity.f0.raw".to_owned(),
                "hearth_1.2.usr-x86-64.a2.raw".to_owned(),
            ])
        );
        assert!(update_files(&built[..4], Arch::X86_64, "1.2").is_err());
        assert!(update_files(&built, Arch::Arm64, "1.2").is_err());
    }
}
