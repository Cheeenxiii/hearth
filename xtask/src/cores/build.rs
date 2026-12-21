//! `cargo xtask cores build`: fetches each core at its commit, builds it and
//! installs it as the image does.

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
        fetch(&core.recipe, &source)?;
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

/// Fetches the recipe's commit, and nothing else, into an empty `source`.
fn fetch(recipe: &Recipe, source: &Path) -> Result<()> {
    recreate_dir(source)?;
    let git = |args: &[&str]| run_command(Command::new("git").arg("-C").arg(source).args(args));
    git(&["init", "--quiet"])?;
    git(&["remote", "add", "origin", &recipe.source])?;
    git(&["fetch", "--quiet", "--depth", "1", "origin", &recipe.commit])
        .with_context(|| format!("failed to fetch {} from {}", recipe.commit, recipe.source))?;
    git(&["checkout", "--quiet", "--detach", &recipe.commit])
}

/// Variables the toolchain reads from the environment. A core's build sets
/// its own, so the caller's would make the library depend on who builds it.
const TOOLCHAIN_VARIABLES: &[&str] = &[
    "CC", "CXX", "CPP", "CFLAGS", "CXXFLAGS", "CPPFLAGS", "LDFLAGS",
];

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
    for command in &recipe.build {
        let mut command = command.iter().map(|arg| arg.replace("{jobs}", &jobs));
        let Some(program) = command.next() else {
            bail!("an empty build command");
        };
        let mut process = Command::new(program);
        process.args(command).current_dir(source);
        for variable in TOOLCHAIN_VARIABLES {
            process.env_remove(variable);
        }
        run_command(&mut process)?;
    }
    Ok(())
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
