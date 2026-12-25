//! The libraries a built core links against.

use std::path::Path;

use anyhow::{Context, Result, ensure};
use goblin::elf::Elf;

/// The system runtime libraries a core may link against: the C and C++
/// runtimes and the dynamic loader, which every system the image runs on
/// provides, and those of OpenGL ES and EGL, which the game host itself draws
/// with. A core that needs any other library carries its licence
/// ([ADR 0022](../../../docs/adr/0022-libretro-cores.md)).
const ALLOWED: &[&str] = &[
    "ld-linux-aarch64.so.1",
    "ld-linux-x86-64.so.2",
    "libEGL.so.1",
    "libGLESv2.so.2",
    "libatomic.so.1",
    "libc.so.6",
    "libdl.so.2",
    "libgcc_s.so.1",
    "libm.so.6",
    "libmvec.so.1",
    "libpthread.so.0",
    "librt.so.1",
    "libstdc++.so.6",
];

/// Fails unless every library `library` links against is in [`ALLOWED`] or in `links`,
/// those its recipe names.
///
/// The check covers dynamic dependencies only (`DT_NEEDED`): a library linked
/// statically is part of the core's own code and is covered by its recipe's
/// licence, and one opened with `dlopen` at run time is not seen.
pub fn check(library: &Path, links: &[String]) -> Result<()> {
    let bytes =
        std::fs::read(library).with_context(|| format!("failed to read {}", library.display()))?;
    let needed = needed(&bytes).with_context(|| library.display().to_string())?;
    let refused = refused(&needed, links);
    ensure!(
        refused.is_empty(),
        "{} links against {}, which ADR 0022 does not allow: switch these libraries off in the \
         build, or name them in `links` if it is one of `libraries/`",
        library.display(),
        refused.join(", ")
    );
    Ok(())
}

fn refused<'a>(needed: &'a [String], links: &[String]) -> Vec<&'a str> {
    needed
        .iter()
        .map(String::as_str)
        .filter(|name| !ALLOWED.contains(name) && !links.iter().any(|link| link == name))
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
    use std::path::PathBuf;
    use std::process::Command;

    use anyhow::ensure;

    use super::*;

    #[test]
    fn the_needed_libraries_of_an_executable_are_read() -> Result<()> {
        let bytes = std::fs::read(std::env::current_exe()?)?;
        assert!(needed(&bytes)?.iter().any(|name| name == "libc.so.6"));
        Ok(())
    }

    /// Builds with the C compiler a shared library named `soname` and a second
    /// one, `core.so`, that links against it.
    fn core_linking_against(directory: &Path, soname: &str) -> Result<PathBuf> {
        let cc = |args: &[&str]| -> Result<()> {
            let status = Command::new("cc")
                .args(args)
                .current_dir(directory)
                .status()?;
            ensure!(status.success(), "cc {args:?} failed with {status}");
            Ok(())
        };
        std::fs::write(
            directory.join("dependency.c"),
            "int dependency(void) { return 1; }\n",
        )?;
        std::fs::write(
            directory.join("core.c"),
            "int dependency(void);\nint core(void) { return dependency(); }\n",
        )?;
        let soname_flag = format!("-Wl,-soname,{soname}");
        cc(&[
            "-shared",
            "-fPIC",
            &soname_flag,
            "dependency.c",
            "-o",
            soname,
        ])?;
        cc(&[
            "-shared",
            "-fPIC",
            "core.c",
            "-L.",
            &format!("-l:{soname}"),
            "-o",
            "core.so",
        ])?;
        Ok(directory.join("core.so"))
    }

    #[test]
    fn a_library_linked_against_is_refused_by_name_unless_the_recipe_has_it() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let core = core_linking_against(directory.path(), "libunlisted.so.7")?;
        let error = check(&core, &[]).err().map(|error| format!("{error:#}"));
        assert!(
            error.is_some_and(|error| error.contains("libunlisted.so.7")),
            "the library is not named"
        );
        check(&core, &["libunlisted.so.7".to_owned()])
    }

    #[test]
    fn a_core_linking_only_listed_libraries_is_accepted() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let core = core_linking_against(directory.path(), "libm.so.6")?;
        check(&core, &[])
    }

    #[test]
    fn a_file_that_is_not_elf_is_refused() {
        assert!(needed(b"#!/bin/sh\n").is_err());
    }

    #[test]
    fn only_libraries_outside_the_allowlist_are_refused() {
        let needed =
            ["libz.so.1", "libc.so.6", "libpng16.so.16", "libstdc++.so.6"].map(str::to_owned);
        assert_eq!(refused(&needed, &[]), ["libz.so.1", "libpng16.so.16"]);
    }
}
