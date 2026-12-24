//! The source files U-Boot is compiled from, by the files (`.<target>.cmd`) in which its
//! build system, Kbuild, records how it made each target.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use super::files::files_under;

/// The programs that the build itself runs.
const BUILD_PROGRAMS: [&str; 2] = ["scripts", "tools"];

/// Every file under `source` that the objects of U-Boot, and the device trees whose name
/// starts with `trees`, are made from, sorted and relative to `source`.
pub fn sources(source: &Path, trees: &str) -> Result<Vec<PathBuf>> {
    let mut objects = 0;
    let mut device_trees = 0;
    let mut sources = BTreeSet::new();
    for record in files_under(source)? {
        let Some(target) = record
            .file_name()
            .and_then(|name| name.to_str()?.strip_prefix('.')?.strip_suffix(".cmd"))
        else {
            continue;
        };
        if target.ends_with(".o") && !BUILD_PROGRAMS.iter().any(|dir| record.starts_with(dir)) {
            objects += 1;
        } else if target.ends_with(".dtb") && target.starts_with(trees) {
            device_trees += 1;
        } else {
            continue;
        }
        let path = source.join(&record);
        let text = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        // An absolute name is a header of the compiler. An object linked from others has no
        // source, and theirs are recorded with them.
        sources.extend(prerequisites(&text).filter(|name| name.is_relative()));
    }
    ensure!(objects > 0, "the build left no record of an object");
    ensure!(device_trees > 0, "the build left no device tree {trees}*");
    Ok(sources.into_iter().collect())
}

/// What the variables `source_<target>` and `deps_<target>` of a record name, but for the
/// options of the configuration, which are in `$(wildcard …)`.
fn prerequisites(record: &str) -> impl Iterator<Item = PathBuf> {
    record
        .replace("\\\n", " ")
        .lines()
        .filter(|line| line.starts_with("source_") || line.starts_with("deps_"))
        .filter_map(|line| line.split_once(" := "))
        .flat_map(|(_, names)| names.split_whitespace())
        .filter(|name| !name.starts_with("$(") && !name.ends_with(')'))
        .map(PathBuf::from)
        .collect::<Vec<_>>()
        .into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: &str = "cmd_lib/a.o := gcc -c -o lib/a.o lib/a.c

source_lib/a.o := lib/a.c

deps_lib/a.o := \\
    $(wildcard include/config/fit.h) \\
  include/a.h \\
  /usr/lib/gcc/include/stdarg.h \\

lib/a.o: $(deps_lib/a.o)
";

    fn tree(files: &[(&str, &str)]) -> Result<tempfile::TempDir> {
        let root = tempfile::tempdir()?;
        for (name, text) in files {
            let path = root.path().join(name);
            fs::create_dir_all(path.parent().context("no parent")?)?;
            fs::write(path, text)?;
        }
        Ok(root)
    }

    #[test]
    fn the_sources_are_those_of_the_objects_and_of_the_device_trees() -> Result<()> {
        let board = "source_dts/board-1.dtb := dts/board-1.dts\n\ndeps_dts/board-1.dtb := \\\n  dts/chip.dtsi \\\n";
        let root = tree(&[
            ("lib/.a.o.cmd", RECORD),
            ("lib/.built-in.o.cmd", "cmd_lib/built-in.o := ar lib/a.o\n"),
            ("dts/.board-1.dtb.cmd", board),
            (
                "dts/.other.dtb.cmd",
                "source_dts/other.dtb := dts/other.dts\n",
            ),
            ("tools/.b.o.cmd", "source_tools/b.o := tools/b.c\n"),
        ])?;
        assert_eq!(
            sources(root.path(), "board-")?,
            ["dts/board-1.dts", "dts/chip.dtsi", "include/a.h", "lib/a.c"].map(PathBuf::from)
        );
        assert!(sources(root.path(), "missing-").is_err());
        Ok(())
    }
}
