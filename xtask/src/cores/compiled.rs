//! The source files a core's library is compiled from, by the dependency files
//! (`-MMD`) that the compiler leaves beside the objects.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use crate::licenses::files::files_under;

/// Every file under `source` that its objects are compiled from, headers
/// included, sorted and relative to `source`. Fails when an object has no
/// dependency file: what it contains would go unnoticed.
pub fn sources(source: &Path) -> Result<Vec<PathBuf>> {
    let root = source
        .canonicalize()
        .with_context(|| format!("failed to resolve {}", source.display()))?;
    let objects: Vec<_> = files_under(&root)?
        .into_iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "o"))
        .filter(|path| !is_compiler_test(path))
        .collect();
    ensure!(!objects.is_empty(), "the build left no object");
    let mut sources = BTreeSet::new();
    for object in objects {
        let object = root.join(object);
        let dependencies = dependency_file(&object).with_context(|| {
            format!(
                "{} has no dependency file: the recipe must compile with -MMD",
                object.display()
            )
        })?;
        let text = fs::read_to_string(&dependencies)
            .with_context(|| format!("failed to read {}", dependencies.display()))?;
        let names = prerequisites(&text);
        ensure!(
            !names.is_empty(),
            "{} names no file",
            dependencies.display()
        );
        for name in names {
            let path = resolve(&name, &dependencies, &root)
                .with_context(|| dependencies.display().to_string())?;
            // The rest is the system's: the headers of the C library and of the compiler.
            if let Ok(path) = path.strip_prefix(&root) {
                sources.insert(path.to_owned());
            }
        }
    }
    Ok(sources.into_iter().collect())
}

/// Whether an object is of the program with which CMake tests the compiler's
/// link-time optimisation, which is no part of the library.
fn is_compiler_test(object: &Path) -> bool {
    object.components().any(|component| {
        component
            .as_os_str()
            .as_encoded_bytes()
            .starts_with(b"_CMakeLTOTest-")
    })
}

/// The dependency file of `a.o`: `a.d`, or `a.o.d` as CMake names it.
fn dependency_file(object: &Path) -> Option<PathBuf> {
    [object.with_extension("d"), object.with_extension("o.d")]
        .into_iter()
        .find(|path| path.is_file())
}

/// The prerequisites of the first rule of a dependency file. The rules that
/// follow, if any, are the empty ones that `-MP` adds for the headers.
fn prerequisites(text: &str) -> Vec<String> {
    let text = text.replace("\\\n", " ");
    let rule = text.lines().next().unwrap_or_default();
    let Some((_, names)) = rule.split_once(": ") else {
        return Vec::new();
    };
    names
        .replace("\\ ", "\0")
        .split_whitespace()
        .map(|name| name.replace('\0', " ").replace("$$", "$"))
        .collect()
}

/// The file that `name` stands for. The compiler gives relative names from the
/// directory it ran in, which the dependency file does not say: the name is tried
/// from each parent of that file, and must lead to one file only.
fn resolve(name: &str, dependencies: &Path, root: &Path) -> Result<PathBuf> {
    let found: BTreeSet<_> = dependencies
        .ancestors()
        .skip(1)
        .take_while(|directory| directory.starts_with(root))
        .filter_map(|directory| directory.join(name).canonicalize().ok())
        .collect();
    let mut found = found.into_iter();
    match (found.next(), found.next()) {
        (Some(path), None) => Ok(path),
        (None, _) => bail!("{name} is missing"),
        (Some(one), Some(other)) => bail!("{name} may be {} or {}", one.display(), other.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[(&str, &str)]) -> Result<tempfile::TempDir> {
        let root = tempfile::tempdir()?;
        for (name, text) in files {
            let path = root.path().join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, text)?;
        }
        Ok(root)
    }

    #[test]
    fn the_sources_are_those_of_every_object() -> Result<()> {
        let root = tree(&[
            ("core/a.c", ""),
            ("core/a b.h", ""),
            ("core/unused.c", ""),
            ("port/main.c", ""),
            ("port/obj/main.o", ""),
            // Compiled from `port`, with the C library's headers.
            (
                "port/obj/main.d",
                "obj/main.o: main.c \\\n ../core/a\\ b.h /dev/null\n\nmain.h:\n",
            ),
            ("build/CMakeFiles/_CMakeLTOTest-C/bin/main.c.o", ""),
            ("build/CMakeFiles/core.dir/a.c.o", ""),
            ("build/CMakeFiles/core.dir/a.c.o.d", "a.c.o: ../core/a.c\n"),
        ])?;
        assert_eq!(
            sources(root.path())?,
            ["core/a b.h", "core/a.c", "port/main.c"].map(PathBuf::from)
        );
        Ok(())
    }

    #[test]
    fn an_object_of_unknown_sources_is_refused() -> Result<()> {
        let error = |files| -> Result<String> {
            Ok(sources(tree(files)?.path())
                .err()
                .map_or_else(|| "accepted".to_owned(), |error| format!("{error:#}")))
        };
        assert!(error(&[("a.c", "")])?.contains("no object"));
        assert!(error(&[("a.o", "")])?.contains("-MMD"));
        assert!(error(&[("a.o", ""), ("a.d", "a.o: a.c\n")])?.contains("a.c is missing"));
        assert!(error(&[("a.o", ""), ("a.d", "")])?.contains("names no file"));
        assert!(
            error(&[
                ("a.c", ""),
                ("b/a.c", ""),
                ("b/a.o", ""),
                ("b/a.d", "a.o: a.c\n")
            ])?
            .contains("a.c may be")
        );
        Ok(())
    }
}
