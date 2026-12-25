//! Copying entries to a USB drive, under names for people.

use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use hearth_games::is_bidi_format;
use rustix::fs::statvfs;
use tracing::warn;

use crate::civil::CivilTime;
use crate::entry::Entry;
use crate::{Album, UNFINISHED, is_storage_full};

/// The folder of the drive that gets the files.
pub const DRIVE_FOLDER: &str = "Hearth";

/// How the name of an unfinished file starts there.
const UNFINISHED_PREFIX: &str = ".hearth-";
/// Longest title in a name, in bytes: with the rest, it stays below the 255 bytes, or units
/// of UTF-16, that every file system takes.
const TITLE_LIMIT: usize = 200;
const BUFFER: usize = 1 << 20;

/// How far a copy is, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Those of the files that the drive already had included.
    pub copied: u64,
    pub total: u64,
}

/// What a copy that ended well did, in files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Copied {
    pub written: usize,
    /// Those that the drive already had.
    pub already_there: usize,
}

/// Why a copy ended early. The files written before are whole, and stay on the drive.
#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    /// The caller's `progress` broke off.
    #[error("stopped")]
    Stopped,
    /// Nothing was written, unless the drive filled up meanwhile.
    #[error("no room left on the drive")]
    NoRoom,
    #[error("the drive cannot be written to")]
    ReadOnly,
    /// The drive failed, or went.
    #[error("the drive failed: {0}")]
    Drive(io::Error),
    #[error("the album cannot be read: {0}")]
    Album(io::Error),
}

impl CopyError {
    fn of_drive(error: io::Error) -> Self {
        match error.kind() {
            _ if is_storage_full(&error) => Self::NoRoom,
            io::ErrorKind::ReadOnlyFilesystem | io::ErrorKind::PermissionDenied => Self::ReadOnly,
            _ => Self::Drive(error),
        }
    }
}

/// A file to copy.
struct Source {
    path: PathBuf,
    size: u64,
    taken_at: SystemTime,
    /// The name of its copy, without extension.
    name: String,
    extension: &'static str,
}

impl Album {
    /// Copies `entries` into the folder [`DRIVE_FOLDER`] of the drive whose root is `drive`,
    /// each named by the title of its game and its time, which `local` gives in the time
    /// zone of the console. Nothing of the drive is replaced: a file that it already has,
    /// of the same name and size, is not written again, and another gets the next free name.
    ///
    /// `progress` is told how far the copy is, at its start and every megabyte, and can stop
    /// it. An entry deleted meanwhile is left out. Each file is synced; its name is durable
    /// once the caller has synced the file system.
    pub fn copy(
        &self,
        entries: &[Entry],
        drive: &Path,
        local: &dyn Fn(SystemTime) -> CivilTime,
        progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Copied, CopyError> {
        let mut sources = Vec::new();
        for entry in entries {
            let path = self.path(entry);
            let size = match fs::metadata(&path) {
                Ok(metadata) => metadata.len(),
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(CopyError::Album(error)),
            };
            sources.push(Source {
                path,
                size,
                taken_at: entry.taken_at,
                name: name(self.title(entry).as_deref(), local(entry.taken_at)),
                extension: entry.kind.extension(),
            });
        }
        let folder = open_folder(drive).map_err(CopyError::of_drive)?;
        let mut needed = 0;
        for source in &sources {
            if free_name(&folder, source)?.is_some() {
                needed += source.size;
            }
        }
        let stats = statvfs(&folder).map_err(|error| CopyError::of_drive(error.into()))?;
        if stats.f_bavail.saturating_mul(stats.f_frsize) < needed {
            return Err(CopyError::NoRoom);
        }

        let total = sources.iter().map(|source| source.size).sum();
        let mut before = 0;
        let mut copied = Copied::default();
        let mut advance = |copied| match progress(Progress { copied, total }) {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(CopyError::Stopped),
        };
        advance(0)?;
        for source in &sources {
            if free_name(&folder, source)?.is_none() {
                copied.already_there += 1;
            } else if source.write(&folder, &mut |bytes| advance(before + bytes))? {
                copied.written += 1;
            }
            before += source.size;
            advance(before)?;
        }
        Ok(copied)
    }
}

impl Source {
    /// Copies the file under a free name of `folder`; false if it is gone.
    fn write(
        &self,
        folder: &Path,
        advance: &mut dyn FnMut(u64) -> Result<(), CopyError>,
    ) -> Result<bool, CopyError> {
        let mut from = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(CopyError::Album(error)),
        };
        let mut to = tempfile::Builder::new()
            .prefix(UNFINISHED_PREFIX)
            .suffix(UNFINISHED)
            .permissions(readable_by_all())
            .tempfile_in(folder)
            .map_err(CopyError::of_drive)?;
        let mut buffer = vec![0; BUFFER];
        let mut written = 0;
        loop {
            let read = match from.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(CopyError::Album(error)),
            };
            to.write_all(&buffer[..read]).map_err(CopyError::of_drive)?;
            written += read as u64;
            advance(written)?;
        }
        if let Err(error) = to.as_file().set_modified(self.taken_at) {
            warn!(%error, "the drive does not keep the date of a file");
        }
        to.as_file().sync_all().map_err(CopyError::of_drive)?;
        while let Some(path) = free_name(folder, self)? {
            match to.persist_noclobber(path) {
                Ok(_) => break,
                Err(refused) if refused.error.kind() == io::ErrorKind::AlreadyExists => {
                    to = refused.file;
                }
                Err(refused) => return Err(CopyError::of_drive(refused.error)),
            }
        }
        Ok(true)
    }
}

