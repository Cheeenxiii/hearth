//! The adapters for more than two controllers: which one each game was made
//! for, from a file beside the core
//! (`protocols/engine-manifest.md`).
//!
//! A game made for two controllers may misread them through an adapter, so one
//! is connected only for the games of the file.

use std::collections::HashMap;
use std::ffi::c_uint;
use std::fs;
use std::io;
use std::path::Path;

use anyhow::Context as _;
use serde::Deserialize;
use sha1::{Digest, Sha1};

/// The adapters of a core's systems.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Multitaps {
    multitap: Vec<Multitap>,
}

/// One way to connect adapters, and the games made for it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Multitap {
    /// The libretro device of each of the console's ports, from the first.
    devices: Vec<c_uint>,
    /// Title by [`digest`] of the whole game file.
    games: HashMap<String, String>,
}

impl Multitaps {
    pub fn read(path: &Path) -> anyhow::Result<Multitaps> {
        fs::read_to_string(path)
            .map_err(anyhow::Error::from)
            .and_then(|text| Ok(toml::from_str(&text)?))
            .with_context(|| format!("cannot read the multitaps of {}", path.display()))
    }

    /// The device to connect to each port for the game of this [`digest`];
    /// none for a game the file does not name.
    pub fn devices(&self, digest: &str) -> &[c_uint] {
        self.multitap
            .iter()
            .find(|multitap| multitap.games.contains_key(digest))
            .map_or(&[], |multitap| &multitap.devices)
    }
}

/// The key of a game file: its SHA-1 in lowercase hexadecimal.
pub fn digest(content: &Path) -> io::Result<String> {
    Ok(Sha1::digest(fs::read(content)?)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    /// The SHA-1 of "abc", the first example of FIPS 180-2, and of nothing.
    const MULTITAPS: &str = r#"
        [[multitap]]
        devices = [1, 257]
        games.a9993e364706816aba3e25717850c26c9cd0d89d = "Four Friends"

        [[multitap]]
        devices = [513]
        games.da39a3ee5e6b4b0d3255bfef95601890afd80709 = "Nobody"
    "#;

    fn multitaps(text: &str) -> anyhow::Result<Multitaps> {
        let file = tempfile::NamedTempFile::new()?;
        fs::write(&file, text)?;
        Multitaps::read(file.path())
    }

    #[test]
    fn a_game_gets_the_adapter_it_was_made_for() -> anyhow::Result<()> {
        let multitaps = multitaps(MULTITAPS)?;
        let content = tempfile::NamedTempFile::new()?;
        assert_eq!(multitaps.devices(&digest(content.path())?), [513]);
        fs::write(&content, "abc")?;
        assert_eq!(multitaps.devices(&digest(content.path())?), [1, 257]);
        fs::write(&content, "abcd")?;
        assert!(multitaps.devices(&digest(content.path())?).is_empty());
        Ok(())
    }

    #[test]
    fn an_unknown_key_is_refused() {
        assert!(multitaps(&format!("{MULTITAPS}\nplayers = 4")).is_err());
    }

    /// The files Hearth ships name each game once, by a key that can match.
    #[test]
    fn the_shipped_files_are_consistent() -> anyhow::Result<()> {
        let cores = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../cores");
        for core in ["blastem", "mesen-s"] {
            let multitaps = Multitaps::read(&cores.join(core).join("multitaps.toml"))?;
            let mut seen = HashSet::new();
            for (digest, title) in multitaps.multitap.iter().flat_map(|m| &m.games) {
                let valid = digest.len() == 40
                    && digest
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
                assert!(valid, "{core}: {title}: {digest}");
                assert!(seen.insert(digest), "{core}: {title} is there twice");
            }
            assert!(!seen.is_empty(), "{core}");
        }
        Ok(())
    }
}
