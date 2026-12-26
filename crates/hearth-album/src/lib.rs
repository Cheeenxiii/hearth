//! The album: the pictures and the clips of games that the player took
//! ([ADR 0086](../../../docs/adr/0086-pictures-and-clips-of-games.md)).
//!
//! ```text
//! <album>/20261225T224019Z-<game id>.png     a picture
//! <album>/20261225T224019Z-2-<game id>.mp4   the second clip of that second
//! <album>/thumbnails/<name of the file>.png  its small picture
//! ```
//!
//! The files are the album: nothing lists them elsewhere. Each holds the title of its game,
//! and is written beside, synced, then renamed. The program `hearth-album` alone adds files;
//! the shell shows, copies and deletes them.
//!
//! A clip is cut from a [`Recording`], the last seconds of the game in front, which the same
//! program keeps in memory at the size that a [`Cost`] allows. The shell plays it with a
//! [`ClipReader`].
//!
//! The API is blocking: the shell calls it from worker threads.

mod civil;
mod clip;
mod copy;
mod cost;
mod entry;
mod picture;
mod recording;
mod title;

use std::cmp::Reverse;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use hearth_games::{GameId, STORAGE_RESERVE};
use rustix::fs::statvfs;
use tempfile::NamedTempFile;
use tracing::warn;

pub use civil::CivilTime;
pub use clip::{Clip, ClipPicture, ClipReader, PACKET_SAMPLES, SOUND_RATE, VideoFormat};
pub use copy::{Copied, CopyError, DRIVE_FOLDER, Progress};
pub use cost::{Cost, Encoder, Limit, VideoSize, processor};
pub use entry::{Entry, InvalidEntryName, Kind};
pub use picture::Picture;
pub use recording::{NothingRecorded, Recording};

/// Where the console keeps it.
pub const DIRECTORY: &str = "/var/lib/hearth/album";

/// Width of the small pictures, in pixels.
pub const THUMBNAIL_WIDTH: u32 = 480;

const THUMBNAILS: &str = "thumbnails";
/// How the name of a file that is not finished ends.
const UNFINISHED: &str = ".partial";

/// Why nothing was saved.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Less than [`STORAGE_RESERVE`] would be left free.
    #[error("no room left on the console's storage")]
    NoRoom,
    #[error(transparent)]
    Io(io::Error),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        if is_storage_full(&error) {
            Self::NoRoom
        } else {
            Self::Io(error)
        }
    }
}

/// The album kept in a directory.
#[derive(Debug, Clone)]
pub struct Album {
    dir: PathBuf,
}

