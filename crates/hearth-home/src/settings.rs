//! What the owner of the machine chooses.

use std::fmt;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use crate::reach::Network;

/// The longest name of a service, in characters: that of a machine under Linux.
const NAME_LENGTH: usize = 64;

/// The letters of the sizes, each 1024 times the one before.
const UNITS: [char; 4] = ['K', 'M', 'G', 'T'];

/// What a service is started with.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The directory of all that the service keeps.
    pub data: PathBuf,
    /// A directory of games that the service only reads.
    pub games: Option<PathBuf>,
    /// What the consoles call the service.
    pub name: Name,
    /// The addresses it answers besides those of its own network.
    pub allow: Vec<Network>,
    /// What the earlier saves of all games may take.
    pub history_limit: Size,
}

/// Why a service cannot start with its settings.
#[derive(Debug, thiserror::Error)]
pub enum Unusable {
    #[error("cannot create the directory of data {path}: {source}")]
    Create { path: PathBuf, source: io::Error },
    #[error("cannot open {path}: {source}")]
    Open { path: PathBuf, source: io::Error },
    #[error("the user {user}, which runs this service, may not open {0}", user = rustix::process::geteuid())]
    NotAllowed(PathBuf),
    #[error("{0} is not a directory")]
    NotADirectory(PathBuf),
    #[error("the directory of data {data} and that of games {games} are inside one another")]
    Nested { data: PathBuf, games: PathBuf },
}

impl Settings {
    /// Makes the directory of data if it is missing, for this account alone, and checks both
    /// directories.
    pub fn prepare(&self) -> Result<(), Unusable> {
        match DirBuilder::new().mode(0o700).create(&self.data) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                return Err(Unusable::Create {
                    path: self.data.clone(),
                    source: error,
                });
            }
            _ => {}
        }
        let data = directory(&self.data)?;
        if let Some(games) = &self.games {
            let real = directory(games)?;
            if real.starts_with(&data) || data.starts_with(&real) {
                return Err(Unusable::Nested {
                    data: self.data.clone(),
                    games: games.clone(),
                });
            }
        }
        Ok(())
    }
}

/// Where a directory that can be listed really is.
fn directory(path: &Path) -> Result<PathBuf, Unusable> {
    let open = |source: io::Error| match source.kind() {
        io::ErrorKind::PermissionDenied => Unusable::NotAllowed(path.to_owned()),
        _ => Unusable::Open {
            path: path.to_owned(),
            source,
        },
    };
    let real = fs::canonicalize(path).map_err(open)?;
    if !real.is_dir() {
        return Err(Unusable::NotADirectory(path.to_owned()));
    }
    fs::read_dir(&real).map_err(open)?;
    Ok(real)
}

/// The name of a service, a line that fits on the screen of a console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name(String);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("a name has 1 to {NAME_LENGTH} characters, without a line break")]
pub struct InvalidName;

impl Name {
    /// The name of the machine.
    pub fn of_the_machine() -> Result<Self, InvalidName> {
        rustix::system::uname()
            .nodename()
            .to_str()
            .map_err(|_| InvalidName)?
            .parse()
    }
}

impl FromStr for Name {
    type Err = InvalidName;

    fn from_str(text: &str) -> Result<Self, InvalidName> {
        let name = text.trim();
        let fits = (1..=NAME_LENGTH).contains(&name.chars().count());
        if !fits || name.chars().any(char::is_control) {
            return Err(InvalidName);
        }
        Ok(Self(name.to_owned()))
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A number of bytes, written as `20G`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size(pub u64);

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("a size is a whole number followed by K, M, G or T, such as 20G")]
pub struct InvalidSize;

impl FromStr for Size {
    type Err = InvalidSize;

