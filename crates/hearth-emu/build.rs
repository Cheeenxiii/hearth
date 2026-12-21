//! Digests the shaders, as `HEARTH_SHADERS_DIGEST`: a changed shader changes
//! what a level of the original screen costs (ADR 0024).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const SHADERS: &str = "shaders";

fn main() -> io::Result<()> {
    let mut files = Vec::new();
    collect(Path::new(SHADERS), &mut files)?;
    files.sort();
    let mut digest = crc32fast::Hasher::new();
    for file in &files {
        digest.update(file.to_string_lossy().as_bytes());
        digest.update(&fs::read(file)?);
    }
    println!("cargo:rerun-if-changed={SHADERS}");
    println!(
        "cargo:rustc-env=HEARTH_SHADERS_DIGEST={:08x}",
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