impl Album {
    /// The album in `dir`, which is made if it is not there.
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir.join(THUMBNAILS))?;
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    /// The album in `dir`, for a program that adds no file: it is empty until one is there.
    pub fn at(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
        }
    }

    /// Every picture and clip, the newest first. A file with another name, unfinished or not
    /// Hearth's, is left out.
    pub fn entries(&self) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for file in files(&self.dir)? {
            let file = file?;
            if let Some(Ok(entry)) = file.file_name().to_str().map(str::parse::<Entry>)
                && file.file_type()?.is_file()
            {
                entries.push(entry);
            }
        }
        entries.sort_unstable_by_key(|entry| {
            Reverse((entry.taken_at, entry.ordinal, entry.kind, entry.game))
        });
        Ok(entries)
    }

    /// The file of an entry.
    pub fn path(&self, entry: &Entry) -> PathBuf {
        self.dir.join(entry.to_string())
    }

    /// The small picture of an entry, a PNG file. It may be missing.
    pub fn thumbnail(&self, entry: &Entry) -> PathBuf {
        self.dir.join(THUMBNAILS).join(format!("{entry}.png"))
    }

    /// The title of the game, read from the file; none when the file has none or is damaged.
    pub fn title(&self, entry: &Entry) -> Option<String> {
        let path = self.path(entry);
        let title = File::open(&path).and_then(|file| match entry.kind {
            Kind::Picture => title::of_png(file),
            Kind::Clip => title::of_mp4(file),
        });
        title
            .unwrap_or_else(|error| {
                warn!(file = %path.display(), %error, "an entry of the album is damaged");
                None
            })
            .filter(|title| !title.is_empty())
    }

    /// Bytes that the album takes, small pictures included.
    pub fn size(&self) -> io::Result<u64> {
        let mut size = 0u64;
        for dir in [self.dir.clone(), self.dir.join(THUMBNAILS)] {
            for file in files(&dir)? {
                match file?.metadata() {
                    Ok(metadata) if metadata.is_file() => {
                        size = size.saturating_add(metadata.len());
                    }
                    Ok(_) => {}
                    // Deleted meanwhile.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(size)
    }

    /// Deletes `entries`, those that are still there. One that cannot be deleted does not
    /// keep the others: the first error is returned at the end.
    pub fn delete(&self, entries: &[Entry]) -> io::Result<()> {
        let mut result = Ok(());
        for entry in entries {
            let deleted =
                remove_file(&self.path(entry)).and_then(|()| remove_file(&self.thumbnail(entry)));
            result = result.and(deleted);
        }
        result.and(sync_dir(&self.dir))
    }

    /// Deletes what a crash left: unfinished files, and small pictures without their file.
    /// Only for the program that adds files, before it adds any.
    pub fn clear_leftovers(&self) -> io::Result<()> {
        let thumbnails = self.dir.join(THUMBNAILS);
        for dir in [&self.dir, &thumbnails] {
            for file in fs::read_dir(dir)? {
                let file = file?;
                let name = file.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let entry = name
                    .strip_suffix(".png")
                    .and_then(|name| name.parse::<Entry>().ok());
                let is_orphan = *dir == thumbnails
                    && entry
                        .is_some_and(|entry| matches!(self.path(&entry).try_exists(), Ok(false)));
                if name.ends_with(UNFINISHED) || is_orphan {
                    remove_file(&file.path())?;
                }
            }
        }
        Ok(())
    }

    /// Saves the picture of a game taken at `taken_at`, as a PNG file without transparency.
    pub fn save_picture(
        &self,
        game: GameId,
        title: &str,
        taken_at: SystemTime,
        picture: &Picture,
    ) -> Result<Entry, Error> {
        let mut file = self.new_file(picture.bytes())?;
        picture.write_png(&mut file, Some(title))?;
        self.adopt(Kind::Picture, game, taken_at, file, picture)
    }

    /// Saves the clip of a game taken at `taken_at`, with `picture`, one of the game then, for
    /// the small one.
    pub fn save_clip(
        &self,
        game: GameId,
        title: &str,
        taken_at: SystemTime,
        clip: &Clip,
        picture: &Picture,
    ) -> Result<Entry, Error> {
        let mut file = self.new_file(clip.size())?;
        clip.write(title, taken_at, &mut file)?;
        self.adopt(Kind::Clip, game, taken_at, file, picture)
    }

    /// An unfinished file of about `size` bytes, to write then [`adopt`](Self::adopt). It is
    /// deleted if it is dropped. Refused when the storage has no room for it.
    pub fn new_file(&self, size: u64) -> Result<NamedTempFile, Error> {
        let stats = statvfs(&self.dir).map_err(io::Error::from)?;
        let free = stats.f_bavail.saturating_mul(stats.f_frsize);
        if free < size.saturating_add(STORAGE_RESERVE) {
            return Err(Error::NoRoom);
        }
        Ok(unfinished(&self.dir)?)
    }

    /// Adds a file made by [`new_file`](Self::new_file), which is whole and holds the title
    /// of its game, with `picture` for the small one. Once this returns, a power cut loses
    /// nothing.
    pub fn adopt(
        &self,
        kind: Kind,
        game: GameId,
        taken_at: SystemTime,
        mut file: NamedTempFile,
        picture: &Picture,
    ) -> Result<Entry, Error> {
        file.as_file().sync_all()?;
        let mut entry = Entry {
            kind,
            game,
            taken_at: CivilTime::utc(taken_at).moment(),
            ordinal: 1,
        };
        while let Err(refused) = file.persist_noclobber(self.path(&entry)) {
            if refused.error.kind() != io::ErrorKind::AlreadyExists {
                return Err(refused.error.into());
            }
            file = refused.file;
            entry.ordinal += 1;
        }
        sync_dir(&self.dir)?;
        if let Err(error) = self.save_thumbnail(&entry, picture) {
            warn!(%entry, %error, "an entry of the album has no small picture");
        }
        Ok(entry)
    }

    fn save_thumbnail(&self, entry: &Entry, picture: &Picture) -> io::Result<()> {
        let mut file = unfinished(&self.dir.join(THUMBNAILS))?;
        let small = picture.shrunk(THUMBNAIL_WIDTH);
        small.write_png(&mut file, None)?;
        file.as_file().sync_all()?;
        file.persist(self.thumbnail(entry))?;
        Ok(())
    }
}

/// The files of a directory; none when it is not there.
fn files(dir: &Path) -> io::Result<impl Iterator<Item = io::Result<fs::DirEntry>>> {
    let files = match fs::read_dir(dir) {
        Ok(files) => Some(files),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    Ok(files.into_iter().flatten())
}

fn unfinished(dir: &Path) -> io::Result<NamedTempFile> {
    tempfile::Builder::new()
        .prefix(".")
        .suffix(UNFINISHED)
        .tempfile_in(dir)
}

/// Deletes a file, if it is there.
fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

fn is_storage_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    const GAME: [u8; 32] = [7; 32];

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)
    }

    /// A picture whose left half is red and right half blue, with a transparent corner.
    fn picture(width: u32, height: u32) -> TestResult<Picture> {
        let mut rgba: Vec<u8> = (0..width * height)
            .flat_map(|index| {
                if index % width < width / 2 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                }
            })
            .collect();
        rgba[3] = 0;
        Ok(Picture::new(width, height, rgba).ok_or("not a picture")?)
    }

    fn decoded(path: &Path) -> TestResult<(png::OutputInfo, Vec<u8>)> {
        let mut reader = png::Decoder::new(io::BufReader::new(File::open(path)?)).read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size().ok_or("too large")?];
        let info = reader.next_frame(&mut pixels)?;
        Ok((info, pixels))
    }

    #[test]
    fn a_picture_is_saved_with_its_title_and_a_small_one() -> TestResult {
        let dir = tempfile::tempdir()?;
        let album = Album::open(&dir.path().join("album"))?;
        let taken_at = at(1_798_238_419) + Duration::from_millis(321);
        let game = GameId::from_digest(GAME);
        let entry = album.save_picture(game, "Pokémon 2: ü", taken_at, &picture(1920, 1080)?)?;
        assert_eq!(entry.to_string(), format!("20261225T224019Z-{game}.png"));
        assert_eq!(album.entries()?, [entry]);
        assert_eq!(album.title(&entry).as_deref(), Some("Pokémon 2: ü"));

        let (info, pixels) = decoded(&album.path(&entry))?;
        assert_eq!((info.width, info.height), (1920, 1080));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(pixels[..3], [255, 0, 0], "nothing is transparent");
        assert_eq!(pixels[pixels.len() - 3..], [0, 0, 255]);
        let (info, pixels) = decoded(&album.thumbnail(&entry))?;
        assert_eq!((info.width, info.height), (480, 270));
        assert_eq!(pixels[..3], [255, 0, 0]);
        assert_eq!(pixels[pixels.len() - 3..], [0, 0, 255]);

        let files = [album.path(&entry), album.thumbnail(&entry)];
        let sizes: u64 = files
            .iter()
            .map(|file| Ok(fs::metadata(file)?.len()))
            .sum::<io::Result<u64>>()?;
        assert_eq!(album.size()?, sizes);
        Ok(())
    }

    #[test]
    fn a_clip_is_saved_with_its_title_and_a_small_picture() -> TestResult {
        let dir = tempfile::tempdir()?;
        let album = Album::open(dir.path())?;
        let mut recording = Recording::new(clip::tests::format()?);
        recording.add_picture(Duration::from_secs(1), &clip::tests::stream(0, true));
        let clip = recording.clip(Duration::from_secs(5))?;
        let game = GameId::from_digest(GAME);
        let entry = album.save_clip(game, "Zelda", at(50), &clip, &picture(960, 540)?)?;
        assert_eq!(entry.kind, Kind::Clip);
        assert_eq!(album.entries()?, [entry]);
        assert_eq!(album.title(&entry).as_deref(), Some("Zelda"));
        let reader = ClipReader::open(File::open(album.path(&entry))?)?;
        assert_eq!(reader.duration(), Duration::from_secs(4));
        let (info, _) = decoded(&album.thumbnail(&entry))?;
        assert_eq!((info.width, info.height), (480, 270));
        Ok(())
    }

    #[test]
    fn the_newest_come_first_and_only_what_is_named_as_an_entry() -> TestResult {
        let dir = tempfile::tempdir()?;
        let album = Album::open(dir.path())?;
        let small = picture(4, 4)?;
        let game = GameId::from_digest(GAME);
        let other = GameId::from_digest([8; 32]);
        let first = album.save_picture(game, "A", at(50), &small)?;
        let last = album.save_picture(other, "B", at(90), &small)?;
        let second = album.save_picture(game, "A", at(50), &small)?;
        let clip = album.adopt(Kind::Clip, game, at(70), album.new_file(0)?, &small)?;
        assert_eq!((first.ordinal, second.ordinal), (1, 2));
        for stranger in ["notes.txt", ".abc.partial", "20261225T224019Z-2.png"] {
            fs::write(dir.path().join(stranger), "")?;
        }
        fs::create_dir(dir.path().join(format!("20261225T224019Z-{game}.png")))?;
        assert_eq!(album.entries()?, [last, clip, second, first]);
        assert_eq!(album.title(&clip), None, "an empty file has no title");
        Ok(())
    }

    #[test]
    fn what_is_deleted_leaves_with_its_small_picture() -> TestResult {
        let dir = tempfile::tempdir()?;
        let album = Album::open(dir.path())?;
        let game = GameId::from_digest(GAME);
        let gone = album.save_picture(game, "A", at(50), &picture(4, 4)?)?;
        let kept = album.save_picture(game, "A", at(60), &picture(4, 4)?)?;
        fs::remove_file(album.thumbnail(&gone))?;
        album.delete(&[gone])?;
        album.delete(&[gone])?;
        assert_eq!(album.entries()?, [kept]);
        assert!(album.thumbnail(&kept).exists());
        album.delete(&[kept])?;
        assert_eq!(album.size()?, 0);
        Ok(())
    }

    #[test]
    fn leftovers_are_cleared_and_nothing_else() -> TestResult {
        let dir = tempfile::tempdir()?;
        let album = Album::open(dir.path())?;
        let game = GameId::from_digest(GAME);
        let kept = album.save_picture(game, "A", at(50), &picture(4, 4)?)?;
        let gone = album.save_picture(game, "A", at(60), &picture(4, 4)?)?;
        fs::remove_file(album.path(&gone))?;
        let (_, unfinished) = album.new_file(0)?.keep()?;
        fs::write(dir.path().join("notes.txt"), "mine")?;
        album.clear_leftovers()?;
        assert!(!album.thumbnail(&gone).exists());
        assert!(!unfinished.exists());
        assert!(album.thumbnail(&kept).exists());
        assert!(dir.path().join("notes.txt").exists());
        assert_eq!(album.entries()?, [kept]);
        Ok(())
    }

    #[test]
    fn a_file_that_eats_the_reserve_is_refused() -> TestResult {
        let dir = tempfile::tempdir()?;
        let album = Album::open(dir.path())?;
        let stats = statvfs(dir.path())?;
        let free = stats.f_bavail * stats.f_frsize;
        assert!(matches!(album.new_file(free), Err(Error::NoRoom)));
        let full = io::Error::from(io::ErrorKind::StorageFull);
        assert!(matches!(Error::from(full), Error::NoRoom));
        Ok(())
    }
}
