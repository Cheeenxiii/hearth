//! `cargo xtask cores build` and `cargo xtask libraries build`: fetch each component at its
//! commit, apply its patches, build it and install it as the image does. One already built
//! from the same inputs is only installed.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

use super::{Component, Core, DATA_DIR, LIBRARY_DIR, MULTITAPS_DIR, Recipe, compiled, linked};
use crate::licenses::files::copy;
use crate::licenses::notice;
use crate::{recreate_dir, repo_root, run_command};

#[derive(clap::Args)]
pub struct Args {
    /// Directory the cores are installed under, laid out like the image:
    /// `usr/lib/libretro`, `usr/share/licenses`, `usr/share/hearth/engines`,
    /// `usr/share/hearth/cores` and `usr/share/hearth/multitaps`.
    #[arg(long, value_name = "DIR")]
    destdir: PathBuf,
    /// What the cores are built with, such as the system's name and version. A
    /// core built with anything else is built again.
    #[arg(long, value_name = "TEXT")]
    toolchain: String,
    /// Directory the cores are built in, under `sources`, and kept in, under
    /// `built` [default: target/cores-build].
    #[arg(long, value_name = "DIR")]
    build_dir: Option<PathBuf>,
    /// The cores to build [default: all].
    cores: Vec<String>,
}

pub fn run(args: &Args, cores: &[Core]) -> Result<()> {
    for core in select(cores, &args.cores, |core| &core.component.name)? {
        let built = make(&core.component, &args.toolchain, args.build_dir.as_deref())?;
        install(core, &built, &args.destdir)?;
    }
    Ok(())
}

/// Builds `component` unless it already is, and returns the directory it is kept in.
pub(super) fn make(
    component: &Component,
    toolchain: &str,
    build_dir: Option<&Path>,
) -> Result<PathBuf> {
    let build_dir =
        build_dir.map_or_else(|| repo_root().join("target/cores-build"), Path::to_path_buf);
    let built = build_dir.join("built").join(&component.name);
    let inputs = inputs(toolchain, &component.recipe_text, &component.patches)?;
    if is_built(&built, &inputs) {
        println!("== {}, already built", component.name);
        return Ok(built);
    }
    println!("== {}", component.name);
    let jobs = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let source = build_dir.join("sources").join(&component.name);
    fetch(&component.recipe, &source, "https")?;
    apply(&component.patches, &source)?;
    build(&component.recipe, &source, jobs)?;
    check_files(&component.recipe, &source)?;
    keep(&component.recipe, &source, &built, &inputs)?;
    fs::remove_dir_all(&source)
        .with_context(|| format!("failed to remove {}", source.display()))?;
    Ok(built)
}

/// Everything a built core depends on: what builds it and how, its recipe and
/// its patches.
fn inputs(toolchain: &str, recipe: &str, patches: &[PathBuf]) -> Result<Vec<u8>> {
    let mut inputs = vec![
        toolchain.as_bytes().to_owned(),
        include_bytes!("build.rs").to_vec(),
        include_bytes!("compiled.rs").to_vec(),
        include_bytes!("../licenses/files.rs").to_vec(),
        include_bytes!("../licenses/notice.rs").to_vec(),
        recipe.as_bytes().to_owned(),
    ];
    for patch in patches {
        inputs
            .push(fs::read(patch).with_context(|| format!("failed to read {}", patch.display()))?);
    }
    Ok(inputs.join(&b'\n'))
}

/// The file of a kept core that holds its [`inputs`].
const INPUTS: &str = "inputs";

fn is_built(built: &Path, inputs: &[u8]) -> bool {
    fs::read(built.join(INPUTS)).is_ok_and(|kept| kept == inputs)
}

