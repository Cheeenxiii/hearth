//! Prepares the files of a release for one processor (`cargo xtask release pack`), then signs
//! those of every processor together (`cargo xtask release sign`), as ADR 0060 describes.
//!
//! The first runs in CI, on what `cargo xtask update` built. The second is run by whoever
//! holds the release keys: it puts their signatures in the place of the test ones, and builds
//! nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use tempfile::TempDir;

use crate::arch::Arch;
use crate::disk::{self, BOOT_PARTITION};
use crate::family::IMAGE_ID;
use crate::{image, installer, recreate_dir, repo_root, run_command, spawn_error, update};

/// GitHub refuses larger files in a release.
const MAX_FILE_SIZE: u64 = (2 << 30) - 1;

/// The keyring of systemd-sysupdate in the system partition, which is mounted on `/usr`.
const KEYRING: &str = "/lib/systemd/import-pubring.pgp";

/// What mkosi signs the image with too. It is not in the path.
const SIGN_TOOL: &str = "/usr/lib/systemd/systemd-sbsign";

/// Offset of the entry of the signatures from the PE header: the magic number (4 bytes), the
/// file header (20), the fields of a 64-bit optional header (112) and four entries of 8.
const SIGNATURES_ENTRY: usize = 4 + 20 + 112 + 4 * 8;

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    step: Step,
}

#[derive(Subcommand)]
enum Step {
    /// Gather in out/release the update that `cargo xtask update` built and its installation
    /// medium.
    Pack {
        /// Version of the update.
        version: String,
    },
    /// Sign the files of a release, those of every processor.
    Sign(SignArgs),
}

#[derive(clap::Args)]
struct SignArgs {
    /// Version of the release.
    version: String,
    /// Directory that holds the files, which stay as they are.
    dir: PathBuf,
    /// Directory for the signed files, emptied first.
    signed: PathBuf,
    /// Private key for the boot loader and the kernel images, in PEM.
    #[arg(long, value_name = "PATH")]
    boot_key: PathBuf,
    /// Its certificate, in PEM.
    #[arg(long, value_name = "PATH")]
    boot_certificate: PathBuf,
    /// GnuPG directory of the key for the list of files.
    #[arg(long, value_name = "DIR")]
    update_key: PathBuf,
}

pub fn run(args: &Args) -> Result<()> {
    match &args.step {
        Step::Pack { version } => pack(version),
        Step::Sign(args) => sign(args),
    }
}

fn pack(version: &str) -> Result<()> {
    let root = repo_root();
    let release = root.join("out/release");
    recreate_dir(&release)?;

    let update = root.join(update::UPDATE_DIR);
    for name in update::file_names(&update)? {
        if name != update::CHECKSUMS && name != update::SIGNATURE {
            fs::copy(update.join(&name), release.join(&name))
                .with_context(|| format!("failed to copy {name}"))?;
        }
    }
    let medium = release.join("medium.raw");
    let built = image::output_dir(&root, None, update::BUILD);
    installer::make(&built.join("hearth.raw"), &medium)?;
    update::compress(&medium, &release.join(medium_name(version, Arch::HOST)))?;
    fs::remove_file(&medium).with_context(|| format!("failed to remove {}", medium.display()))?;

    let names = update::file_names(&release)?;
    ReleaseFiles::find(&names, version, Arch::HOST)?;
    for name in &names {
        let size = fs::metadata(release.join(name))?.len();
        if size > MAX_FILE_SIZE {
            bail!("{name} has {size} bytes, more than GitHub takes");
        }
    }
    println!("release: {}", release.display());
    Ok(())
}

