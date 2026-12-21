//! Digests what the cost of a level of the original screen depends on, as
//! `HEARTH_ORIGINAL_SCREEN_DIGEST`: the shaders, and the Rust that sets the
//! passes and their scale factors (ADR 0024).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SOURCES: [&str; 2] = ["shaders", "src/video/original"];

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

fn collect(directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}
