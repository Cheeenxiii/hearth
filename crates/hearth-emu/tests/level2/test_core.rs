//! The level 2 test core (`test_core.c`) and how games are launched with it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use anyhow::{Context, ensure};

use crate::support::harness::{Game, Launch, Session};

/// Contents the test core accepts.
pub const CONTENT: &[u8] = b"HEARTH-TEST content";

/// Contents the test core takes for a taller picture.
pub const TALL_CONTENT: &[u8] = b"HEARTH-TEST content TALL";

/// Contents with which the test core doubles its pixels in both directions
/// after two seconds, and turns the top-right quadrant blue.
pub const DOUBLED_CONTENT: &[u8] = b"HEARTH-TEST content DOUBLED";

/// Contents of a game whose first 55 frames are white.
pub const BLANK_CONTENT: &[u8] = b"HEARTH-TEST content BLANK";

/// Contents of a game that turns the console off at frame [`OFF_FRAME`].
pub const OFF_CONTENT: &[u8] = b"HEARTH-TEST content OFF";
pub const OFF_FRAME: u32 = 150;

/// Contents the test core draws with the GPU, the second for a taller picture.
pub const GPU_CONTENT: &[u8] = b"HEARTH-TEST content GPU";
pub const TALL_GPU_CONTENT: &[u8] = b"HEARTH-TEST content TALL GPU";

/// Contents of a game drawn with the GPU whose frame [`OFF_FRAME`] is larger
/// than the core said it can be.
pub const LARGE_GPU_CONTENT: &[u8] = b"HEARTH-TEST content LARGE GPU";

/// Contents of a game drawn with the GPU that no machine draws in time from the
/// second scale on.
pub const HEAVY_GPU_CONTENT: &[u8] = b"HEARTH-TEST content HEAVY GPU";

/// Contents the test core stops for ever with, at its frame 60.
pub const HANGING_CONTENT: &[u8] = b"HEARTH-TEST content HANG";

/// The list of a game of three discs, the last of which cannot be read.
pub const DISCS_CONTENT: &[u8] = b"HEARTH-TEST 1\nHEARTH-TEST 2\nHEARTH-TEST DISCS";

/// Launches games with the test core, by default as a game of the Game Boy
/// Advance.
pub trait TestGames {
    fn launch(&self) -> anyhow::Result<Game>;
    /// Starts the game host as a game of `system`, with `content` and
    /// `options`.
    fn launch_as(&self, system: &str, content: &[u8], options: &[&str]) -> anyhow::Result<Game>;
    /// Starts the game host with `content` as the game.
    fn launch_with(&self, content: &[u8]) -> anyhow::Result<Game>;
    /// Starts the game host with the list `content` as the game.
    fn launch_list(&self, content: &[u8]) -> anyhow::Result<Game>;
    /// Starts the game host with `options` on its command line, as the
    /// manifest's placeholders would give them.
    fn launch_with_options(&self, options: &[&str]) -> anyhow::Result<Game>;
    /// Starts the game host as a game of `system` whose unit has `cache` for
    /// its `CACHE_DIRECTORY`.
    fn launch_cached(&self, system: &str, options: &[&str], cache: &Path) -> anyhow::Result<Game>;
    /// The same with `content` as a game drawn at one of three levels, on a GPU of
    /// `gpu_power`.
    fn launch_at_a_level(
        &self,
        content: &[u8],
        gpu_power: &str,
        cache: &Path,
    ) -> anyhow::Result<Game>;
}

impl TestGames for Session {
    fn launch(&self) -> anyhow::Result<Game> {
        self.launch_with(CONTENT)
    }

    fn launch_with(&self, content: &[u8]) -> anyhow::Result<Game> {
        self.launch_as("gba", content, &[])
    }

    fn launch_list(&self, content: &[u8]) -> anyhow::Result<Game> {
        self.start_game(&Launch {
            core: test_core()?,
            system: "gba",
            file_name: "game.m3u",
            content,
            options: &[],
            cache: None,
        })
    }

    fn launch_with_options(&self, options: &[&str]) -> anyhow::Result<Game> {
        self.launch_as("gba", CONTENT, options)
    }

    fn launch_as(&self, system: &str, content: &[u8], options: &[&str]) -> anyhow::Result<Game> {
        launch(self, system, content, options, None)
    }

    fn launch_cached(&self, system: &str, options: &[&str], cache: &Path) -> anyhow::Result<Game> {
        launch(self, system, CONTENT, options, Some(cache))
    }

    fn launch_at_a_level(
        &self,
        content: &[u8],
        gpu_power: &str,
        cache: &Path,
    ) -> anyhow::Result<Game> {
        let options = [
            ["--gpu-power", gpu_power],
            ["--console-size", "240x160"],
            ["--pixel-power", "100"],
            ["--level", "1:hearth_test_scale=1"],
            ["--level", "2:hearth_test_scale=2"],
            ["--level", "3:hearth_test_scale=3"],
        ];
        launch(self, "gba", content, options.as_flattened(), Some(cache))
    }
}

fn launch(
    session: &Session,
    system: &str,
    content: &[u8],
    options: &[&str],
    cache: Option<&Path>,
) -> anyhow::Result<Game> {
    session.start_game(&Launch {
        core: test_core()?,
        system,
        file_name: "game.test",
        content,
        options,
        cache,
    })
}

/// The test core, built once per test run.
fn test_core() -> anyhow::Result<&'static Path> {
    static CORE: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    CORE.get_or_init(|| build_test_core().map_err(|e| format!("{e:#}")))
        .as_deref()
        .map_err(|e| anyhow::anyhow!("cannot build the test core: {e}"))
}

fn build_test_core() -> anyhow::Result<PathBuf> {
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/level2/test_core.c");
    let output = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hearth_test_core.so");
    let compiler = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
    let status = Command::new(compiler)
        .args([
            "-std=c11",
            "-D_DEFAULT_SOURCE",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-O2",
        ])
        .args(["-shared", "-fPIC", "-o"])
        .arg(&output)
        .arg(source)
        .arg("-lm")
        .status()
        .context("cannot run the C compiler")?;
    ensure!(status.success(), "the C compiler failed: {status}");
    Ok(output)
}
