//! Reading `.hearth` packages and ZIP archives found on a drive.
//!
//! A package is a ZIP archive holding `hearth.toml`, one game and optionally a cover
//! image; its format is specified in [ADR 0018](../../../docs/adr/0018-game-library.md).
//! A ZIP archive that is not a package contributes each game file it holds, imported
//! like a raw file. The names of the files of a game of several come from its own sheet,
//! checked by [`crate::files`]; no other name of an archive is used as a path on the
//! console.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use hearth_game::{SystemId, TITLE_LIMIT};
use serde::Deserialize;
use zip::ZipArchive;
use zip::read::{ArchiveOffset, Config};
use zip::result::ZipError;

use crate::cover::{ArtFormat, COVER_LIMIT, Cover, Images};
use crate::files::{At, Found, Names};
use crate::format::{self, FileType};
use crate::title;
use crate::windows;

/// Name of the manifest inside a package.
pub const MANIFEST: &str = "hearth.toml";

/// The package format this version reads.
pub const FORMAT: u32 = 1;

/// Largest manifest read, in bytes.
const MANIFEST_LIMIT: u64 = 64 * 1024;

/// Largest central directory read: the ZIP reader keeps every entry of it in memory, so
/// an archive declaring more is refused before it is parsed.
pub const CENTRAL_DIRECTORY_LIMIT: u64 = 16 * 1024 * 1024;
pub const ENTRY_LIMIT: u64 = 65_535;
/// Largest total of the extra fields and of the comments of an archive's headers, which
/// the reader expands in memory (one record per extra field, decoded text per comment).
const EXTRA_LIMIT: u64 = 1024 * 1024;
const COMMENT_LIMIT: u64 = 1024 * 1024;
/// Most end records searched; an archive has one, and its comment may hold another.
const END_RECORD_LIMIT: usize = 4;

pub type Archive = ZipArchive<File>;

/// Why a package or archive cannot be imported; each maps to a reason shown to the player.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum PackageError {
    /// The archive or its manifest is malformed, truncated or fails its checksums.
    #[error("damaged package")]
    Damaged,
    /// The manifest declares a format newer than this version reads.
    #[error("package made for a newer Hearth")]
    NeedsNewerHearth,
    /// A game of a system this console does not run, or an archive Hearth does not read
    /// (encrypted, compressed with a method other than deflate, too many entries).
    #[error("not a recognised game")]
    NotRecognised,
    /// A game that the keys of its console still protect.
    #[error("encrypted game")]
    Encrypted,
    /// The drive could not be read.
    #[error("unreadable")]
    Unreadable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    title: String,
    system: String,
    game: String,
    folder: Option<String>,
    cover: Option<String>,
}

/// What a package's manifest declares, checked against its entries.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Package {
    pub title: String,
    pub system: SystemId,
    pub game: Entry,
    /// The folder in the package that holds all of a Windows game, `game` included.
    pub folder: Option<String>,
    pub cover: Option<Cover>,
}

/// A game file inside an archive.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub index: usize,
    /// The entry's name, as written in the archive.
    pub name: String,
    pub kind: FileType,
    /// Uncompressed size declared by the archive; the copy checks it.
    pub size: u64,
}

/// Opens a ZIP archive, refusing one whose central directory is too large to hold.
pub fn open(path: &Path) -> Result<Archive, PackageError> {
    let mut file = File::open(path).map_err(from_io)?;
    check_central_directory(&mut file)?;
    // A known offset makes the reader use the ZIP64 record the locator names, the one
    // checked above, instead of searching for another; archives with data prepended
    // (self-extracting ones) are refused.
    let config = Config {
        archive_offset: ArchiveOffset::Known(0),
    };
    ZipArchive::with_config(config, file).map_err(from_zip)
}

