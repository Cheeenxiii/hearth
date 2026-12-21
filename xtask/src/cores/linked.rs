//! The libraries a built core links against.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use goblin::elf::Elf;

/// The system runtime libraries a core may link against: the C and C++
/// runtimes and the dynamic loader, which every system the image runs on
/// provides. A core that needs any other library carries its licence
/// ([ADR 0022](../../../docs/adr/0022-libretro-cores.md)).
const ALLOWED: &[&str] = &[
    "ld-linux-aarch64.so.1",
    "ld-linux-x86-64.so.2",
    "libc.so.6",
    "libdl.so.2",
    "libgcc_s.so.1",
    "libm.so.6",
    "libpthread.so.0",
    "librt.so.1",
    "libstdc++.so.6",
];

/// Fails unless every library `library` links against is in [`ALLOWED`].
pub fn check(library: &Path) -> Result<()> {
    let bytes =
        std::fs::read(library).with_context(|| format!("failed to read {}", library.display()))?;
    let needed = needed(&bytes).with_context(|| library.display().to_string())?;
    let refused = refused(&needed);
    ensure!(
        refused.is_empty(),
        "{} links against {}, which ADR 0022 does not allow: switch these libraries off in the \
         build",
        library.display(),
        refused.join(", ")
    );
    Ok(())
}

fn refused(needed: &[String]) -> Vec<&str> {
    needed
        .iter()
        .map(String::as_str)
        .filter(|name| !ALLOWED.contains(name))
        .collect()
}

/// The `DT_NEEDED` entries of an ELF file.
fn needed(bytes: &[u8]) -> Result<Vec<String>> {
    let elf = Elf::parse(bytes).context("not a valid ELF file")?;
    Ok(elf
        .libraries
        .iter()
        .map(|name| (*name).to_owned())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_needed_libraries_of_an_executable_are_read() -> Result<()> {
        let bytes = std::fs::read(std::env::current_exe()?)?;
        assert!(needed(&bytes)?.iter().any(|name| name == "libc.so.6"));
        Ok(())
    }

    #[test]
    fn a_file_that_is_not_elf_is_refused() {
        assert!(needed(b"#!/bin/sh\n").is_err());
    }

    #[test]
    fn only_libraries_outside_the_allowlist_are_refused() {
        let needed =
            ["libz.so.1", "libc.so.6", "libpng16.so.16", "libstdc++.so.6"].map(str::to_owned);
        assert_eq!(refused(&needed), ["libz.so.1", "libpng16.so.16"]);
    }
}
