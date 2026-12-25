//! What a save holds: the tree of its directory, without what is not the game's.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, FileType};
use std::io::{self, BufRead as _, BufReader};
use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::Path;

use hearth_id::is_storable;
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::hexadecimal::hexadecimal;
use crate::record::{NEW_RECORD_FILE, RECORD_FILE};

/// The slots of the container of ADR 0013.
const CONTAINER_SLOTS: [&str; 2] = ["save.0", "save.1"];

/// What an overlay sets on a directory that hides the one below it.
const OPAQUE: &str = "user.overlay.opaque";

hexadecimal! {
    /// A SHA-256.
    Digest, 32
}

impl Digest {
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// Reads all of `reader`, and gives the count of its bytes too.
    pub fn of_reader(reader: impl io::Read) -> io::Result<(Self, u64)> {
        let mut reader = BufReader::with_capacity(1 << 16, reader);
        let (mut digest, mut size) = (Sha256::new(), 0);
        loop {
            let bytes = reader.fill_buf()?;
            if bytes.is_empty() {
                return Ok((Self(digest.finalize().into()), size));
            }
            digest.update(bytes);
            let read = bytes.len();
            size += read as u64;
            reader.consume(read);
        }
    }
}

/// Something in the directory of a save.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Entry {
    Directory {
        /// Whether it hides the directory of the game at the same path.
        #[serde(default)]
        is_opaque: bool,
    },
    File {
        digest: Digest,
        size: u64,
        #[serde(default)]
        is_executable: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        meaning: Option<Meaning>,
    },
    Link {
        target: String,
    },
    /// A file of the game that the player's game deleted.
    Hidden,
}

/// What a file says once what changes by itself is left out, such as the clock of a
/// cartridge.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Meaning {
    /// What stands for the path, when that changes by itself too.
    pub name: String,
    pub digest: Digest,
}

/// What a file or a directory is for a save.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Part {
    /// Content, as it is.
    Whole,
    /// Content, whose meaning is compared instead of its bytes.
    Meaning(Meaning),
    /// Not content: it is neither compared nor sent.
    None,
}

/// All that a save holds, by path.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(into = "BTreeMap<String, Entry>", try_from = "BTreeMap<String, Entry>")]
pub struct Contents(BTreeMap<String, Entry>);

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum InvalidContents {
    #[error("no save can hold the path {0:?}")]
    Path(String),
    /// Written through a link, a file could land anywhere.
    #[error("{0:?} is not in a directory of the save")]
    Parent(String),
}