/// Reads and checks a package's manifest. `systems` are the systems this console runs.
pub fn read_package(archive: &mut Archive, systems: &[SystemId]) -> Result<Package, PackageError> {
    let text = {
        let entry = archive.by_name(MANIFEST).map_err(from_zip)?;
        if entry.size() > MANIFEST_LIMIT {
            return Err(PackageError::Damaged);
        }
        let mut text = String::new();
        entry
            .take(MANIFEST_LIMIT)
            .read_to_string(&mut text)
            .map_err(from_io)?;
        text
    };
    let mut table: toml::Table = toml::from_str(&text).map_err(|_| PackageError::Damaged)?;
    match table
        .remove("format")
        .and_then(|format| format.as_integer())
    {
        Some(format) if format > i64::from(FORMAT) => return Err(PackageError::NeedsNewerHearth),
        Some(format) if format == i64::from(FORMAT) => {}
        _ => return Err(PackageError::Damaged),
    }
    let manifest: Manifest = table.try_into().map_err(|_| PackageError::Damaged)?;

    if manifest.title.chars().count() > TITLE_LIMIT {
        return Err(PackageError::Damaged);
    }
    let title = title::sanitize(&manifest.title);
    if title.is_empty() {
        return Err(PackageError::Damaged);
    }
    let system: SystemId = manifest
        .system
        .parse()
        .map_err(|_| PackageError::NotRecognised)?;
    if !systems.contains(&system) {
        return Err(PackageError::NotRecognised);
    }

    let index = archive
        .index_for_name(&manifest.game)
        .ok_or(PackageError::Damaged)?;
    let kind = match (system, &manifest.folder) {
        (SystemId::Pc, Some(_)) => windows::program_type(&manifest.game),
        (SystemId::Pc, None) | (_, Some(_)) => return Err(PackageError::Damaged),
        _ => format::file_type(&manifest.game),
    }
    .ok_or(PackageError::NotRecognised)?;
    let game = entry(archive, index, kind)?;
    if !kind.may_be_for(&[system]) {
        return Err(PackageError::NotRecognised);
    }
    let cover = match manifest.cover {
        None => None,
        Some(name) => {
            let art = ArtFormat::of_name(&name).ok_or(PackageError::Damaged)?;
            let index = archive.index_for_name(&name).ok_or(PackageError::Damaged)?;
            let file = archive.by_index_raw(index).map_err(from_zip)?;
            check_readable(&file)?;
            if file.size() > COVER_LIMIT {
                return Err(PackageError::Damaged);
            }
            Some(Cover {
                at: At::Entry(index),
                art,
                declared: true,
            })
        }
    };
    Ok(Package {
        title,
        system,
        game,
        folder: manifest.folder,
        cover,
    })
}

/// The game files of a ZIP archive that is not a package, for `systems`, and the images it
/// holds. Entries under a system folder (`__MACOSX/`, hidden folders) or with a system name
/// are skipped, as on the drive itself. Also whether the drive gave every entry: one that
/// it failed to read is left out.
pub fn games(archive: &mut Archive, systems: &[SystemId]) -> (Vec<Entry>, Images<usize>, bool) {
    let mut images = Images::default();
    let mut read = true;
    let mut games = Vec::new();
    for index in 0..archive.len() {
        let file = match archive.by_index_raw(index).map_err(from_zip) {
            Ok(file) => file,
            Err(error) => {
                read &= error != PackageError::Unreadable;
                continue;
            }
        };
        let Ok(name) = file.name().map(|name| name.into_owned()) else {
            continue;
        };
        if name.split(['/', '\\']).any(format::is_system_entry) || check_readable(&file).is_err() {
            continue;
        }
        let size = file.size();
        drop(file);
        match format::file_type(&name) {
            Some(kind) if kind.may_be_for(systems) => games.push(Entry {
                index,
                name,
                kind,
                size,
            }),
            Some(_) => {}
            None => images.add(&name, index),
        }
    }
    (games, images, read)
}

/// Every file of an archive by its name with `/` as separator, for the games that need
/// others beside them.
pub fn names(archive: &mut Archive) -> Result<Names<usize>, PackageError> {
    let mut names = Vec::new();
    for index in 0..archive.len() {
        let file = match archive.by_index_raw(index).map_err(from_zip) {
            Ok(file) => file,
            Err(PackageError::Unreadable) => return Err(PackageError::Unreadable),
            Err(_) => continue,
        };
        if let Ok(name) = file.name()
            && file.is_file()
        {
            names.push((name.replace('\\', "/"), index));
        }
    }
    Ok(Names::new(names))
}

