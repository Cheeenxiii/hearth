//! What the game host remembers between runs: the level a television was
//! settled at (ADR 0024).
#![allow(unsafe_code)]

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use glow::HasContext as _;

use crate::libretro::PixelFormat;
use crate::video::rendering::{Inputs, Level};

/// The directory of the cache, inside the engine's.
const DIRECTORY: &str = "original-screen";
/// The line that holds the level, after the key.
const LEVEL_FIELD: &str = "level=";

/// A cache the engine may lose at any time, and the only place where the
/// game host keeps what it learned. Without a directory nothing is
/// remembered.
#[derive(Clone, Debug, Default)]
pub struct Cache {
    directory: Option<PathBuf>,
}

/// Everything the cost of a level depends on, as text.
#[derive(Debug, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// The key of a measurement made on the current context.
    pub fn new(
        gl: &glow::Context,
        format: PixelFormat,
        inputs: &Inputs,
        frame_period: Duration,
    ) -> Key {
        // SAFETY: the context is current on this thread.
        let (renderer, version) = unsafe {
            (
                gl.get_parameter_string(glow::RENDERER),
                gl.get_parameter_string(glow::VERSION),
            )
        };
        Key(format!(
            "renderer={renderer}\nversion={version}\nformat={format:?}\n\
             kind={:?}\nframe={}x{}\npicture={}x{}\npanel={:?}\nsubpixel={}\n\
             frame_period_ns={}\nshaders={}\n",
            inputs.kind,
            inputs.frame.0,
            inputs.frame.1,
            inputs.picture.0,
            inputs.picture.1,
            inputs.screen.panel,
            inputs.screen.subpixel.name(),
            frame_period.as_nanos(),
            env!("HEARTH_SHADERS_DIGEST"),
        ))
    }

    /// The name of the file that holds the entry.
    fn file_name(&self) -> String {
        format!("{:08x}", crc32fast::hash(self.0.as_bytes()))
    }
}

impl Cache {
    /// A cache in `directory`, the engine's cache, if it has one.
    pub fn new(directory: Option<PathBuf>) -> Cache {
        Cache { directory }
    }

    /// The level remembered for `key`. An entry that cannot be read, is
    /// malformed or belongs to another key is absent.
    pub fn recall(&self, key: &Key) -> Option<Level> {
        let path = self.entry(key)?;
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                tracing::warn!(path = %path.display(), "cannot read the remembered level: {error}");
                return None;
            }
        };
        let name = text
            .strip_prefix(&key.0)?
            .strip_prefix(LEVEL_FIELD)?
            .strip_suffix('\n')?;
        Level::named(name)
    }

    /// Keeps `level` for `key`, replacing what was kept. A failure is
    /// logged: the game does not depend on it.
    pub fn remember(&self, key: &Key, level: Level) {
        let Some(path) = self.entry(key) else {
            return;
        };
        if let Err(error) =
            write_atomically(&path, &format!("{}{LEVEL_FIELD}{}\n", key.0, level.name()))
        {
            tracing::warn!(path = %path.display(), "cannot remember the level: {error}");
        }
    }

    /// Drops what is kept for `key`.
    pub fn forget(&self, key: &Key) {
        let Some(path) = self.entry(key) else {
            return;
        };
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(path = %path.display(), "cannot forget the remembered level: {error}");
            }
            _ => {}
        }
    }

    fn entry(&self, key: &Key) -> Option<PathBuf> {
        let directory = self.directory.as_ref()?;
        Some(directory.join(DIRECTORY).join(key.file_name()))
    }
}

/// Writes `contents` to `path` through a file beside it that is renamed, so
/// that a reader sees the old file or the new, never a part of one. The
/// games that write the same entry at once write the same contents.
fn write_atomically(path: &Path, contents: &str) -> io::Result<()> {
    let directory = path.parent().unwrap_or(path);
    fs::create_dir_all(directory)?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = directory.join(name);
    let written = fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(contents.as_bytes())
                .and_then(|()| file.sync_all())
        })
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn key(text: &str) -> Key {
        Key(text.to_owned())
    }

    fn cache(directory: &Path) -> Cache {
        Cache::new(Some(directory.to_path_buf()))
    }

    /// The path of the entry of `key`, which must have a directory.
    fn entry(cache: &Cache, key: &Key) -> anyhow::Result<PathBuf> {
        cache
            .entry(key)
            .ok_or_else(|| anyhow::anyhow!("no directory"))
    }

    #[test]
    fn a_level_comes_back_as_it_was_kept() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let cache = cache(directory.path());
        let key = key("renderer=a\nshaders=1\n");
        assert_eq!(cache.recall(&key), None);
        cache.remember(&key, Level::Fast);
        assert_eq!(cache.recall(&key), Some(Level::Fast));
        cache.remember(&key, Level::Lightest);
        assert_eq!(cache.recall(&key), Some(Level::Lightest));
        cache.forget(&key);
        assert_eq!(cache.recall(&key), None);
        Ok(())
    }

    #[test]
    fn no_temporary_file_is_left_behind() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        cache(directory.path()).remember(&key("a\n"), Level::Reference);
        let files = fs::read_dir(directory.path().join(DIRECTORY))?.count();
        assert_eq!(files, 1);
        Ok(())
    }

    #[test]
    fn an_entry_of_another_key_is_absent() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let cache = cache(directory.path());
        let (kept, asked) = (key("renderer=a\n"), key("renderer=b\n"));
        cache.remember(&kept, Level::Fast);
        // What a collision of the file names would leave.
        let (from, to) = (entry(&cache, &kept)?, entry(&cache, &asked)?);
        fs::copy(from, to)?;
        assert_eq!(cache.recall(&asked), None);
        assert_eq!(cache.recall(&kept), Some(Level::Fast));
        Ok(())
    }

    #[test]
    fn a_malformed_entry_is_absent() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let cache = cache(directory.path());
        let key = key("renderer=a\n");
        let path = entry(&cache, &key)?;
        fs::create_dir_all(directory.path().join(DIRECTORY))?;
        let malformed: [&[u8]; 8] = [
            b"",
            b"renderer=a\n",
            b"renderer=a\nlevel=\n",
            b"renderer=a\nlevel=best\n",
            b"renderer=a\nlevel=fast",
            b"renderer=a\nlevel=fast\nmore\n",
            b"renderer=a\nlevel=fast\n\0",
            b"\xff\xfe",
        ];
        for contents in malformed {
            fs::write(&path, contents)?;
            assert_eq!(cache.recall(&key), None, "{contents:?}");
        }
        Ok(())
    }

    #[test]
    fn without_a_directory_nothing_is_remembered() {
        let cache = Cache::new(None);
        let key = key("renderer=a\n");
        cache.remember(&key, Level::Fast);
        assert_eq!(cache.recall(&key), None);
        cache.forget(&key);
    }

    #[test]
    fn a_directory_that_is_absent_is_made_and_one_that_cannot_be_is_not_an_error()
    -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let key = key("renderer=a\n");
        let absent = cache(&directory.path().join("not").join("yet"));
        assert_eq!(absent.recall(&key), None);
        absent.remember(&key, Level::Reference);
        assert_eq!(absent.recall(&key), Some(Level::Reference));

        let file = directory.path().join("file");
        fs::write(&file, "")?;
        let blocked = cache(&file);
        blocked.remember(&key, Level::Fast);
        assert_eq!(blocked.recall(&key), None);
        blocked.forget(&key);
        Ok(())
    }
}