impl Contents {
    /// Reads the save in `directory`. `part` says what the file or the directory at a path
    /// is, for those that this crate does not know: the caller knows the engine and the
    /// recipe of the game.
    ///
    /// Fails if a file has a name that another device could not keep, or if one changes
    /// into something else meanwhile.
    pub fn read(
        directory: &Path,
        mut part: impl FnMut(&str) -> io::Result<Part>,
    ) -> io::Result<Self> {
        let mut contents = BTreeMap::new();
        let mut pending = vec![String::new()];
        while let Some(parent) = pending.pop() {
            for entry in fs::read_dir(directory.join(&parent))? {
                let entry = entry?;
                let name = entry.file_name();
                let path = match (parent.as_str(), name.to_str()) {
                    ("", Some(name)) => name.to_owned(),
                    (parent, Some(name)) => format!("{parent}/{name}"),
                    (_, None) => return Err(unstorable(&entry.path())),
                };
                if is_of_the_console(&path) {
                    continue;
                }
                let part = part(&path)?;
                if part == Part::None {
                    continue;
                }
                if !is_storable(&path) {
                    return Err(unstorable(&entry.path()));
                }
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    pending.push(path.clone());
                }
                contents.insert(path, read_entry(&entry.path(), kind, part)?);
            }
        }
        Ok(Self(contents))
    }

    /// The digest that tells whether two saves are the same.
    pub fn digest(&self) -> Digest {
        let mut meant: Vec<(&str, &Entry)> = self
            .0
            .iter()
            .map(|(path, entry)| match entry {
                Entry::File {
                    meaning: Some(meaning),
                    ..
                } => (meaning.name.as_str(), entry),
                _ => (path.as_str(), entry),
            })
            .collect();
        meant.sort_by_key(|(name, _)| *name);
        let mut digest = Sha256::new_with_prefix(b"hearth save 1\n");
        let text = |digest: &mut Sha256, text: &str| {
            digest.update((text.len() as u64).to_le_bytes());
            digest.update(text);
        };
        for (name, entry) in meant {
            text(&mut digest, name);
            match entry {
                Entry::Directory { is_opaque } => digest.update([0, u8::from(*is_opaque)]),
                Entry::File {
                    digest: bytes,
                    is_executable,
                    meaning,
                    ..
                } => {
                    digest.update([1, u8::from(*is_executable)]);
                    let said = meaning.as_ref().map_or(bytes, |meaning| &meaning.digest);
                    digest.update(said.as_bytes());
                }
                Entry::Link { target } => {
                    digest.update([2, 0]);
                    text(&mut digest, target);
                }
                Entry::Hidden => digest.update([3, 0]),
            }
        }
        Digest(digest.finalize().into())
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, &Entry)> {
        self.0.iter().map(|(path, entry)| (path.as_str(), entry))
    }

    pub fn get(&self, path: &str) -> Option<&Entry> {
        self.0.get(path)
    }

    /// The digest and the size of each file, once for those that are the same.
    pub fn files(&self) -> BTreeSet<(Digest, u64)> {
        self.0
            .values()
            .filter_map(|entry| match entry {
                Entry::File { digest, size, .. } => Some((*digest, *size)),
                _ => None,
            })
            .collect()
    }

    /// The size of the files, in bytes.
    pub fn size(&self) -> u64 {
        self.0
            .values()
            .map(|entry| match entry {
                Entry::File { size, .. } => *size,
                _ => 0,
            })
            .fold(0, u64::saturating_add)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl TryFrom<BTreeMap<String, Entry>> for Contents {
    type Error = InvalidContents;

    fn try_from(entries: BTreeMap<String, Entry>) -> Result<Self, Self::Error> {
        for path in entries.keys() {
            if !is_storable(path) || is_of_the_console(path) {
                return Err(InvalidContents::Path(path.clone()));
            }
            let is_in_a_directory = path.rsplit_once('/').is_none_or(|(parent, _)| {
                matches!(entries.get(parent), Some(Entry::Directory { .. }))
            });
            if !is_in_a_directory {
                return Err(InvalidContents::Parent(path.clone()));
            }
        }
        Ok(Self(entries))
    }
}

impl From<Contents> for BTreeMap<String, Entry> {
    fn from(contents: Contents) -> Self {
        contents.0
    }
}

/// Whether a path of a save directory is the library's, or what the container of ADR 0013
/// leaves beside its slots.
fn is_of_the_console(path: &str) -> bool {
    path == RECORD_FILE
        || path == NEW_RECORD_FILE
        || CONTAINER_SLOTS.iter().any(|slot| {
            path.strip_prefix(slot)
                .is_some_and(|rest| rest == ".new" || rest.starts_with(".damaged-"))
        })
}

fn read_entry(path: &Path, kind: FileType, part: Part) -> io::Result<Entry> {
    if kind.is_dir() {
        Ok(Entry::Directory {
            is_opaque: is_opaque(path)?,
        })
    } else if kind.is_file() {
        let file = File::open(path)?;
        let is_executable = file.metadata()?.permissions().mode() & 0o100 != 0;
        let (digest, size) = Digest::of_reader(file)?;
        Ok(Entry::File {
            digest,
            size,
            is_executable,
            meaning: match part {
                Part::Meaning(meaning) => Some(meaning),
                Part::Whole | Part::None => None,
            },
        })
    } else if kind.is_symlink() {
        let target = fs::read_link(path)?;
        let target = target.to_str().ok_or_else(|| unstorable(path))?;
        Ok(Entry::Link {
            target: target.to_owned(),
        })
    } else if kind.is_char_device() && fs::symlink_metadata(path)?.rdev() == 0 {
        Ok(Entry::Hidden)
    } else {
        Err(unstorable(path))
    }
}

fn is_opaque(directory: &Path) -> io::Result<bool> {
    let mut value = [0; 8];
    match rustix::fs::lgetxattr(directory, OPAQUE, &mut value) {
        Ok(length) => Ok(value[..length] == *b"y"),
        Err(Errno::NODATA | Errno::OPNOTSUPP) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn unstorable(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("no other device can keep {}", path.display()),
    )
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use rustix::fs::{CWD, FileType as NodeType, Mode, XattrFlags, makedev, mknodat, setxattr};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn whole(_: &str) -> io::Result<Part> {
        Ok(Part::Whole)
    }

    #[test]
    fn everything_of_the_game_is_content_and_nothing_else() -> TestResult {
        let directory = tempfile::tempdir()?;
        let at = |path: &str| directory.path().join(path);
        fs::create_dir_all(at("game/empty"))?;
        fs::create_dir_all(at("game.work/work"))?;
        fs::write(at("game/settings.ini"), b"volume=3")?;
        fs::set_permissions(at("game/settings.ini"), fs::Permissions::from_mode(0o755))?;
        symlink("settings.ini", at("game/link"))?;
        mknodat(
            CWD,
            at("game/deleted"),
            NodeType::CharacterDevice,
            Mode::empty(),
            makedev(0, 0),
        )?;
        setxattr(at("game"), OPAQUE, b"y", XattrFlags::empty())?;
        for path in [RECORD_FILE, "save.0.new", "save.1.damaged-0"] {
            fs::write(at(path), b"")?;
        }

        let contents = Contents::read(directory.path(), |path| {
            Ok(if path == "game.work" {
                Part::None
            } else {
                Part::Whole
            })
        })?;
        let expected = [
            ("game", Entry::Directory { is_opaque: true }),
            ("game/deleted", Entry::Hidden),
            ("game/empty", Entry::Directory { is_opaque: false }),
            (
                "game/link",
                Entry::Link {
                    target: "settings.ini".to_owned(),
                },
            ),
            (
                "game/settings.ini",
                Entry::File {
                    digest: Digest::of(b"volume=3"),
                    size: 8,
                    is_executable: true,
                    meaning: None,
                },
            ),
        ];
        assert!(
            contents
                .entries()
                .eq(expected.iter().map(|(path, entry)| (*path, entry))),
            "{contents:?}"
        );
        assert_eq!(contents.size(), 8);
        let sent = serde_json::to_string(&contents)?;
        assert_eq!(serde_json::from_str::<Contents>(&sent)?, contents);
        Ok(())
    }

    #[test]
    fn the_digest_follows_the_meaning_of_a_file() -> TestResult {
        let read = |slot: &str, bytes: &[u8], meaning: Option<&[u8]>| {
            let directory = tempfile::tempdir()?;
            fs::write(directory.path().join(slot), bytes)?;
            let contents = Contents::read(directory.path(), |_| {
                Ok(meaning.map_or(Part::Whole, |meaning| {
                    Part::Meaning(Meaning {
                        name: "save".to_owned(),
                        digest: Digest::of(meaning),
                    })
                }))
            })?;
            io::Result::Ok(contents.digest())
        };
        let first = read("save.0", b"noon", Some(b"badges"))?;
        assert_eq!(first, read("save.1", b"one o'clock", Some(b"badges"))?);
        assert_ne!(first, read("save.0", b"noon", Some(b"more badges"))?);
        assert_ne!(first, read("save.0", b"noon", None)?);
        assert_ne!(read("a", b"", None)?, read("b", b"", None)?);
        Ok(())
    }

    #[test]
    fn a_name_that_is_not_text_is_refused() -> TestResult {
        use std::os::unix::ffi::OsStrExt as _;
        let directory = tempfile::tempdir()?;
        let name = std::ffi::OsStr::from_bytes(b"\xff");
        fs::write(directory.path().join(name), b"")?;
        assert!(Contents::read(directory.path(), whole).is_err());
        Ok(())
    }

    #[test]
    fn what_arrives_stays_in_the_save() {
        let link = Entry::Link {
            target: "/etc".to_owned(),
        };
        let read = |entries: &[(&str, &Entry)]| {
            let entries = entries
                .iter()
                .map(|(path, entry)| ((*path).to_owned(), (*entry).clone()))
                .collect::<BTreeMap<_, _>>();
            Contents::try_from(entries)
        };
        assert!(read(&[("a", &link)]).is_ok());
        for path in ["../a", "/a", "a//b", ".revision", "save.0.damaged-3"] {
            assert_eq!(
                read(&[(path, &Entry::Hidden)]),
                Err(InvalidContents::Path(path.to_owned()))
            );
        }
        assert_eq!(
            read(&[("a", &link), ("a/b", &Entry::Hidden)]),
            Err(InvalidContents::Parent("a/b".to_owned()))
        );
        assert_eq!(
            read(&[("a/b", &Entry::Hidden)]),
            Err(InvalidContents::Parent("a/b".to_owned()))
        );
    }
}
