//! Unpacking the downloads of a recipe
//! ([ADR 0041](../../../docs/adr/0041-recipes.md#installing)): how much they may take, and
//! what is taken of each.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use hearth_games::{Packed, Unpacking};
use hearth_recipe::{ArchiveFormat, Content, Download};
use tracing::warn;

use crate::import::Failure;
use crate::interrupt::Interrupt;
use crate::library::remove_tree;
use crate::limits::Limits;
use crate::places::Place;
use crate::scan::Reason;
use crate::tree::{self, Unreadable};

/// Unpacks archives apart from the console.
pub trait Unpacker: Send + Sync {
    /// Unpacks an archive to its end. Looks at `is_stopped` every tenth of a second, and
    /// ends once it is true.
    fn unpack(
        &self,
        unpacking: Unpacking<'_>,
        is_stopped: &dyn Fn() -> bool,
    ) -> Result<(), UnpackFailed>;
}

/// The archive was not unpacked: it is not one, or is damaged, or the unpacking was ended.
/// What is in its directory is worth nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UnpackFailed;

/// The bytes that the archives of `downloads` take at most while they are unpacked.
pub(crate) fn room(downloads: &[Download]) -> u64 {
    let of_one = |download: &Download| match &download.content {
        Content::File { .. } => 0,
        // One is deleted once the other is unpacked.
        Content::Archive {
            unpacked, inner, ..
        } => unpacked.saturating_mul(if inner.is_some() { 2 } else { 1 }),
    };
    downloads.iter().map(of_one).fold(0, u64::saturating_add)
}

/// Unpacks a download, the file `archive`, in `directory`, which is created. Returns the
/// directory whose content is the program's, checked. `place` is where it is, and `entries`
/// how many the archives of the program may still hold.
pub(crate) fn unpack(
    unpacker: &dyn Unpacker,
    archive: &Path,
    content: &Content,
    place: Place,
    directory: &Path,
    entries: &mut u64,
    interrupt: &Interrupt,
) -> Result<PathBuf, Failure> {
    let Content::Archive {
        format,
        unpacked,
        inner,
        root,
    } = content
    else {
        return Err(refuse(archive, "is no archive"));
    };
    let mut run = |archive: &Path, format, directory: &Path| {
        fs::create_dir_all(directory)?;
        let unpacking = Unpacking {
            archive,
            format,
            directory,
        };
        run(unpacker, unpacking, place, *unpacked, entries, interrupt)
    };
    let whole = directory.join("whole");
    match format {
        ArchiveFormat::Tar | ArchiveFormat::Zip => run(archive, Packed::Archive, &whole)?,
        ArchiveFormat::AppImage => run(archive, app_image(archive)?, &whole)?,
    }
    let whole = match inner {
        None => whole,
        Some(inner) => {
            let (parent, name) = tree::split(inner);
            let image = tree::find(&whole, parent)
                .map(|parent| parent.join(name))
                .filter(|image| fs::symlink_metadata(image).is_ok_and(|found| found.is_file()))
                .ok_or_else(|| refuse(archive, "lacks its AppImage"))?;
            let kept = directory.join("image");
            fs::rename(image, &kept)?;
            remove_tree(&whole)?;
            let inner = directory.join("inner");
            run(&kept, app_image(&kept)?, &inner)?;
            inner
        }
    };
    let Some(root) = root else {
        return Ok(whole);
    };
    let root = tree::find(&whole, root).ok_or_else(|| refuse(archive, "lacks its root"))?;
    // Its links stay in it too.
    tree::settle(&root).map_err(|refusal| refuse(archive, &refusal.to_string()))?;
    Ok(root)
}

/// Runs the unpacker, which may write `limit` bytes and `entries`. Then checks what it left,
/// and takes that from `entries`.
fn run(
    unpacker: &dyn Unpacker,
    unpacking: Unpacking<'_>,
    place: Place,
    limit: u64,
    entries: &mut u64,
    interrupt: &Interrupt,
) -> Result<(), Failure> {
    let Unpacking {
        archive, directory, ..
    } = unpacking;
    let limits = Limits::new(
        place,
        directory,
        &[""],
        limit,
        *entries,
        // An archive may give a directory a mode that only `settle` corrects.
        Unreadable::LeaveOut,
        interrupt,
    );
    let outcome = unpacker.unpack(unpacking, &|| limits.are_passed());
    limits.check_end()?;
    outcome.map_err(|UnpackFailed| refuse(archive, "cannot be unpacked"))?;
    let contents =
        tree::settle(directory).map_err(|refusal| refuse(archive, &refusal.to_string()))?;
    if !limits.allow(contents) {
        return Err(refuse(archive, "holds more than its recipe says"));
    }
    *entries -= contents.entries;
    Ok(())
}

fn refuse(archive: &Path, reason: &str) -> Failure {
    warn!(archive = %archive.display(), "a download {reason}");
    Failure::Skip(Reason::NotInstalled)
}

/// Where the file system of an AppImage starts: past the program in front of it, which ends
/// with the table of its sections.
fn app_image(path: &Path) -> Result<Packed, Failure> {
    let mut header = [0; 64];
    match File::open(path)?.read_exact(&mut header) {
        Err(error) if error.kind() != io::ErrorKind::UnexpectedEof => return Err(error.into()),
        _ => {}
    }
    squash_fs_offset(&header)
        .map(|offset| Packed::SquashFs { offset })
        .ok_or_else(|| refuse(path, "is no AppImage"))
}

/// The end of a 64-bit little-endian ELF file with this header.
fn squash_fs_offset(header: &[u8; 64]) -> Option<u64> {
    const MAGIC: &[u8] = b"\x7fELF\x02\x01";
    let short = |at: usize| {
        Some(u64::from(u16::from_le_bytes(
            header[at..at + 2].try_into().ok()?,
        )))
    };
    let sections = u64::from_le_bytes(header[40..48].try_into().ok()?);
    let size = short(58)?.checked_mul(short(60)?)?;
    header
        .starts_with(MAGIC)
        .then(|| sections.checked_add(size))
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_system_of_an_app_image_follows_its_program() {
        let mut header = [0; 64];
        header[..6].copy_from_slice(b"\x7fELF\x02\x01");
        header[40..48].copy_from_slice(&1000u64.to_le_bytes());
        header[58..60].copy_from_slice(&64u16.to_le_bytes());
        header[60..62].copy_from_slice(&30u16.to_le_bytes());
        assert_eq!(squash_fs_offset(&header), Some(2920));
        header[40..48].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(squash_fs_offset(&header), None);
        assert_eq!(squash_fs_offset(&[0; 64]), None);
    }
}
