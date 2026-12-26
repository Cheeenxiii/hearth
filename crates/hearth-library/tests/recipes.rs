//! Reading recipe files.

use std::fs::File;
use std::io::{Seek, Write};
use std::path::PathBuf;

use hearth_library::{RecipeFileError, read_recipe};
use hearth_recipe::RecipeError;
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const RECIPE: &str = include_str!("../../hearth-recipe/tests/game.toml");

/// The headers of a 64 by 64 PNG image, all the library reads of a cover.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x40\0\0\0\x40\x08\x06\0\0\0\0\0\0\0\
                     \0\0\0\0IDAT\0\0\0\0";

struct Drive(TempDir);

impl Drive {
    /// A recipe file with what `fill` adds to it.
    fn file(
        &self,
        fill: impl FnOnce(&mut ZipWriter<File>) -> zip::result::ZipResult<()>,
    ) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let path = self.0.path().join("example.hearth-recipe");
        let mut archive = ZipWriter::new(File::create(&path)?);
        fill(&mut archive)?;
        archive.finish()?;
        Ok(path)
    }

    /// Why the example with these files too is refused, if it is.
    fn refusal(
        &self,
        more: &[(&str, &[u8])],
    ) -> Result<Option<String>, Box<dyn std::error::Error>> {
        let path = self.file(|archive| {
            add(archive, "recipe.toml", RECIPE.as_bytes())?;
            add(archive, "cover.png", PNG)?;
            more.iter()
                .try_for_each(|(name, bytes)| add(archive, name, bytes))
        })?;
        Ok(read_recipe(&path).err().map(|error| error.to_string()))
    }
}

fn add<W: Write + Seek>(
    archive: &mut ZipWriter<W>,
    name: &str,
    bytes: &[u8],
) -> zip::result::ZipResult<()> {
    archive.start_file(name, SimpleFileOptions::default())?;
    Ok(archive.write_all(bytes)?)
}

#[test]
fn a_recipe_is_read_with_its_cover_and_its_files() -> TestResult {
    let drive = Drive(tempfile::tempdir()?);
    let files: &[(&str, &[u8])] = &[
        ("program/start.sh", b"#!/bin/sh\n"),
        ("home/.config/quest.ini", b"menus = controller\n"),
    ];
    assert_eq!(drive.refusal(files)?, None);
    let path = drive.file(|archive| {
        add(archive, "recipe.toml", RECIPE.as_bytes())?;
        add(archive, "cover.png", PNG)
    })?;
    assert_eq!(read_recipe(&path)?.id, "example-quest");
    Ok(())
}

#[test]
fn a_file_that_is_no_recipe_is_refused() -> TestResult {
    let drive = Drive(tempfile::tempdir()?);
    let path = drive.0.path().join("text.hearth-recipe");
    std::fs::write(&path, "format = 1")?;
    assert!(matches!(read_recipe(&path), Err(RecipeFileError::Archive)));

    let path = drive.file(|archive| add(archive, "cover.png", PNG))?;
    assert!(matches!(
        read_recipe(&path),
        Err(RecipeFileError::Content(_))
    ));

    let path = drive.file(|archive| add(archive, "recipe.toml", b"format = 1000"))?;
    assert!(matches!(
        read_recipe(&path),
        Err(RecipeFileError::Recipe(RecipeError::NewerFormat(1000)))
    ));
    Ok(())
}

#[test]
fn a_recipe_holds_nothing_it_has_no_use_for() -> TestResult {
    let drive = Drive(tempfile::tempdir()?);
    for name in [
        "readme.txt",
        "programs/start.sh",
        "program/../start.sh",
        "program/a\\b",
        "home/.local/share/heroes/one.dat",
        "home/.local/share",
        "program/",
        "/program/start.sh",
    ] {
        assert!(drive.refusal(&[(name, b"a")])?.is_some(), "{name}");
    }
    let twice: &[(&str, &[u8])] = &[("program/a", b"a"), ("program/A", b"b")];
    assert!(drive.refusal(twice)?.is_some());
    let in_a_file: &[(&str, &[u8])] = &[("program/a", b"a"), ("program/a/b", b"b")];
    assert!(drive.refusal(in_a_file)?.is_some());

    let link = drive.file(|archive| {
        add(archive, "recipe.toml", RECIPE.as_bytes())?;
        add(archive, "cover.png", PNG)?;
        archive.add_symlink("program/link", "/etc", SimpleFileOptions::default())
    })?;
    assert!(read_recipe(&link).is_err());
    Ok(())
}

#[test]
fn a_recipe_has_the_cover_it_names() -> TestResult {
    let drive = Drive(tempfile::tempdir()?);
    let missing = drive.file(|archive| add(archive, "recipe.toml", RECIPE.as_bytes()))?;
    assert!(read_recipe(&missing).is_err());
    let not_an_image = drive.file(|archive| {
        add(archive, "recipe.toml", RECIPE.as_bytes())?;
        add(archive, "cover.png", b"PNG")
    })?;
    assert!(read_recipe(&not_an_image).is_err());
    Ok(())
}

/// The archive with the bytes `from` replaced by as many others, wherever they are.
fn patched(path: &std::path::Path, from: &[u8], to: &[u8]) -> std::io::Result<()> {
    let mut bytes = std::fs::read(path)?;
    let places: Vec<_> = (0..bytes.len() - from.len())
        .filter(|&at| bytes[at..].starts_with(from))
        .collect();
    assert!(!places.is_empty());
    for at in places {
        bytes[at..at + from.len()].copy_from_slice(to);
    }
    std::fs::write(path, bytes)
}

#[test]
fn a_recipe_is_judged_on_what_it_holds_not_on_what_it_declares() -> TestResult {
    let drive = Drive(tempfile::tempdir()?);
    let size = 64 * 1024 * 1024 + 1u32;
    let zeros = vec![0; size as usize];
    drive.refusal(&[("program/zeros", &zeros)])?;
    let path = drive.0.path().join("example.hearth-recipe");
    patched(&path, &size.to_le_bytes(), &1u32.to_le_bytes())?;
    assert!(read_recipe(&path).is_err());

    drive.refusal(&[("program/start", b"#!/bin/sh")])?;
    patched(&path, &crc32(b"#!/bin/sh").to_le_bytes(), &[0; 4])?;
    assert!(matches!(read_recipe(&path), Err(RecipeFileError::Archive)));
    Ok(())
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(bytes);
    crc.sum()
}

#[test]
fn a_recipe_is_small() -> TestResult {
    let drive = Drive(tempfile::tempdir()?);
    let zeros = vec![0; 64 * 1024 * 1024];
    assert_eq!(
        drive.refusal(&[("program/zeros", &zeros)])?.as_deref(),
        Some("the files are over 64 MiB in all")
    );
    let path = drive.file(|archive| {
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        archive.start_file("program/zeros", stored)?;
        Ok(archive.write_all(&zeros[..16 * 1024 * 1024])?)
    })?;
    assert_eq!(
        read_recipe(&path)
            .err()
            .map(|error| error.to_string())
            .as_deref(),
        Some("the file is over 16 MiB")
    );
    Ok(())
}
