//! `cargo xtask cores build`: fetches each core at its commit, applies its
//! patches, builds it and installs it as the image does.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

use super::{Core, LIBRARY_DIR, Recipe, linked};
use crate::{recreate_dir, repo_root, run_command};

#[derive(clap::Args)]
pub struct Args {
    /// Directory the cores are installed under, laid out like the image:
    /// `usr/lib/libretro`, `usr/share/licenses` and `usr/share/hearth/engines`.
    #[arg(long, value_name = "DIR")]
    destdir: PathBuf,
    /// Directory the sources are fetched and built in [default: target/cores-build].
    #[arg(long, value_name = "DIR")]
    build_dir: Option<PathBuf>,
    /// The cores to build [default: all].
    cores: Vec<String>,
}

pub fn run(args: &Args, cores: &[Core]) -> Result<()> {
    let selected = select(cores, &args.cores)?;
    let build_dir = args
        .build_dir
        .clone()
        .unwrap_or_else(|| repo_root().join("target/cores-build"));
    let jobs = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    for core in selected {
        println!("== {}", core.name);
        let source = build_dir.join(&core.name);
        fetch(&core.recipe, &source, "https")?;
        apply(&core.patches, &source)?;
        check_files(&core.recipe, &source)?;
        build(&core.recipe, &source, jobs)?;
        install(core, &source, &args.destdir)?;
    }
    Ok(())
}

/// The cores named, or all of them when none is.
fn select<'a>(cores: &'a [Core], names: &[String]) -> Result<Vec<&'a Core>> {
    if names.is_empty() {
        return Ok(cores.iter().collect());
    }
    names
        .iter()
        .map(|name| {
            cores
                .iter()
                .find(|core| core.name == *name)
                .with_context(|| {
                    let known: Vec<_> = cores.iter().map(|core| core.name.as_str()).collect();
                    format!("no core named {name}; the cores are {}", known.join(", "))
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

/// Checks that the files the recipe names exist in the fetched source.
fn check_files(recipe: &Recipe, source: &Path) -> Result<()> {
    for file in recipe.license_files.iter().chain(&recipe.unverified) {
        ensure!(
            source.join(file).is_file(),
            "the recipe names {}, which the source at {} does not have",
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

/// Copies the library, the licence files and the engine manifest of `core`
/// under `destdir`.
fn install(core: &Core, source: &Path, destdir: &Path) -> Result<()> {
    let library = source.join(&core.recipe.output);
    ensure!(
        library.is_file(),
        "the build succeeded but {} is missing",
        library.display()
    );
    linked::check(&library)?;
    let root = destdir.join(LIBRARY_DIR.trim_start_matches('/'));
    copy(
        &library,
        &root.join(format!("{}_libretro.so", core.name)),
        0o755,
    )?;
    let licenses = destdir.join("usr/share/licenses").join(&core.name);
    for file in &core.recipe.license_files {
        copy(&source.join(file), &licenses.join(file), 0o644)?;
    }
    let (manifest, _) = &core.engine;
    let engines = destdir.join("usr/share/hearth/engines");
    copy(
        manifest,
        &engines.join(format!("{}.toml", core.name)),
        0o644,
    )
}

fn copy(from: &Path, to: &Path, mode: u32) -> Result<()> {
    let parent = to.parent().context("an install path has no parent")?;
    fs::create_dir_all(parent).with_context(|| format!("failed to create {}", parent.display()))?;
    fs::copy(from, to)
        .with_context(|| format!("failed to copy {} to {}", from.display(), to.display()))?;
    fs::set_permissions(to, fs::Permissions::from_mode(mode))
        .with_context(|| format!("failed to set the mode of {}", to.display()))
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
    fn the_files_a_recipe_names_must_exist_in_the_source() -> Result<()> {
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
    fn a_source_or_a_submodule_on_another_transport_is_refused() -> Result<()> {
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
    fn an_empty_build_command_is_refused() {
        assert!(step_command(&[], Path::new("/src"), caller(&[])).is_err());
    }
}
