//! Files in the engine's cache, which it may lose at any time.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

/// Writes `contents` to the file `name` of `directory`, which is made if it is absent, through
/// a file beside it that is renamed, so that a reader sees the old file or the new, never a
/// part of one. The new one is on the disk when this returns, unless the directory is new.
pub fn write_atomically(directory: &Path, name: &str, contents: &str) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let temporary = directory.join(format!("{name}.{}.tmp", std::process::id()));
    let written = fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(contents.as_bytes())
                .and_then(|()| file.sync_all())
        })
        .and_then(|()| fs::rename(&temporary, directory.join(name)))
        .and_then(|()| fs::File::open(directory)?.sync_all());
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}