fn sign(args: &SignArgs) -> Result<()> {
    let names: Vec<_> = update::file_names(&args.dir)?
        .into_iter()
        .filter(|name| name != update::CHECKSUMS && name != update::SIGNATURE)
        .collect();
    let releases = Arch::ALL
        .into_iter()
        .map(|arch| ReleaseFiles::find(&names, &args.version, arch))
        .collect::<Result<Vec<_>>>()?;
    let expected: usize = releases.iter().map(|files| files.names().len()).sum();
    if names.len() != expected {
        bail!(
            "{} holds files of something else than {}: {}",
            args.dir.display(),
            args.version,
            names.join(", ")
        );
    }

    // The directory for the signed files is emptied.
    let dir = std::path::absolute(&args.dir)?;
    let signed = std::path::absolute(&args.signed)?;
    if dir.starts_with(&signed) || signed.starts_with(&dir) {
        bail!("the signed files need a directory apart from the others");
    }
    check_boot_key(args)?;
    recreate_dir(&args.signed)?;
    for files in &releases {
        println!("checking {} for {}", args.version, files.arch.name());
        check_system(args, files)?;
    }
    for files in &releases {
        println!("signing {} for {}", args.version, files.arch.name());
        sign_boot_files(args, files)?;
        for name in [&files.hash_tree, &files.system] {
            fs::copy(args.dir.join(name), args.signed.join(name))
                .with_context(|| format!("failed to copy {name}"))?;
        }
    }
    update::sign_list(&args.signed, &names, &args.update_key)?;
    println!("signed: {}", args.signed.display());
    Ok(())
}

/// Checks that the certificate is that of the boot key, which the signing tool does not: the
/// firmware would refuse everything.
fn check_boot_key(args: &SignArgs) -> Result<()> {
    let public_key = |command: &mut Command| {
        let output = command
            .stderr(Stdio::inherit())
            .output()
            .map_err(|err| spawn_error("openssl", err))?;
        if !output.status.success() {
            bail!("`openssl` failed with {}", output.status);
        }
        Ok(output.stdout)
    };
    let of_key = public_key(
        Command::new("openssl")
            .args(["pkey", "-pubout", "-in"])
            .arg(&args.boot_key),
    )?;
    let of_certificate = public_key(
        Command::new("openssl")
            .args(["x509", "-noout", "-pubkey", "-in"])
            .arg(&args.boot_certificate),
    )?;
    if of_key != of_certificate {
        bail!(
            "{} is not the certificate of {}",
            args.boot_certificate.display(),
            args.boot_key.display()
        );
    }
    Ok(())
}

/// Signs what the firmware checks: the kernel image, in the update and on the medium, and the
/// boot loader of the medium.
fn sign_boot_files(args: &SignArgs, files: &ReleaseFiles) -> Result<()> {
    let work = work_dir(args)?;
    let work = work.path();
    let medium = work.join("medium.raw");
    decompress(&args.dir.join(&files.medium), &medium)?;
    let boot = BootPartition::open(&medium)?;

    let kernel_on_medium = format!("EFI/Linux/{IMAGE_ID}_{}.efi", args.version);
    let copy = work.join("kernel.efi");
    boot.read(&kernel_on_medium, &copy)?;
    if fs::read(&copy)? != fs::read(args.dir.join(&files.kernel))? {
        bail!(
            "{} and {} do not hold the same kernel image",
            files.medium,
            files.kernel
        );
    }
    let signed = work.join("signed.efi");
    sign_for_firmware(args, &copy, &signed)?;
    boot.write(&signed, &kernel_on_medium)?;
    fs::copy(&signed, args.signed.join(&files.kernel))
        .with_context(|| format!("failed to write {}", files.kernel))?;

    let suffix = files.arch.efi_suffix();
    for loader in [
        format!("EFI/BOOT/BOOT{}.EFI", suffix.to_uppercase()),
        format!("EFI/systemd/systemd-boot{suffix}.efi"),
    ] {
        let copy = work.join("loader.efi");
        boot.read(&loader, &copy)?;
        sign_for_firmware(args, &copy, &signed)?;
        boot.write(&signed, &loader)?;
    }
    update::compress(&medium, &args.signed.join(&files.medium))
}

