//! Digests what the choice of a level of the original screen depends on, as
//! `HEARTH_ORIGINAL_SCREEN_DIGEST`: the shaders, and the Rust that sets the
//! passes, their scale factors and the rule that chooses (ADR 0024).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Files, and directories with all they hold.
const SOURCES: [&str; 5] = [
    "shaders",
    "src/video/original",
    "src/video/pass.rs",
    "src/video/renderer.rs",
    "src/video/rendering.rs",
];

fn main() -> io::Result<()> {
    let mut files = Vec::new();
    for source in SOURCES {
        collect(Path::new(source), &mut files)?;
        println!("cargo:rerun-if-changed={source}");
    }
    files.sort();
    let mut digest = crc32fast::Hasher::new();
    for file in &files {
        digest.update(file.to_string_lossy().as_bytes());
        digest.update(&fs::read(file)?);
    }
    println!(
        "cargo:rustc-env=HEARTH_ORIGINAL_SCREEN_DIGEST={:08x}",
        digest.finalize()
    );
    Ok(())
}

fn collect(source: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    if source.is_dir() {
        for entry in fs::read_dir(source)? {
            collect(&entry?.path(), files)?;
        }
    } else {
        files.push(source.to_path_buf());
    }
    Ok(())
}