/// The entry at `index`, if it can be read, as its archive declares it.
pub fn found(archive: &mut Archive, index: usize) -> Result<Found, PackageError> {
    let file = archive.by_index_raw(index).map_err(from_zip)?;
    check_readable(&file)?;
    Ok(Found {
        at: At::Entry(index),
        size: file.size(),
        version: file.crc32().into(),
    })
}

/// Whether the archive holds a package manifest.
pub fn is_package(archive: &Archive) -> bool {
    archive.index_for_name(MANIFEST).is_some()
}

/// The game file at `index`, a readable file entry, which is of the type `kind`.
fn entry(archive: &mut Archive, index: usize, kind: FileType) -> Result<Entry, PackageError> {
    let file = archive.by_index_raw(index).map_err(from_zip)?;
    check_readable(&file)?;
    let name = file.name().map_err(from_zip)?.into_owned();
    Ok(Entry {
        index,
        kind,
        size: file.size(),
        name,
    })
}

/// Refuses directories, encrypted entries and compression methods other than store and
/// deflate.
pub fn check_readable(file: &zip::read::ZipFile<'_, File>) -> Result<(), PackageError> {
    use zip::CompressionMethod::{Deflated, Stored};
    if !file.is_file() {
        return Err(PackageError::Damaged);
    }
    if file.encrypted() || !matches!(file.compression(), Stored | Deflated) {
        return Err(PackageError::NotRecognised);
    }
    Ok(())
}

pub fn from_zip(error: ZipError) -> PackageError {
    match error {
        ZipError::Io(error) => from_io(error),
        ZipError::UnsupportedArchive(_) => PackageError::NotRecognised,
        _ => PackageError::Damaged,
    }
}

/// A read error of the drive comes from the operating system. The ZIP reader makes the
/// others itself, from what the archive holds, and may seek where no file reaches.
pub fn from_io(error: io::Error) -> PackageError {
    if error.raw_os_error().is_some() && !is_outside_a_file(&error) {
        PackageError::Unreadable
    } else {
        PackageError::Damaged
    }
}

#[cfg(unix)]
fn is_outside_a_file(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::InvalidInput
}

/// The standard library gives no kind of its own to this error of Windows.
#[cfg(windows)]
fn is_outside_a_file(error: &io::Error) -> bool {
    error.raw_os_error().is_some_and(|code| {
        code.cast_unsigned() == windows_sys::Win32::Foundation::ERROR_NEGATIVE_SEEK
    })
}