/// Writes the EFI program `program` to `signed` with the signature of the boot key alone.
fn sign_for_firmware(args: &SignArgs, program: &Path, signed: &Path) -> Result<()> {
    let mut bytes =
        fs::read(program).with_context(|| format!("failed to read {}", program.display()))?;
    remove_signatures(&mut bytes)
        .with_context(|| format!("{} is not a signed EFI program", program.display()))?;
    fs::write(program, bytes).with_context(|| format!("failed to write {}", program.display()))?;
    run_command(
        Command::new(SIGN_TOOL)
            .arg("sign")
            .arg("--private-key")
            .arg(&args.boot_key)
            .arg("--certificate")
            .arg(&args.boot_certificate)
            .arg("--output")
            .arg(signed)
            .arg(program),
    )
}

/// Removes the table of signatures of a 64-bit EFI program, which ends the file. What the
/// firmware compares with a signature leaves out the table and its entry in the header.
fn remove_signatures(program: &mut Vec<u8>) -> Result<()> {
    let headers = goblin::pe::PE::parse(program)?.header;
    let table = headers
        .optional_header
        .context("no optional header")?
        .data_directories
        .get_certificate_table()
        .copied()
        .context("no signature")?;
    // This entry of the header is the only one that holds a position in the file.
    let start = table.virtual_address as usize;
    if start + table.size as usize != program.len() {
        bail!("something follows the signatures");
    }
    let entry = headers.dos_header.pe_pointer as usize + SIGNATURES_ENTRY;
    program
        .get_mut(entry..entry + 8)
        .context("the header is cut short")?
        .fill(0);
    program.truncate(start);
    Ok(())
}

/// Checks that the kernel image starts the system and the hash tree beside it, and that this
/// system holds the update key.
fn check_system(args: &SignArgs, files: &ReleaseFiles) -> Result<()> {
    let work = work_dir(args)?;
    let system = work.path().join("system.raw");
    let hash_tree = work.path().join("hash-tree.raw");
    decompress(&args.dir.join(&files.system), &system)?;
    decompress(&args.dir.join(&files.hash_tree), &hash_tree)?;

    let kernel = fs::read(args.dir.join(&files.kernel))
        .with_context(|| format!("failed to read {}", files.kernel))?;
    let root_hash = root_hash(&kernel).with_context(|| format!("in {}", files.kernel))?;
    run_command(
        Command::new("veritysetup")
            .arg("verify")
            .args([&system, &hash_tree])
            .arg(&root_hash),
    )
    .with_context(|| format!("{} is not what {} starts", files.system, files.kernel))?;
    check_update_key(&system, work.path(), &args.update_key)
        .with_context(|| format!("{} does not hold the update key", files.system))
}

/// Checks that the consoles that run `system` will accept the next version: it holds the
/// public half of the key in the GnuPG directory `home`. `work` is a directory for files.
fn check_update_key(system: &Path, work: &Path, home: &Path) -> Result<()> {
    let output = Command::new("dump.erofs")
        .args(["--cat", &format!("--path={KEYRING}")])
        .arg(system)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|err| spawn_error("dump.erofs", err))?;
    if !output.status.success() {
        bail!("`dump.erofs` failed with {}", output.status);
    }
    let keyring = work.join("keyring.pgp");
    let signature = work.join("signature.gpg");
    fs::write(&keyring, output.stdout).context("failed to write the keyring")?;
    update::sign(&keyring, &signature, home)?;
    run_command(
        Command::new("gpgv")
            .arg("--quiet")
            .arg("--keyring")
            .arg(&keyring)
            .args([&signature, &keyring]),
    )
}

/// A directory for files on the way, beside the signed ones, where there is room for a whole
/// disk image.
fn work_dir(args: &SignArgs) -> Result<TempDir> {
    tempfile::tempdir_in(&args.signed).context("failed to create a directory")
}

fn decompress(compressed: &Path, file: &Path) -> Result<()> {
    run_command(
        Command::new("zstd")
            .args(["--quiet", "--decompress", "-o"])
            .arg(file)
            .arg(compressed),
    )
}

