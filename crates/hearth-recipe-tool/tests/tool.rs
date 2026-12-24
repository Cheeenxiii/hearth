//! The program that authors of recipes run.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const APP: &str = include_str!("../../hearth-recipe/tests/app.toml");

fn tool(arguments: &[&Path]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_hearth-recipe"))
        .args(arguments)
        .output()
}

/// Writes a recipe in a directory with that name.
fn write(directory: &Path, text: &str) -> std::io::Result<()> {
    let program = directory.join("program");
    fs::create_dir_all(&program)?;
    fs::write(directory.join("recipe.toml"), text)?;
    fs::write(program.join("start"), "#!/bin/sh\n")?;
    fs::set_permissions(program.join("start"), fs::Permissions::from_mode(0o700))
}

#[test]
fn a_recipe_packed_twice_gives_the_same_file() -> TestResult {
    let dir = tempfile::tempdir()?;
    let (first, second) = (
        dir.path().join("a/example-films"),
        dir.path().join("b/example-films"),
    );
    let output = dir.path().join("out");
    let mut files = Vec::new();
    for recipe in [&first, &second] {
        write(recipe, APP)?;
        let packed = tool(&["pack".as_ref(), "--output".as_ref(), &output, recipe])?;
        assert!(packed.status.success(), "{packed:?}");
        files.push(fs::read(output.join("example-films.hearth-recipe"))?);
    }
    assert_eq!(files[0], files[1]);
    assert_eq!(fs::read_dir(&output)?.count(), 1);

    let archive = output.join("example-films.hearth-recipe");
    let mut archive = zip::ZipArchive::new(fs::File::open(archive)?)?;
    let mode = |entry: zip::read::ZipFile<'_, _>| entry.unix_mode().map(|mode| mode & 0o777);
    assert_eq!(archive.by_name("program/start").map(mode)?, Some(0o755));
    assert_eq!(archive.by_name("recipe.toml").map(mode)?, Some(0o644));
    Ok(())
}

#[test]
fn a_recipe_that_hearth_refuses_is_not_packed() -> TestResult {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("out");
    let wrong = [
        ("another-name", APP.to_owned()),
        ("example-films", APP.replace("format = 1", "format = 2")),
        ("hearth-films", APP.replace("example-films", "hearth-films")),
    ];
    for (name, text) in wrong {
        let recipe = dir.path().join(name);
        write(&recipe, &text)?;
        let packed = tool(&["pack".as_ref(), "--output".as_ref(), &output, &recipe])?;
        assert!(!packed.status.success(), "{name}");
        assert!(
            !tool(&["check".as_ref(), &recipe])?.status.success(),
            "{name}"
        );
        assert_eq!(fs::read_dir(&output)?.count(), 0);
        fs::remove_dir_all(&recipe)?;
    }
    Ok(())
}