/// Checks, before the ZIP reader parses the archive, that whatever end record it may use
/// describes a central directory it can hold: at most [`ENTRY_LIMIT`] headers, all
/// within [`CENTRAL_DIRECTORY_LIMIT`] bytes. Every end record in a tail larger than the
/// reader's search window is checked, with the ZIP64 record its locator names when a
/// field is saturated; that record must have no extensible data and end at the locator,
/// as the reader, given archive offset 0 by [`open`], uses exactly that record and that
/// directory offset. Then the headers the record declares are walked. At most
/// [`END_RECORD_LIMIT`] end records are accepted, which bounds the work. An archive without
/// an end record is damaged; one that fails a limit is not recognised.
fn check_central_directory(file: &mut File) -> Result<(), PackageError> {
    const END: &[u8] = b"PK\x05\x06";
    const END_LEN: usize = 22;
    const LOCATOR: &[u8] = b"PK\x06\x07";
    const LOCATOR_LEN: usize = 20;
    const END64: &[u8] = b"PK\x06\x06";
    const END64_LEN: usize = 56;
    const TAIL_LEN: u64 = 128 * 1024;
    let refuse = || PackageError::NotRecognised;

    let len = file.metadata().map_err(from_io)?.len();
    let tail_len = len.min(TAIL_LEN);
    let tail_start = len - tail_len;
    let mut tail = vec![0; usize::try_from(tail_len).unwrap_or(0)];
    file.seek(SeekFrom::Start(tail_start)).map_err(from_io)?;
    file.read_exact(&mut tail).map_err(from_io)?;

    let ends: Vec<usize> = (0..tail.len().saturating_sub(END_LEN - 1))
        .filter(|&at| tail[at..].starts_with(END))
        .collect();
    if ends.is_empty() {
        return Err(PackageError::Damaged);
    }
    if ends.len() > END_RECORD_LIMIT {
        return Err(refuse());
    }
    for end in ends {
        // The reader requires the entries on this disk to equal the total, read here.
        let entries = u16_at(&tail, end + 10).ok_or_else(refuse)?;
        let size = u32_at(&tail, end + 12).ok_or_else(refuse)?;
        let offset = u32_at(&tail, end + 16).ok_or_else(refuse)?;
        let (entries, size, offset) =
            if entries != u16::MAX && size != u32::MAX && offset != u32::MAX {
                (u64::from(entries), u64::from(size), u64::from(offset))
            } else {
                let locator = end.checked_sub(LOCATOR_LEN).ok_or_else(refuse)?;
                if !tail[locator..].starts_with(LOCATOR) {
                    return Err(refuse());
                }
                let record_at = u64_at(&tail, locator + 8).ok_or_else(refuse)?;
                if record_at.checked_add(END64_LEN as u64) != Some(tail_start + locator as u64) {
                    return Err(refuse());
                }
                let mut record = [0; END64_LEN];
                file.seek(SeekFrom::Start(record_at)).map_err(from_io)?;
                file.read_exact(&mut record).map_err(from_io)?;
                if !record.starts_with(END64) || u64_at(&record, 4) != Some(44) {
                    return Err(refuse());
                }
                (
                    u64_at(&record, 32).ok_or_else(refuse)?,
                    u64_at(&record, 40).ok_or_else(refuse)?,
                    u64_at(&record, 48).ok_or_else(refuse)?,
                )
            };
        if entries > ENTRY_LIMIT
            || size > CENTRAL_DIRECTORY_LIMIT
            || offset.checked_add(size).is_none_or(|end| end > len)
        {
            return Err(refuse());
        }
        walk_headers(file, offset, entries, size)?;
    }
    Ok(())
}

/// Checks that `entries` central directory headers start at `offset` and end within
/// `size` bytes of it, within the limits on extra fields and comments, reading only their
/// fixed parts.
fn walk_headers(file: &mut File, offset: u64, entries: u64, size: u64) -> Result<(), PackageError> {
    const HEADER: &[u8] = b"PK\x01\x02";
    const HEADER_LEN: u64 = 46;
    let end = offset
        .checked_add(size)
        .ok_or(PackageError::NotRecognised)?;
    let mut reader = io::BufReader::new(&mut *file);
    reader.seek(SeekFrom::Start(offset)).map_err(from_io)?;
    let mut at = offset;
    let (mut extras, mut comments) = (0, 0);
    let mut header = [0; HEADER_LEN as usize];
    for _ in 0..entries {
        if at.saturating_add(HEADER_LEN) > end {
            return Err(PackageError::NotRecognised);
        }
        reader.read_exact(&mut header).map_err(from_io)?;
        if !header.starts_with(HEADER) {
            return Err(PackageError::Damaged);
        }
        let length = |field| u64::from(u16_at(&header, field).unwrap_or(u16::MAX));
        let (name, extra, comment) = (length(28), length(30), length(32));
        extras += extra;
        comments += comment;
        let variable = name + extra + comment;
        at += HEADER_LEN + variable;
        if at > end || extras > EXTRA_LIMIT || comments > COMMENT_LIMIT {
            return Err(PackageError::NotRecognised);
        }
        reader
            .seek_relative(i64::try_from(variable).unwrap_or(i64::MAX))
            .map_err(from_io)?;
    }
    Ok(())
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_operating_system_fails_a_read_of_the_drive() -> io::Result<()> {
        let device = io::Error::from_raw_os_error(5);
        assert_eq!(from_io(device), PackageError::Unreadable);
        let before_the_start = tempfile::tempfile()?.seek(SeekFrom::Current(-1));
        assert_eq!(
            before_the_start.map_err(from_io),
            Err(PackageError::Damaged)
        );
        let checksum = io::Error::new(io::ErrorKind::InvalidData, "checksum");
        assert_eq!(from_io(checksum), PackageError::Damaged);
        let stream = io::Error::other("corrupt stream");
        assert_eq!(from_io(stream), PackageError::Damaged);
        Ok(())
    }
}
