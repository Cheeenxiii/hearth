//! Disc images described by a `.cue` sheet: a text file naming the files that hold the
//! tracks of the disc, relative to itself.

use crate::files::{self, Folder, Found, GameFile};
use crate::format;
use crate::package::PackageError;

/// Largest sheet read, in bytes.
const SHEET_LIMIT: u64 = 64 * 1024;

/// Most tracks a disc has, and so most files a sheet names.
const TRACK_LIMIT: usize = 99;

/// The sheet at `path` in `folder` and the files it names, in its order.
pub(crate) fn files(path: &str, folder: &mut dyn Folder) -> Result<Vec<GameFile>, PackageError> {
    let sheet = files::locate(folder, path)?;
    if sheet.size > SHEET_LIMIT {
        return Err(PackageError::NotRecognised);
    }
    let text = folder.read_at(&sheet, 0, SHEET_LIMIT)?;
    let text = String::from_utf8_lossy(&text);
    let tracks = tracks(&text);
    if tracks.is_empty() {
        return Err(PackageError::Damaged);
    }
    if tracks.len() > TRACK_LIMIT {
        return Err(PackageError::NotRecognised);
    }
    let mut files = vec![GameFile {
        path: path.to_owned(),
        found: sheet,
        data: false,
    }];
    for track in tracks {
        let path = beside(path, track);
        files.push(GameFile {
            found: files::locate(folder, &path)?,
            path,
            data: true,
        });
    }
    Ok(files)
}

/// The path of the file that the sheet at `path` names `track`.
pub(crate) fn beside(path: &str, track: &str) -> String {
    let folder = &path[..path.len() - format::base_name(path).len()];
    format!("{folder}{track}")
}

/// The files that a sheet names, each once, up to the first over [`TRACK_LIMIT`].
fn tracks(sheet: &str) -> Vec<&str> {
    let mut tracks = Vec::new();
    for name in commands(sheet).filter_map(|(command, rest)| file(command, rest)) {
        if !tracks.contains(&name) {
            tracks.push(name);
            if tracks.len() > TRACK_LIMIT {
                break;
            }
        }
    }
    tracks
}

/// The first track of a disc, when it holds data.
#[derive(PartialEq, Eq, Debug)]
pub(crate) struct DataTrack {
    /// Its file, as the sheet names it.
    pub file: String,
    /// The bytes a sector takes there.
    pub sector_size: usize,
    /// Its first sector in the file.
    pub first_sector: u64,
}

/// The first track of the disc of `sheet`, or `None` when it is music, or data stored in a
/// way that Hearth does not know.
pub(crate) fn data_track(
    sheet: &Found,
    folder: &mut dyn Folder,
) -> Result<Option<DataTrack>, PackageError> {
    let text = folder.read_at(sheet, 0, SHEET_LIMIT)?;
    Ok(first_track(&String::from_utf8_lossy(&text)))
}

fn first_track(sheet: &str) -> Option<DataTrack> {
    let mut lines = commands(sheet);
    let file = lines.find_map(|(command, rest)| file(command, rest))?;
    let kind = lines.find_map(|(command, rest)| {
        let is_track = command.eq_ignore_ascii_case("TRACK");
        is_track.then(|| rest.split_whitespace().nth(1)).flatten()
    })?;
    let (mode, sector_size) = kind.split_once('/')?;
    if !mode.to_ascii_uppercase().starts_with("MODE") {
        return None;
    }
    let sector_size = sector_size.parse().ok()?;
    let start = lines.find_map(|(command, rest)| {
        let mut words = rest.split_whitespace();
        let is_start = command.eq_ignore_ascii_case("INDEX")
            && words.next().and_then(|number| number.parse().ok()) == Some(1);
        is_start.then(|| words.next()).flatten()
    })?;
    Some(DataTrack {
        file: file.to_owned(),
        sector_size: [2048, 2336, 2352]
            .contains(&sector_size)
            .then_some(sector_size)?,
        first_sector: sectors(start)?,
    })
}

/// A time of a sheet, in minutes, seconds and sectors, of which a second has 75.
fn sectors(time: &str) -> Option<u64> {
    let mut parts = time.splitn(3, ':').map(|part| part.parse::<u32>().ok());
    let mut next = || parts.next().flatten().map(u64::from);
    let (minutes, seconds, sectors) = (next()?, next()?, next()?);
    Some((minutes * 60 + seconds) * 75 + sectors)
}

/// The commands of a sheet, each with the rest of its line.
fn commands(sheet: &str) -> impl Iterator<Item = (&str, &str)> {
    sheet
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| line.trim().split_once(char::is_whitespace))
}

/// The name that a `FILE` command gives, in quotes, or ending at the first space.
fn file<'a>(command: &str, rest: &'a str) -> Option<&'a str> {
    if !command.eq_ignore_ascii_case("FILE") {
        return None;
    }
    let rest = rest.trim_start();
    match rest.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => rest.split_whitespace().next(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_names_its_tracks() {
        let sheet = "\u{feff}REM GENRE Racing\r\n\
                     FILE \"Game (Track 1).bin\" BINARY\r\n  TRACK 01 MODE2/2352\r\n    INDEX 01 00:00:00\r\n\
                     file Track2.bin BINARY\r\n  TRACK 02 AUDIO\r\n\
                     FILE \"Game (Track 1).bin\" BINARY\r\n  TITLE \"FILE x\"\r\n";
        assert_eq!(tracks(sheet), ["Game (Track 1).bin", "Track2.bin"]);
        assert!(tracks("FILE").is_empty());
        assert_eq!(tracks("FILE \"unclosed.bin"), ["unclosed.bin"]);
        let long: String = (0..200).map(|n| format!("FILE {n}.bin BINARY\n")).collect();
        assert_eq!(tracks(&long).len(), TRACK_LIMIT + 1);
    }

    #[test]
    fn the_first_track_is_where_its_index_says() {
        let track = |rest: &str| first_track(&format!("FILE \"a b.bin\" BINARY\n{rest}"));
        let found = |sector_size, first_sector| {
            Some(DataTrack {
                file: "a b.bin".into(),
                sector_size,
                first_sector,
            })
        };
        assert_eq!(
            track(" TRACK 01 MODE2/2352\n  INDEX 01 00:00:00"),
            found(2352, 0)
        );
        assert_eq!(
            track(" track 01 mode1/2048\n  INDEX 00 00:00:00\n  INDEX 01 01:02:03"),
            found(2048, 4653)
        );
        for rest in [
            "",
            " TRACK 01 AUDIO\n  INDEX 01 00:00:00\n TRACK 02 MODE1/2352\n  INDEX 01 00:02:00",
            " TRACK 01 MODE1/0\n  INDEX 01 00:00:00",
            " TRACK 01 MODE1/2352",
            " TRACK 01 MODE1/2352\n  INDEX 01 00:00",
        ] {
            assert_eq!(track(rest), None, "{rest}");
        }
    }
}