    fn from_str(text: &str) -> Result<Self, InvalidSize> {
        let number = text.trim_end_matches(|character: char| character.is_ascii_alphabetic());
        let mut unit = text[number.len()..].chars();
        let bytes: u64 = number.parse().map_err(|_| InvalidSize)?;
        let steps = match (unit.next(), unit.next()) {
            (None, _) => 0,
            (Some(letter), None) => UNITS
                .iter()
                .position(|unit| unit.eq_ignore_ascii_case(&letter))
                .map(|position| position + 1)
                .ok_or(InvalidSize)?,
            _ => return Err(InvalidSize),
        };
        (0..steps)
            .try_fold(bytes, |bytes, _| bytes.checked_mul(1024))
            .map(Self)
            .ok_or(InvalidSize)
    }
}

impl fmt::Display for Size {
    /// Rounds down to a tenth of the unit.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut unit = None;
        let mut scale = 1;
        for letter in UNITS {
            if self.0 / scale < 1024 {
                break;
            }
            scale *= 1024;
            unit = Some(letter);
        }
        let whole = self.0 / scale;
        let tenth = (self.0 % scale) * 10 / scale;
        write!(f, "{whole}")?;
        if tenth > 0 {
            write!(f, ".{tenth}")?;
        }
        match unit {
            Some(unit) => write!(f, "{unit}"),
            None => write!(f, " bytes"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    type Outcome = Result<(), Box<dyn std::error::Error>>;

    fn settings(data: PathBuf, games: Option<PathBuf>) -> Result<Settings, InvalidName> {
        Ok(Settings {
            data,
            games,
            name: "server".parse()?,
            allow: Vec::new(),
            history_limit: Size(0),
        })
    }

    #[test]
    fn a_size_is_read_and_shown() -> Outcome {
        for (text, bytes, shown) in [
            ("0", 0, "0 bytes"),
            ("1023", 1023, "1023 bytes"),
            ("512M", 512 << 20, "512M"),
            ("20g", 20 << 30, "20G"),
            ("1536K", 1536 << 10, "1.5M"),
            ("3T", 3 << 40, "3T"),
            ("5000T", 5000 << 40, "5000T"),
        ] {
            let size: Size = text.parse()?;
            assert_eq!(size, Size(bytes), "{text}");
            assert_eq!(size.to_string(), shown);
        }
        for text in ["", "G", "20GB", "-1", "1.5G", "20 G", "20é", "17000000T"] {
            assert_eq!(text.parse::<Size>(), Err(InvalidSize), "{text}");
        }
        Ok(())
    }

    #[test]
    fn a_name_is_one_line() -> Outcome {
        assert_eq!(" Living room ".parse::<Name>()?.to_string(), "Living room");
        assert!("é".repeat(64).parse::<Name>().is_ok());
        for text in ["", "  ", "two\nlines", &"a".repeat(65)] {
            assert_eq!(text.parse::<Name>(), Err(InvalidName), "{text}");
        }
        Ok(())
    }

    #[test]
    fn the_directory_of_data_is_made_for_one_account() -> Outcome {
        let root = tempfile::tempdir()?;
        let data = root.path().join("data");
        settings(data.clone(), None)?.prepare()?;
        assert_eq!(fs::metadata(&data)?.permissions().mode() & 0o777, 0o700);
        settings(data, None)?.prepare()?;

        let deeper = settings(root.path().join("missing/data"), None)?.prepare();
        assert!(matches!(deeper, Err(Unusable::Create { .. })));
        Ok(())
    }

    #[test]
    fn a_directory_of_games_is_there_and_apart() -> Outcome {
        let root = tempfile::tempdir()?;
        let data = root.path().join("data");
        let games = root.path().join("games");
        let missing = settings(data.clone(), Some(games.clone()))?.prepare();
        assert!(matches!(missing, Err(Unusable::Open { .. })));

        fs::write(&games, "")?;
        let file = settings(data.clone(), Some(games.clone()))?.prepare();
        assert!(matches!(file, Err(Unusable::NotADirectory(_))));

        fs::remove_file(&games)?;
        fs::create_dir(&games)?;
        settings(data.clone(), Some(games.clone()))?.prepare()?;

        for games in [data.clone(), root.path().to_owned()] {
            let nested = settings(data.clone(), Some(games))?.prepare();
            assert!(matches!(nested, Err(Unusable::Nested { .. })));
        }
        std::os::unix::fs::symlink(&data, root.path().join("link"))?;
        let nested = settings(data, Some(root.path().join("link")))?.prepare();
        assert!(matches!(nested, Err(Unusable::Nested { .. })));
        Ok(())
    }
}
