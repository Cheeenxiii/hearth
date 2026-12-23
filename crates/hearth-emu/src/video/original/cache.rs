//! What the game host remembers between runs: the level a television was
//! settled at (ADR 0024).
#![allow(unsafe_code)]

use std::fs;
use std::io::{self, Write as _};
use std::path::PathBuf;
use std::time::Duration;

use glow::HasContext as _;

use crate::libretro::FrameFormat;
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

/// What the choice of a television's level depends on, as text. The size of the
/// game's picture weighs only on the first pass, the cheapest, and is left out:
/// a game changes it in play.
#[derive(Debug, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// The key of a measurement made on the current context.
    pub fn new(
        gl: &glow::Context,
        format: FrameFormat,
        inputs: &Inputs,
        frame_period: Duration,
    ) -> Key {
        let (renderer, version) = gpu_strings(gl);
        Key::from_parts(&renderer, &version, format, inputs, frame_period)
    }

    fn from_parts(
        renderer: &str,
        version: &str,
        format: FrameFormat,
        inputs: &Inputs,
        frame_period: Duration,
    ) -> Key {
        Key(format!(
            "renderer={renderer}\nversion={version}\nformat={format:?}\n\
             kind={:?}\nlines={}\npicture={}x{}\npanel={:?}\nsubpixel={}\n\
             frame_period_ns={}\nsources={}\n",
            inputs.kind,
            inputs.lines,
            inputs.picture.0,
            inputs.picture.1,
            inputs.screen.panel,
            inputs.screen.subpixel.name(),
            frame_period.as_nanos(),
            env!("HEARTH_ORIGINAL_SCREEN_DIGEST"),
        ))
    }

    /// The name of the file that holds the entry.
    fn file_name(&self) -> String {
        format!("{:08x}", crc32fast::hash(self.0.as_bytes()))
    }
}

/// What the current context reports of the GPU and its driver.
fn gpu_strings(gl: &glow::Context) -> (String, String) {
    // SAFETY: the context is current on this thread.
    unsafe {
        (
            gl.get_parameter_string(glow::RENDERER),
            gl.get_parameter_string(glow::VERSION),
        )
    }
}

/// Where the entry of a key is kept.
struct Entry {
    directory: PathBuf,
    name: String,
}

impl Entry {
    fn path(&self) -> PathBuf {
        self.directory.join(&self.name)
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
        let path = self.entry(key)?.path();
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
        let Some(entry) = self.entry(key) else {
            return;
        };
        let contents = format!("{}{LEVEL_FIELD}{}\n", key.0, level.name());
        if let Err(error) = write_atomically(&entry, &contents) {
            tracing::warn!(path = %entry.path().display(), "cannot remember the level: {error}");
        }
    }

    /// Drops what is kept for `key`.
    pub fn forget(&self, key: &Key) {
        let Some(entry) = self.entry(key) else {
            return;
        };
        let path = entry.path();
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(path = %path.display(), "cannot forget the remembered level: {error}");
            }
            _ => {}
        }
    }

    fn entry(&self, key: &Key) -> Option<Entry> {
        let directory = self.directory.as_ref()?;
        Some(Entry {
            directory: directory.join(DIRECTORY),
            name: key.file_name(),
        })
    }
}

/// Writes `contents` to `entry` through a file beside it that is renamed, so
/// that a reader sees the old file or the new, never a part of one.
fn write_atomically(entry: &Entry, contents: &str) -> io::Result<()> {
    fs::create_dir_all(&entry.directory)?;
    let temporary = entry
        .directory
        .join(format!("{}.{}.tmp", entry.name, std::process::id()));
    let written = fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(contents.as_bytes())
                .and_then(|()| file.sync_all())
        })
        .and_then(|()| fs::rename(&temporary, entry.path()));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::libretro::PixelFormat;
    use crate::video::rendering::{Handheld, Kind};
    use crate::video::screen::{Panel, Screen, Subpixel};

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
            .map(|entry| entry.path())
            .ok_or_else(|| anyhow::anyhow!("no directory"))
    }

    #[test]
    fn a_level_comes_back_as_it_was_kept() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let cache = cache(directory.path());
        let key = key("renderer=a\nsources=1\n");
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

    /// The parts of a key, each of which the cost of a level depends on.
    #[derive(Clone, Copy)]
    struct Parts {
        renderer: &'static str,
        version: &'static str,
        format: FrameFormat,
        kind: Option<Kind>,
        frame: (u32, u32),
        picture: (u32, u32),
        panel: Panel,
        subpixel: Subpixel,
        frame_period: Duration,
    }

    impl Parts {
        const BASE: Parts = Parts {
            renderer: "llvmpipe",
            version: "OpenGL ES 3.2",
            format: FrameFormat::Memory(PixelFormat::Xrgb8888),
            kind: Some(Kind::Television {
                phase_per_scanline: 0.0,
            }),
            frame: (256, 240),
            picture: (1280, 720),
            panel: Panel::External,
            subpixel: Subpixel::Unknown,
            frame_period: Duration::from_micros(16_667),
        };

        fn key(self) -> Key {
            let screen = Screen {
                panel: self.panel,
                subpixel: self.subpixel,
            };
            let inputs = Inputs::new(self.kind, self.frame, self.picture, screen);
            Key::from_parts(
                self.renderer,
                self.version,
                self.format,
                &inputs,
                self.frame_period,
            )
        }
    }

    #[test]
    fn equal_parts_make_equal_keys() {
        assert_eq!(Parts::BASE.key(), Parts::BASE.key());
    }

    #[test]
    fn each_part_changes_the_key() {
        let base = Parts::BASE;
        let changed = [
            Parts {
                renderer: "other",
                ..base
            },
            Parts {
                version: "OpenGL ES 3.0",
                ..base
            },
            Parts {
                format: FrameFormat::Memory(PixelFormat::Rgb565),
                ..base
            },
            Parts {
                kind: Some(Kind::HandheldLcd(Handheld::GameBoyAdvance)),
                ..base
            },
            Parts {
                kind: Some(Kind::Television {
                    phase_per_scanline: 0.25,
                }),
                ..base
            },
            Parts {
                frame: (256, 224),
                ..base
            },
            Parts {
                picture: (1920, 1080),
                ..base
            },
            Parts {
                panel: Panel::BuiltIn,
                ..base
            },
            Parts {
                subpixel: Subpixel::HorizontalRgb,
                ..base
            },
            Parts {
                frame_period: Duration::from_millis(20),
                ..base
            },
        ];
        for (index, parts) in changed.into_iter().enumerate() {
            assert_ne!(parts.key(), base.key(), "variant {index}");
        }
    }
}