/// On a drive whose file system knows owners, another computer has other ones.
fn readable_by_all() -> fs::Permissions {
    std::os::unix::fs::PermissionsExt::from_mode(0o644)
}

/// The folder for the files, made if it is not there, without what a copy cut short left.
fn open_folder(drive: &Path) -> io::Result<PathBuf> {
    let folder = drive.join(DRIVE_FOLDER);
    match fs::create_dir(&folder) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        result => result?,
    }
    // A link could lead out of the drive.
    if !fs::symlink_metadata(&folder)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    for file in fs::read_dir(&folder)? {
        let file = file?;
        let is_unfinished = file
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(UNFINISHED_PREFIX) && name.ends_with(UNFINISHED));
        if is_unfinished {
            fs::remove_file(file.path())?;
        }
    }
    Ok(folder)
}

/// Where to write a file in `folder`; none when it is there already.
fn free_name(folder: &Path, source: &Source) -> Result<Option<PathBuf>, CopyError> {
    let Source {
        name, extension, ..
    } = source;
    let mut path = folder.join(format!("{name}.{extension}"));
    for next in 2u32.. {
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() && metadata.len() == source.size => return Ok(None),
            Ok(_) => path = folder.join(format!("{name} ({next}).{extension}")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(CopyError::of_drive(error)),
        }
    }
    Ok(Some(path))
}

/// The name of a copy, without extension, that FAT, exFAT and NTFS take too.
fn name(title: Option<&str>, at: CivilTime) -> String {
    let CivilTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = at;
    let time = format!("{year:04}-{month:02}-{day:02} {hour:02}.{minute:02}.{second:02}");
    let title = title.map(storable).unwrap_or_default();
    if title.is_empty() {
        time
    } else {
        format!("{title} {time}")
    }
}