/// Copies what [`install`] takes from `source` to `built`, with the notices of the
/// files the library is compiled from. The inputs are written last, so that an
/// interrupted copy is not taken for a built core.
fn keep(recipe: &Recipe, source: &Path, built: &Path, inputs: &[u8]) -> Result<()> {
    recreate_dir(built)?;
    let library = source.join(&recipe.output);
    ensure!(
        library.is_file(),
        "the build succeeded but {} is missing",
        library.display()
    );
    copy(&library, &built.join(LIBRARY), 0o755)?;
    for file in &recipe.license_files {
        copy(&source.join(file), &built.join(LICENSES).join(file), 0o644)?;
    }
    for (from, to) in &recipe.data {
        copy(&source.join(from), &built.join(DATA).join(to), 0o644)?;
    }
    let notices = notice::collect(source, &compiled::sources(source)?)?;
    let path = built.join(LICENSES).join(NOTICES);
    fs::write(&path, notices).with_context(|| format!("failed to write {}", path.display()))?;
    let path = built.join(INPUTS);
    fs::write(&path, inputs).with_context(|| format!("failed to write {}", path.display()))
}

/// The library of a kept core.
const LIBRARY: &str = "core.so";

/// The directory of a kept core's licence files.
const LICENSES: &str = "licenses";

/// The directory of a kept core's data.
const DATA: &str = "data";

/// The file of [`LICENSES`] with the notices found in the core's sources.
const NOTICES: &str = "NOTICES";

/// The items named, or all of them when none is.
pub(super) fn select<'a, T>(
    items: &'a [T],
    names: &[String],
    name_of: impl Fn(&T) -> &str,
) -> Result<Vec<&'a T>> {
    if names.is_empty() {
        return Ok(items.iter().collect());
    }
    names
        .iter()
        .map(|name| {
            items
                .iter()
                .find(|item| name_of(item) == name)
                .with_context(|| {
                    let known: Vec<_> = items.iter().map(&name_of).collect();
                    format!("nothing is named {name}; there are {}", known.join(", "))
                })
        })
        .collect()
}

/// Fetches the recipe's commit into an empty `source`, and the commits its
/// submodules are at if the recipe asks for them, and nothing else. Git uses
/// no other transport than `transport`, wherever a submodule points to.
fn fetch(recipe: &Recipe, source: &Path, transport: &str) -> Result<()> {
    recreate_dir(source)?;
    let git = |args: &[&str]| {
        run_command(
            Command::new("git")
                .arg("-C")
                .arg(source)
                .args(["-c", "protocol.allow=never", "-c"])
                .arg(format!("protocol.{transport}.allow=always"))
                .args(args),
        )
    };
    git(&["init", "--quiet"])?;
    git(&["remote", "add", "origin", &recipe.source])?;
    git(&["fetch", "--quiet", "--depth", "1", "origin", &recipe.commit])
        .with_context(|| format!("failed to fetch {} from {}", recipe.commit, recipe.source))?;
    git(&["checkout", "--quiet", "--detach", &recipe.commit])?;
    if recipe.submodules {
        git(&[
            "submodule",
            "--quiet",
            "update",
            "--init",
            "--recursive",
            "--depth",
            "1",
        ])
        .with_context(|| format!("failed to fetch the submodules of {}", recipe.commit))?;
    }
    Ok(())
}

/// Applies `patches` in order to the fetched source.
fn apply(patches: &[PathBuf], source: &Path) -> Result<()> {
    for patch in patches {
        run_command(
            Command::new("git")
                .arg("-C")
                .arg(source)
                .arg("apply")
                .arg(patch),
        )
        .with_context(|| format!("failed to apply {}", patch.display()))?;
    }
    Ok(())
}

/// Checks that the files the recipe names exist once the core is built: a
/// build may fetch dependencies of its own, pinned by the recipe's commands,
/// and their licence files with them.
fn check_files(recipe: &Recipe, source: &Path) -> Result<()> {
    for file in recipe
        .license_files
        .iter()
        .chain(&recipe.unverified)
        .chain(recipe.data.keys())
    {
        ensure!(
            source.join(file).is_file(),
            "the recipe names {}, which the built source at {} does not have",
            file.display(),
            recipe.commit
        );
    }
    Ok(())
}