/// The hash of the system that a kernel image starts. It has a command line for each of its
/// profiles, and all name the same one.
fn root_hash(kernel: &[u8]) -> Result<String> {
    let mut hashes = Vec::new();
    for section in goblin::pe::PE::parse(kernel)?.sections {
        if section.name()? != ".cmdline" {
            continue;
        }
        let start = section.pointer_to_raw_data as usize;
        let size = section.size_of_raw_data.min(section.virtual_size) as usize;
        let command_line = kernel
            .get(start..start + size)
            .context("a command line is cut short")?;
        hashes.push(system_hash(&String::from_utf8_lossy(command_line))?);
    }
    hashes.dedup();
    match hashes.as_slice() {
        [hash] => Ok(hash.clone()),
        _ => bail!("the command lines do not name one hash of the system"),
    }
}

/// The hash of the system in the command line of a kernel.
fn system_hash(command_line: &str) -> Result<String> {
    let mut hashes = command_line
        .split(|character: char| character.is_whitespace() || character == '\0')
        .filter_map(|option| option.strip_prefix("usrhash="));
    match (hashes.next(), hashes.next()) {
        (Some(hash), None) => Ok(hash.to_owned()),
        _ => bail!("not exactly one hash of the system in {command_line:?}"),
    }
}

/// The boot partition of a disk image, a FAT file system.
struct BootPartition {
    /// As mtools names it.
    drive: String,
}

impl BootPartition {
    fn open(image: &Path) -> Result<Self> {
        let offset = disk::partition_offset(image, BOOT_PARTITION)?;
        Ok(Self {
            drive: format!("{}@@{offset}", image.display()),
        })
    }

    fn read(&self, path: &str, copy: &Path) -> Result<()> {
        run_command(
            Command::new("mcopy")
                .args(["-n", "-o", "-i", &self.drive, &format!("::/{path}")])
                .arg(copy),
        )
    }

    fn write(&self, file: &Path, path: &str) -> Result<()> {
        run_command(
            Command::new("mcopy")
                .args(["-D", "o", "-i", &self.drive])
                .arg(file)
                .arg(format!("::/{path}")),
        )
    }
}

/// The names of the files of a release for one processor. The image of a family is in no release
/// until its machines are tried (ADR 0069).
#[derive(Debug, PartialEq, Eq)]
struct ReleaseFiles {
    arch: Arch,
    kernel: String,
    hash_tree: String,
    system: String,
    medium: String,
}

impl ReleaseFiles {
    /// Finds them among `names`, which hold the identifiers of the partitions.
    fn find(names: &[String], version: &str, arch: Arch) -> Result<Self> {
        let only = |prefix: String, suffix: &str| {
            let mut matching = names
                .iter()
                .filter(|name| name.starts_with(&prefix) && name.ends_with(suffix));
            match (matching.next(), matching.next()) {
                (Some(name), None) => Ok(name.clone()),
                _ => bail!("there is not exactly one file {prefix}*{suffix}"),
            }
        };
        let system = format!("{IMAGE_ID}_{version}.usr-{}", arch.name());
        Ok(Self {
            arch,
            kernel: only(update::kernel_image(IMAGE_ID, version, arch), "")?,
            hash_tree: only(format!("{system}-verity."), ".raw.zst")?,
            system: only(format!("{system}."), ".raw.zst")?,
            medium: only(medium_name(version, arch), "")?,
        })
    }

    fn names(&self) -> [&str; 4] {
        [&self.kernel, &self.hash_tree, &self.system, &self.medium]
    }
}

