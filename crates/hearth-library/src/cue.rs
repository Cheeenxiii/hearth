//! Disc images described by a `.cue` sheet: a text file naming the files that hold the
//! tracks of the disc, relative to itself.

use crate::files::{self, Folder, GameFile};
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
    let text = folder.read(&sheet, SHEET_LIMIT)?;
    let text = String::from_utf8_lossy(&text);
    let tracks = tracks(&text);
    if tracks.is_empty() {
        return Err(PackageError::Damaged);
    }
    if tracks.len() > TRACK_LIMIT {
        return Err(PackageError::NotRecognised);
    }
    let beside = &path[..path.len() - format::base_name(path).len()];
    let mut files = vec![GameFile {
        path: path.to_owned(),
        found: sheet,
        data: false,
    }];
    for track in tracks {
        let path = format!("{beside}{track}");
        files.push(GameFile {
            found: files::locate(folder, &path)?,
            path,
            data: true,
        });
    }
    Ok(files)
}

/// The files that the `FILE` commands of a sheet name, each once, up to the first over
/// [`TRACK_LIMIT`]. A name is in quotes, or ends at the first space.
fn tracks(sheet: &str) -> Vec<&str> {
    let mut tracks = Vec::new();
    for line in sheet.trim_start_matches('\u{feff}').lines() {
        let Some((command, rest)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        if !command.eq_ignore_ascii_case("FILE") {
            continue;
        }
        let rest = rest.trim_start();
        let name = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next(),
            None => rest.split_whitespace().next(),
        };
        if let Some(name) = name
            && !tracks.contains(&name)
        {
            tracks.push(name);
            if tracks.len() > TRACK_LIMIT {
                break;
            }
        }
    }
    tracks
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
}
