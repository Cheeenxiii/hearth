//! Game ids: the SHA-256 of a game's data.

use std::fmt;
use std::fs::File;
use std::io;
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct GameId([u8; 32]);

impl GameId {
    /// The id of content whose SHA-256 digest is `digest`.
    pub fn from_digest(digest: [u8; 32]) -> Self {
        Self(digest)
    }

    /// The id of a game whose data files have these SHA-256 digests
    /// ([ADR 0031](../../../docs/adr/0031-games-of-several-files.md)): that of the file when
    /// there is one, else the digest of all of them in ascending order, so that neither the
    /// names of the files nor their order counts.
    pub fn of_files(mut digests: Vec<[u8; 32]>) -> Self {
        if let [digest] = digests[..] {
            return Self(digest);
        }
        digests.sort_unstable();
        let mut sha256 = Sha256::new_with_prefix(b"hearth game 1\n");
        for digest in &digests {
            sha256.update(digest);
        }
        Self(sha256.finalize().into())
    }

    /// Hashes the content file. Reads the whole file: call it off the UI thread.
    pub fn of_file(path: &Path) -> io::Result<Self> {
        let mut hasher = Hasher(Sha256::new());
        io::copy(&mut File::open(path)?, &mut hasher)?;
        Ok(Self::from_digest(hasher.0.finalize().into()))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Feeds `io::copy` into the hash.
struct Hasher(Sha256);

impl io::Write for Hasher {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl fmt::Display for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GameId({self})")
    }
}

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("invalid game id {0:?}: 64 lowercase hexadecimal digits expected")]
pub struct InvalidGameId(pub String);

impl FromStr for GameId {
    type Err = InvalidGameId;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || InvalidGameId(s.to_owned());
        if s.len() != 64 {
            return Err(invalid());
        }
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip(s.as_bytes().chunks_exact(2)) {
            let digit = |c: u8| match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                _ => None,
            };
            *byte = digit(pair[0])
                .zip(digit(pair[1]))
                .map(|(high, low)| high << 4 | low)
                .ok_or_else(invalid)?;
        }
        Ok(Self(bytes))
    }
}

impl TryFrom<String> for GameId {
    type Error = InvalidGameId;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<GameId> for String {
    fn from(id: GameId) -> Self {
        id.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn of_file_is_the_sha256_of_the_content() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("game.gba");
        std::fs::write(&path, b"abc")?;
        assert_eq!(GameId::of_file(&path)?.to_string(), ABC);
        Ok(())
    }

    #[test]
    fn the_id_of_several_files_depends_on_their_data_alone() {
        let id = GameId::of_files(vec![[2; 32], [1; 32], [1; 32]]);
        // printf 'hearth game 1\n' and the three digests, piped into sha256sum.
        assert_eq!(
            id.to_string(),
            "299e525359802350a3ad12fab19c227f954e8fe5f15b70d9ab5796f0a72bdb1e"
        );
        assert_eq!(id, GameId::of_files(vec![[1; 32], [2; 32], [1; 32]]));
        assert_ne!(id, GameId::of_files(vec![[1; 32], [2; 32]]));
        assert_eq!(
            GameId::of_files(vec![[1; 32]]),
            GameId::from_digest([1; 32])
        );
    }

    #[test]
    fn of_file_hashes_an_empty_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("empty");
        std::fs::write(&path, b"")?;
        assert_eq!(
            GameId::of_file(&path)?.to_string(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        Ok(())
    }

    #[test]
    fn of_file_reports_a_missing_file() -> TestResult {
        let dir = tempfile::tempdir()?;
        assert!(GameId::of_file(&dir.path().join("absent")).is_err());
        Ok(())
    }

    #[test]
    fn display_and_from_str_round_trip() -> TestResult {
        let id: GameId = ABC.parse()?;
        assert_eq!(id.to_string(), ABC);
        assert_eq!(format!("{id:?}"), format!("GameId({ABC})"));
        Ok(())
    }

    #[test]
    fn display_pads_small_bytes() -> TestResult {
        let text = "00".repeat(31) + "0f";
        let id: GameId = text.parse()?;
        assert_eq!(id.to_string(), text);
        Ok(())
    }

    #[test]
    fn from_str_rejects_a_wrong_length() {
        for text in ["", &ABC[..63], &format!("{ABC}0"), &ABC[..32]] {
            assert_eq!(
                text.parse::<GameId>(),
                Err(InvalidGameId(text.to_owned())),
                "{text:?}"
            );
        }
    }

    #[test]
    fn from_str_rejects_uppercase_hex() {
        assert!(ABC.to_uppercase().parse::<GameId>().is_err());
    }

    #[test]
    fn from_str_rejects_non_hex() {
        let text = format!("{}g", &ABC[..63]);
        assert!(text.parse::<GameId>().is_err());
        let text = format!("{}é", &ABC[..62]);
        assert_eq!(text.len(), 64);
        assert!(text.parse::<GameId>().is_err());
    }
}