/// The name of the installation medium of `version` for `arch`.
fn medium_name(version: &str, arch: Arch) -> String {
    format!("hearth-installer_{version}.{}.raw.zst", arch.name())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Vec<String> {
        [
            "hearth-installer_1.2.0.arm64.raw.zst",
            "hearth-installer_1.2.0.x86-64.raw.zst",
            "hearth_1.2.0.arm64.efi",
            "hearth_1.2.0.usr-arm64-verity.b1.raw.zst",
            "hearth_1.2.0.usr-arm64.b2.raw.zst",
            "hearth_1.2.0.usr-x86-64-verity.a1.raw.zst",
            "hearth_1.2.0.usr-x86-64.a2.raw.zst",
            "hearth_1.2.0.x86-64.efi",
        ]
        .map(str::to_owned)
        .into()
    }

    #[test]
    fn a_release_has_four_files_for_each_processor() -> Result<()> {
        let files = ReleaseFiles::find(&names(), "1.2.0", Arch::Arm64)?;
        assert_eq!(
            files.names(),
            [
                "hearth_1.2.0.arm64.efi",
                "hearth_1.2.0.usr-arm64-verity.b1.raw.zst",
                "hearth_1.2.0.usr-arm64.b2.raw.zst",
                "hearth-installer_1.2.0.arm64.raw.zst",
            ]
        );
        assert!(ReleaseFiles::find(&names(), "1.2.0", Arch::X86_64).is_ok());
        Ok(())
    }

    #[test]
    fn a_release_that_lacks_or_repeats_a_file_is_refused() {
        let mut repeated = names();
        repeated.push("hearth_1.2.0.usr-x86-64.a3.raw.zst".to_owned());
        assert!(ReleaseFiles::find(&repeated, "1.2.0", Arch::X86_64).is_err());
        assert!(ReleaseFiles::find(&names()[..7], "1.2.0", Arch::X86_64).is_err());
        assert!(ReleaseFiles::find(&names(), "1.2", Arch::X86_64).is_err());
    }

    #[test]
    fn a_release_takes_no_file_of_a_family() {
        let family: Vec<_> = names()
            .iter()
            .map(|name| name.replacen("hearth_", "hearth-family_", 1))
            .collect();
        assert!(ReleaseFiles::find(&family, "1.2.0", Arch::Arm64).is_err());
    }

    #[test]
    fn a_command_line_names_one_system() -> Result<()> {
        assert_eq!(system_hash("quiet usrhash=a1b2 rw\0")?, "a1b2");
        assert!(system_hash("quiet rw").is_err());
        assert!(system_hash("usrhash=a1b2 usrhash=c3d4").is_err());
        Ok(())
    }

    /// The smallest 64-bit EFI program: headers, no section, and `signature` as its table of
    /// signatures.
    fn program(signature: &[u8]) -> Vec<u8> {
        const HEADERS: usize = 64;
        let mut program = vec![0; 512];
        let mut write = |offset: usize, bytes: &[u8]| {
            program[offset..offset + bytes.len()].copy_from_slice(bytes)
        };
        write(0, b"MZ");
        write(60, &(HEADERS as u32).to_le_bytes());
        write(HEADERS, b"PE\0\0\x64\x86");
        // The size of the optional header, its magic number and its count of entries.
        write(HEADERS + 20, &240_u16.to_le_bytes());
        write(HEADERS + 24, &0x20b_u16.to_le_bytes());
        write(HEADERS + 24 + 108, &16_u32.to_le_bytes());
        if !signature.is_empty() {
            write(HEADERS + SIGNATURES_ENTRY, &512_u32.to_le_bytes());
            let size = signature.len() as u32;
            write(HEADERS + SIGNATURES_ENTRY + 4, &size.to_le_bytes());
            program.extend_from_slice(signature);
        }
        program
    }

    #[test]
    fn a_program_loses_its_signatures_and_nothing_else() -> Result<()> {
        // One certificate: its size, revision 2.0, PKCS #7, and no content.
        let signature = [8, 0, 0, 0, 0, 2, 2, 0];
        let mut signed = program(&signature);
        remove_signatures(&mut signed)?;
        assert_eq!(signed, program(&[]));

        assert!(remove_signatures(&mut signed).is_err());
        let mut longer = program(&signature);
        longer.push(0);
        assert!(remove_signatures(&mut longer).is_err());
        Ok(())
    }
}