fn build(recipe: &Recipe, source: &Path, jobs: usize) -> Result<()> {
    let jobs = jobs.to_string();
    for step in &recipe.build {
        let step: Vec<_> = step
            .iter()
            .map(|arg| arg.replace("{jobs}", &jobs))
            .collect();
        run_command(&mut step_command(&step, source, std::env::vars_os())?)?;
    }
    Ok(())
}

/// Whether the build passes the caller's variable `name` on. The rest, the
/// toolchain's (`CC`, `CFLAGS`, `LD_LIBRARY_PATH`...) above all, would make a
/// library depend on who builds it: a core's build sets its own.
fn is_inherited(name: &OsStr) -> bool {
    let name = name.as_encoded_bytes();
    matches!(name, b"PATH" | b"HOME" | b"TMPDIR" | b"LANG") || name.starts_with(b"LC_")
}

/// The process that runs one build command of `step` in `source`, with the
/// variables of `caller` that [`is_inherited`] and no other.
fn step_command(
    step: &[String],
    source: &Path,
    caller: impl Iterator<Item = (OsString, OsString)>,
) -> Result<Command> {
    let [program, args @ ..] = step else {
        bail!("an empty build command");
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(source)
        .env_clear()
        .envs(caller.filter(|(name, _)| is_inherited(name)));
    Ok(command)
}

/// Copies the library kept in `built` to `to`, and its licence files and notices under
/// `destdir`.
pub(super) fn install_library(
    component: &Component,
    built: &Path,
    to: &Path,
    destdir: &Path,
) -> Result<()> {
    let library = built.join(LIBRARY);
    linked::check(&library, &component.recipe.links)?;
    copy(&library, to, 0o755)?;
    let licenses = destdir.join("usr/share/licenses").join(&component.name);
    let notices = Path::new(NOTICES);
    for file in component
        .recipe
        .license_files
        .iter()
        .map(PathBuf::as_path)
        .chain([notices])
    {
        copy(
            &built.join(LICENSES).join(file),
            &licenses.join(file),
            0o644,
        )?;
    }
    for file in &component.licenses {
        let name = file.file_name().context("a licence file has no name")?;
        copy(file, &licenses.join(name), 0o644)?;
    }
    Ok(())
}

/// Installs the core kept in `built` under `destdir`, with its engine manifest and its
/// list of multitap games, if there is one.
fn install(core: &Core, built: &Path, destdir: &Path) -> Result<()> {
    let name = &core.component.name;
    let library = destdir
        .join(LIBRARY_DIR.trim_start_matches('/'))
        .join(format!("{name}_libretro.so"));
    install_library(&core.component, built, &library, destdir)?;
    let (manifest, _) = &core.engine;
    let engines = destdir.join("usr/share/hearth/engines");
    copy(manifest, &engines.join(format!("{name}.toml")), 0o644)?;
    let data = destdir.join(DATA_DIR.trim_start_matches('/')).join(name);
    for file in core.component.recipe.data.values() {
        copy(&built.join(DATA).join(file), &data.join(file), 0o644)?;
    }
    if let Some(multitaps) = &core.multitaps {
        let to = destdir.join(MULTITAPS_DIR.trim_start_matches('/'));
        copy(multitaps, &to.join(format!("{name}.toml")), 0o644)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECIPE: &str = r#"
        systems = ["gba"]
        source = "https://example.org/core"
        commit = "0756cfb071bf1031b60777cfa02efa360a015c32"
        license = "MIT"
        build = [["make"]]
        output = "core.so"
        license_files = ["LICENSE"]
        unverified = ["src/font.c"]
    "#;

    fn caller(variables: &[(&str, &str)]) -> impl Iterator<Item = (OsString, OsString)> {
        variables
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn a_build_command_gets_the_allowed_variables_and_no_other() -> Result<()> {
        let step = ["make", "-j{jobs}"].map(str::to_owned);
        let command = step_command(
            &step,
            Path::new("/src"),
            caller(&[
                ("PATH", "/usr/bin"),
                ("HOME", "/home/user"),
                ("TMPDIR", "/tmp"),
                ("LANG", "C.UTF-8"),
                ("LC_ALL", "C"),
                ("CC", "clang"),
                ("CFLAGS", "-O0"),
                ("LD_LIBRARY_PATH", "/rustc/lib"),
                ("CARGO_HOME", "/cargo"),
                ("LCX", "not a locale"),
            ]),
        )?;
        let mut environment: Vec<_> = command
            .get_envs()
            .map(|(name, value)| (name.to_str().unwrap_or_default(), value))
            .collect();
        environment.sort();
        let expected: Vec<_> = [
            ("HOME", "/home/user"),
            ("LANG", "C.UTF-8"),
            ("LC_ALL", "C"),
            ("PATH", "/usr/bin"),
            ("TMPDIR", "/tmp"),
        ]
        .map(|(name, value)| (name, Some(OsStr::new(value))))
        .into();
        assert_eq!(environment, expected);
        assert_eq!(command.get_current_dir(), Some(Path::new("/src")));
        Ok(())
    }

    #[test]
    fn the_process_sees_only_the_allowed_variables() -> Result<()> {
        let step = ["env"].map(str::to_owned);
        let path = std::env::var("PATH")?;
        let output = step_command(
            &step,
            Path::new("/"),
            caller(&[("PATH", &path), ("CC", "clang")]),
        )?
        .output()?;
        assert_eq!(String::from_utf8(output.stdout)?, format!("PATH={path}\n"));
        Ok(())
    }

    #[test]
    fn the_files_a_recipe_names_must_exist_in_the_built_source() -> Result<()> {
        let recipe = Recipe::parse(RECIPE)?;
        let source = tempfile::tempdir()?;
        let error = |source: &Path| {
            check_files(&recipe, source)
                .err()
                .map_or_else(String::new, |error| format!("{error:#}"))
        };
        assert!(error(source.path()).contains("LICENSE"));

        fs::write(source.path().join("LICENSE"), "")?;
        assert!(error(source.path()).contains("src/font.c"));

        fs::create_dir(source.path().join("src"))?;
        fs::write(source.path().join("src/font.c"), "")?;
        check_files(&recipe, source.path())
    }

    /// A Git repository at `directory` with one commit: a file `name`, and the
    /// repository `submodule` at `externals/library` if there is one. Returns
    /// the commit.
    fn repository(directory: &Path, name: &str, submodule: Option<&Path>) -> Result<String> {
        let git = |args: &[&str]| -> Result<String> {
            let output = Command::new("git")
                .arg("-C")
                .arg(directory)
                .args(["-c", "protocol.file.allow=always"])
                .args(["-c", "user.name=test", "-c", "user.email=test@example.org"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()?;
            ensure!(
                output.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(String::from_utf8(output.stdout)?.trim().to_owned())
        };
        fs::create_dir(directory)?;
        git(&["init", "--quiet"])?;
        fs::write(directory.join(name), name)?;
        git(&["add", name])?;
        if let Some(submodule) = submodule {
            let url = submodule.to_str().context("a path that is not UTF-8")?;
            git(&[
                "submodule",
                "--quiet",
                "add",
                "--",
                url,
                "externals/library",
            ])?;
        }
        git(&["commit", "--quiet", "--message", "test"])?;
        git(&["rev-parse", "HEAD"])
    }

    /// A core `core.c` whose submodule holds `library.c`, and the recipe that
    /// fetches it.
    fn core_with_a_submodule(directory: &Path) -> Result<Recipe> {
        let (core, library) = (directory.join("core"), directory.join("library"));
        repository(&library, "library.c", None)?;
        let mut recipe = Recipe::parse(RECIPE)?;
        recipe.commit = repository(&core, "core.c", Some(&library))?;
        recipe.source = core
            .to_str()
            .context("a path that is not UTF-8")?
            .to_owned();
        Ok(recipe)
    }

    #[test]
    fn submodules_are_fetched_when_the_recipe_asks_for_them() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut recipe = core_with_a_submodule(directory.path())?;
        let source = directory.path().join("source");
        let library = source.join("externals/library/library.c");

        fetch(&recipe, &source, "file")?;
        assert!(source.join("core.c").is_file());
        assert!(!library.exists());

        recipe.submodules = true;
        fetch(&recipe, &source, "file")?;
        assert!(library.is_file());
        Ok(())
    }

    #[test]
    fn a_source_on_another_transport_is_refused() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let recipe = core_with_a_submodule(directory.path())?;
        assert!(fetch(&recipe, &directory.path().join("source"), "https").is_err());
        Ok(())
    }

    #[test]
    fn patches_apply_in_order_and_one_that_does_not_match_is_refused() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let source = directory.path().join("source");
        fs::create_dir(&source)?;
        run_command(Command::new("git").args(["init", "--quiet"]).arg(&source))?;
        fs::write(source.join("a.c"), "one\n")?;
        let patch = |name: &str, from: &str, to: &str| -> Result<PathBuf> {
            let path = directory.path().join(name);
            let text = format!("--- a/a.c\n+++ b/a.c\n@@ -1 +1 @@\n-{from}\n+{to}\n");
            fs::write(&path, text)?;
            Ok(path)
        };
        let first = patch("0001.patch", "one", "two")?;
        let second = patch("0002.patch", "two", "three")?;

        assert!(apply(std::slice::from_ref(&second), &source).is_err());
        assert_eq!(fs::read_to_string(source.join("a.c"))?, "one\n");
        apply(&[first, second], &source)?;
        assert_eq!(fs::read_to_string(source.join("a.c"))?, "three\n");
        Ok(())
    }

    #[test]
    fn a_kept_core_is_built_again_only_when_an_input_changes() -> Result<()> {
        let recipe = Recipe::parse(RECIPE)?;
        let source = tempfile::tempdir()?;
        fs::write(source.path().join("LICENSE"), "licence")?;
        let kept = tempfile::tempdir()?;
        let built = kept.path().join("core");
        let patch = kept.path().join("0001.patch");
        fs::write(&patch, "one")?;
        let patches = [patch];
        let current = inputs("arch 1", RECIPE, &patches)?;

        assert!(keep(&recipe, source.path(), &built, &current).is_err());
        assert!(!is_built(&built, &current), "the library is missing");

        fs::write(source.path().join("core.so"), "library")?;
        fs::write(source.path().join("core.c"), "// Copyright Someone\n")?;
        fs::write(source.path().join("core.o"), "")?;
        fs::write(source.path().join("core.d"), "core.o: core.c\n")?;
        keep(&recipe, source.path(), &built, &current)?;
        assert!(is_built(&built, &current));
        assert_eq!(fs::read_to_string(built.join(LIBRARY))?, "library");
        assert_eq!(
            fs::read_to_string(built.join(LICENSES).join("LICENSE"))?,
            "licence"
        );
        assert_eq!(
            fs::read_to_string(built.join(LICENSES).join(NOTICES))?,
            "core.c\n\n// Copyright Someone\n"
        );

        let changed = RECIPE.replace("0756", "0757");
        assert!(!is_built(&built, &inputs("arch 2", RECIPE, &patches)?));
        assert!(!is_built(&built, &inputs("arch 1", &changed, &patches)?));
        fs::write(&patches[0], "two")?;
        assert!(!is_built(&built, &inputs("arch 1", RECIPE, &patches)?));
        Ok(())
    }

    #[test]
    fn an_empty_build_command_is_refused() {
        assert!(step_command(&[], Path::new("/src"), caller(&[])).is_err());
    }
}
