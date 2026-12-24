//! Checks, packs and lists recipes, for their authors (`protocols/recipe.md`).
//!
//! A recipe is written as a directory, named by its id, that holds what its
//! `.hearth-recipe` file will. The file is read back by the code of the console, so one that
//! this program writes is one that Hearth reads.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail, ensure};
use clap::{Parser, Subcommand};
use hearth_library::{RECIPE_EXTENSION, read_recipe};
use hearth_recipe::{INDEX, Index, Kind, Recipe, Text};
use serde::Serialize;
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

/// Checks, packs and lists recipes for Hearth.
#[derive(Parser)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Checks the recipes in these directories, without downloading anything.
    Check {
        #[arg(required = true)]
        recipes: Vec<PathBuf>,
    },
    /// Checks the recipes in these directories, and writes the file of each.
    Pack {
        /// Where the files go.
        #[arg(long)]
        output: PathBuf,
        #[arg(required = true)]
        recipes: Vec<PathBuf>,
    },
    /// Writes the file of each recipe in these directories, and the list of them all.
    Index {
        /// Who publishes them, as the player reads it.
        #[arg(long)]
        name: String,
        /// For the list of Hearth's own apps: its number, higher than that of the last one.
        #[arg(long)]
        number: Option<u64>,
        /// Where the files go.
        #[arg(long)]
        output: PathBuf,
        recipes: Vec<PathBuf>,
    },
}

fn main() -> Result<ExitCode> {
    let is_packed = match Arguments::parse().command {
        Command::Check { recipes } => {
            let temporary = tempfile::tempdir()?;
            pack_all(&recipes, temporary.path(), false)?.is_some()
        }
        Command::Pack { output, recipes } => {
            let temporary = temporary_in(&output)?;
            let packed = pack_all(&recipes, temporary.path(), false)?;
            if let Some(packed) = &packed {
                publish(packed, temporary.path(), &output)?;
            }
            packed.is_some()
        }
        Command::Index {
            name,
            number,
            output,
            recipes,
        } => {
            let temporary = temporary_in(&output)?;
            let packed = pack_all(&recipes, temporary.path(), number.is_some())?;
            if let Some(packed) = &packed {
                let index = temporary.path().join(INDEX);
                fs::write(&index, index_text(name, number, packed)?)?;
                // The index comes last, once the files it lists are there.
                publish(packed, temporary.path(), &output)?;
                fs::rename(index, output.join(INDEX))?;
            }
            packed.is_some()
        }
    };
    Ok(if is_packed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// A directory from which files move to `output` in one step.
fn temporary_in(output: &Path) -> Result<TempDir> {
    fs::create_dir_all(output).with_context(|| output.display().to_string())?;
    Ok(tempfile::tempdir_in(output)?)
}

fn publish(packed: &[Listed], temporary: &Path, output: &Path) -> Result<()> {
    for recipe in packed {
        fs::rename(temporary.join(&recipe.file), output.join(&recipe.file))?;
    }
    Ok(())
}

/// Writes the file of each recipe into `output`, and says how each went. Gives them all, or
/// nothing if one of them is refused.
fn pack_all(recipes: &[PathBuf], output: &Path, are_hearths: bool) -> Result<Option<Vec<Listed>>> {
    let mut packed = Some(Vec::new());
    for recipe in recipes {
        match pack(recipe, output, are_hearths) {
            Ok(listed) => {
                println!("{}: ok", recipe.display());
                if let Some(packed) = &mut packed {
                    packed.push(listed);
                }
            }
            Err(error) => {
                eprintln!("{}: {error:#}", recipe.display());
                packed = None;
            }
        }
    }
    Ok(packed)
}

/// Writes the file of the recipe in `directory` into `output`, if Hearth reads it. One of
/// Hearth's own has its ids, and no other bears its name.
fn pack(directory: &Path, output: &Path, is_hearths: bool) -> Result<Listed> {
    let mut files = Vec::new();
    list(directory, directory, &mut files)?;
    let name = directory.canonicalize()?;
    let name = name
        .file_name()
        .and_then(|name| name.to_str())
        .context("the name of the directory is not UTF-8")?;
    let packed = output.join(format!("{name}.{RECIPE_EXTENSION}"));
    write(directory, &files, &packed)?;

    let recipe = read_recipe(&packed)?;
    ensure!(
        name == recipe.id,
        "the directory does not have the id of the recipe, {}",
        recipe.id
    );
    if is_hearths {
        ensure!(
            recipe.has_ids_of_hearth(),
            "the ids of a recipe of Hearth's own start with hearth-, that of shared data included"
        );
    } else if let Some(claim) = recipe.claim_to_be_hearths() {
        bail!("only a recipe of Hearth's own may bear its name: {claim}");
    }
    Ok(Listed::new(recipe, &fs::read(&packed)?))
}

/// What an index says, as it is written.
#[derive(Serialize)]
struct WrittenIndex<'a> {
    format: u32,
    name: String,
    number: Option<u64>,
    recipe: &'a [Listed],
}

#[derive(Serialize)]
struct Listed {
    id: String,
    title: Text,
    #[serde(rename = "type")]
    kind: &'static str,
    revision: u64,
    file: String,
    size: usize,
    sha256: String,
}

impl Listed {
    fn new(recipe: Recipe, file: &[u8]) -> Self {
        Self {
            file: format!("{}.{RECIPE_EXTENSION}", recipe.id),
            id: recipe.id,
            title: recipe.title,
            kind: match recipe.kind {
                Kind::Game => "game",
                Kind::App => "app",
            },
            revision: recipe.revision,
            size: file.len(),
            sha256: Sha256::digest(file)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        }
    }
}

/// The text of an index that the console reads.
fn index_text(name: String, number: Option<u64>, recipe: &[Listed]) -> Result<String> {
    let text = toml::to_string(&WrittenIndex {
        format: 1,
        name,
        number,
        recipe,
    })?;
    Index::parse(&text)?;
    Ok(text)
}

/// Adds every file below `directory` to `files`, by its path below `root`.
fn list(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list(root, &path, files)?;
        } else {
            let name = path.strip_prefix(root)?;
            ensure!(kind.is_file(), "{} is not a plain file", name.display());
            files.push(name.to_owned());
        }
    }
    Ok(())
}

/// Writes the same archive for the same files, whatever their dates and owners.
fn write(directory: &Path, files: &[PathBuf], archive: &Path) -> Result<()> {
    let mut files = files.to_vec();
    files.sort();
    let mut writer = ZipWriter::new(File::create_new(archive)?);
    for name in files {
        let mut file = File::open(directory.join(&name))?;
        let is_executable = file.metadata()?.permissions().mode() & 0o111 != 0;
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(DateTime::default())
            .unix_permissions(if is_executable { 0o755 } else { 0o644 });
        let name = name.to_str().context("a name is not UTF-8")?;
        writer.start_file(name, options)?;
        io::copy(&mut file, &mut writer)?;
    }
    writer.finish()?;
    Ok(())
}