/// A title without what those file systems refuse or hide, nor what reorders the text after
/// it.
fn storable(title: &str) -> String {
    let is_refused = |c: char| {
        c.is_control()
            || matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|')
            || is_bidi_format(c)
    };
    let words = title.replace(is_refused, " ");
    let mut title = words.split_whitespace().collect::<Vec<_>>().join(" ");
    title.truncate(title.floor_char_boundary(TITLE_LIMIT));
    title.trim_matches(['.', ' ']).to_owned()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::time::{Duration, UNIX_EPOCH};

    use hearth_games::GameId;
    use tempfile::TempDir;

    use super::*;
    use crate::Picture;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    /// An hour ahead of UTC.
    fn local(moment: SystemTime) -> CivilTime {
        CivilTime::utc(moment + Duration::from_secs(3600))
    }

    fn going_on(_: Progress) -> ControlFlow<()> {
        ControlFlow::Continue(())
    }

    struct Console {
        dir: TempDir,
        album: Album,
        drive: PathBuf,
    }

    impl Console {
        fn new() -> TestResult<Self> {
            let dir = tempfile::tempdir()?;
            let album = Album::open(&dir.path().join("album"))?;
            let drive = dir.path().join("drive");
            fs::create_dir(&drive)?;
            Ok(Self { dir, album, drive })
        }

        /// Takes a picture `side` pixels wide, at 22:40:19 for the player.
        fn take(&self, title: &str, side: u32) -> TestResult<Entry> {
            let pixels = vec![0; (side * side * 4) as usize];
            let picture = Picture::new(side, side, pixels).ok_or("no picture")?;
            let taken_at = UNIX_EPOCH + Duration::from_secs(1_798_234_819);
            let game = GameId::from_digest([1; 32]);
            Ok(self.album.save_picture(game, title, taken_at, &picture)?)
        }

        fn copy(&self, entries: &[Entry]) -> Result<Copied, CopyError> {
            self.album.copy(entries, &self.drive, &local, &mut going_on)
        }

        /// The names in the folder of the drive.
        fn copies(&self) -> TestResult<Vec<String>> {
            let mut names = Vec::new();
            for file in fs::read_dir(self.drive.join(DRIVE_FOLDER))? {
                names.push(file?.file_name().into_string().map_err(|_| "not UTF-8")?);
            }
            names.sort();
            Ok(names)
        }
    }

    #[test]
    fn entries_are_copied_once_under_names_for_people() -> TestResult {
        let console = Console::new()?;
        let entries = [
            console.take("Zelda: A/B?", 4)?,
            console.take("Zelda: A/B?", 90)?,
        ];
        let mut steps = Vec::new();
        let copied = console
            .album
            .copy(&entries, &console.drive, &local, &mut |step| {
                steps.push(step);
                ControlFlow::Continue(())
            })?;
        assert_eq!((copied.written, copied.already_there), (2, 0));
        let total = steps[0].total;
        assert_eq!(steps[0].copied, 0);
        assert!(steps.is_sorted_by_key(|step| step.copied));
        assert_eq!(
            steps.last(),
            Some(&Progress {
                copied: total,
                total
            })
        );
        let names = [
            "Zelda A B 2026-12-25 22.40.19 (2).png",
            "Zelda A B 2026-12-25 22.40.19.png",
        ];
        assert_eq!(console.copies()?, names);
        let copy = console.drive.join(DRIVE_FOLDER).join(names[1]);
        assert_eq!(fs::read(&copy)?, fs::read(console.album.path(&entries[0]))?);
        assert_eq!(fs::metadata(&copy)?.modified()?, entries[0].taken_at);

        let again = console.copy(&entries)?;
        assert_eq!((again.written, again.already_there), (0, 2));
        assert_eq!(console.copies()?, names);
        Ok(())
    }

    #[test]
    fn nothing_of_the_drive_is_replaced_but_what_a_copy_left() -> TestResult {
        let console = Console::new()?;
        let folder = console.drive.join(DRIVE_FOLDER);
        fs::create_dir(&folder)?;
        fs::write(folder.join("A 2026-12-25 22.40.19.png"), "other")?;
        fs::write(folder.join(".hearth-1.partial"), "left")?;
        fs::write(folder.join(".other.partial"), "kept")?;
        console.copy(&[console.take("A", 4)?])?;
        assert_eq!(
            console.copies()?,
            [
                ".other.partial",
                "A 2026-12-25 22.40.19 (2).png",
                "A 2026-12-25 22.40.19.png"
            ]
        );
        assert_eq!(
            fs::read(folder.join("A 2026-12-25 22.40.19.png"))?,
            b"other"
        );
        Ok(())
    }

    #[test]
    fn a_folder_that_is_a_link_is_refused() -> TestResult {
        let console = Console::new()?;
        let outside = console.dir.path().join("outside");
        fs::create_dir(&outside)?;
        symlink(&outside, console.drive.join(DRIVE_FOLDER))?;
        let copied = console.copy(&[console.take("A", 4)?]);
        assert!(matches!(copied, Err(CopyError::Drive(_))), "{copied:?}");
        assert_eq!(fs::read_dir(outside)?.count(), 0);
        Ok(())
    }

    #[test]
    fn a_copy_that_is_stopped_leaves_whole_files_only() -> TestResult {
        let console = Console::new()?;
        let entries = [console.take("A", 4)?, console.take("B", 4)?];
        let first = fs::metadata(console.album.path(&entries[0]))?.len();
        let stopped = console
            .album
            .copy(&entries, &console.drive, &local, &mut |step| {
                if step.copied > first {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            });
        assert!(matches!(stopped, Err(CopyError::Stopped)), "{stopped:?}");
        assert_eq!(console.copies()?, ["A 2026-12-25 22.40.19.png"]);
        Ok(())
    }

    #[test]
    fn an_entry_deleted_meanwhile_is_left_out() -> TestResult {
        let console = Console::new()?;
        let entries = [console.take("A", 4)?, console.take("B", 4)?];
        console.album.delete(&entries[..1])?;
        assert_eq!(console.copy(&entries)?.written, 1);
        Ok(())
    }

    #[test]
    fn errors_of_the_drive_are_told_apart() {
        let of = |kind| CopyError::of_drive(io::Error::from(kind));
        assert!(matches!(of(io::ErrorKind::StorageFull), CopyError::NoRoom));
        assert!(matches!(
            of(io::ErrorKind::ReadOnlyFilesystem),
            CopyError::ReadOnly
        ));
        assert!(matches!(
            of(io::ErrorKind::PermissionDenied),
            CopyError::ReadOnly
        ));
        assert!(matches!(of(io::ErrorKind::Other), CopyError::Drive(_)));
    }

    #[test]
    fn names_fit_every_file_system() {
        let at = local(UNIX_EPOCH);
        let time = "1970-01-01 01.00.00";
        for (title, expected) in [
            (Some("Zelda"), format!("Zelda {time}")),
            (Some("  A<>:\"/\\|?*\u{202e}\n B.. "), format!("A B {time}")),
            (Some(".hack"), format!("hack {time}")),
            (Some("???"), time.to_owned()),
            (None, time.to_owned()),
        ] {
            assert_eq!(name(title, at), expected);
        }
        let long = name(Some(&"é".repeat(300)), at);
        assert_eq!(long, format!("{} {time}", "é".repeat(100)));
    }
}
