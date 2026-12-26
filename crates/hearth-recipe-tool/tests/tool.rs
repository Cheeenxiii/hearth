//! The program that authors of recipes run.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Output};

use hearth_recipe::Index;
use sha2::{Digest as _, Sha256};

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
        ("example-films", APP.replace("format = 1", "format = 3")),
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

/// Lists the recipe `id` for `name` in `output`, under a number for Hearth's own.
fn index(dir: &Path, id: &str, name: &str, number: Option<&str>) -> std::io::Result<Output> {
    let recipe = dir.join(id);
    write(&recipe, &APP.replace("example-films", id))?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_hearth-recipe"));
    command.args(["index", "--name", name]);
    if let Some(number) = number {
        command.args(["--number", number]);
    }
    let output = dir.join("out");
    command.arg("--output").arg(output).arg(recipe).output()
}

#[test]
fn an_index_lists_the_files_that_are_written_with_it() -> TestResult {
    for (id, name, number) in [
        ("example-films", "Example recipes", None),
        ("hearth-films", "Hearth", Some("4")),
    ] {
        let dir = tempfile::tempdir()?;
        let listed = index(dir.path(), id, name, number)?;
        assert!(listed.status.success(), "{listed:?}");

        let output = dir.path().join("out");
        let index = Index::parse(&fs::read_to_string(output.join("index.toml"))?)?;
        assert_eq!(index.name, name);
        assert_eq!(
            index.number.map(|number| number.to_string()).as_deref(),
            number
        );
        let [films] = index.recipes.as_slice() else {
            return Err("one recipe".into());
        };
        let file = fs::read(output.join(&films.file))?;
        assert_eq!((films.id.as_str(), films.revision), (id, 1));
        assert_eq!(films.size, file.len() as u64);
        assert_eq!(films.sha256[..], Sha256::digest(&file)[..]);
    }
    Ok(())
}

#[test]
fn an_index_is_not_written_for_recipes_it_cannot_list() -> TestResult {
    for (id, name, number) in [
        ("hearth-films", "Example recipes", None),
        ("example-films", "Hearth", None),
        ("example-films", "Hearth", Some("4")),
        ("hearth-films", "Hearth", Some("0")),
    ] {
        let dir = tempfile::tempdir()?;
        assert!(
            !index(dir.path(), id, name, number)?.status.success(),
            "{id} {name}"
        );
        assert!(!dir.path().join("out/index.toml").exists(), "{id} {name}");
    }
    Ok(())
}

#[test]
fn an_index_that_is_refused_leaves_the_last_one_whole() -> TestResult {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("out");
    assert!(
        index(dir.path(), "example-films", "Example", None)?
            .status
            .success()
    );
    let files = || -> std::io::Result<Vec<_>> {
        let mut files = Vec::new();
        for entry in fs::read_dir(&output)? {
            let path = entry?.path();
            files.push((fs::read(&path)?, path));
        }
        files.sort();
        Ok(files)
    };
    let before = files()?;
    assert_eq!(before.len(), 2);

    let changed = dir.path().join("example-films");
    write(&changed, &APP.replace("revision = 1", "revision = 2"))?;
    let wrong = dir.path().join("example-other");
    write(&wrong, APP)?;
    for (name, recipes) in [
        ("Example", vec![&changed, &wrong]),
        ("Hearth", vec![&changed]),
    ] {
        let listed = Command::new(env!("CARGO_BIN_EXE_hearth-recipe"))
            .args(["index", "--name", name, "--output"])
            .arg(&output)
            .args(recipes)
            .output()?;
        assert!(!listed.status.success(), "{listed:?}");
        assert_eq!(files()?, before);
    }
    Ok(())
}

#[test]
fn hearths_own_apps_share_data_under_an_id_of_hearths() -> TestResult {
    for (shared, is_listed) in [("films", false), ("hearth-films", true)] {
        let dir = tempfile::tempdir()?;
        let recipe = dir.path().join("hearth-films");
        let text = APP.replace("example-films", "hearth-films");
        let place =
            format!("[shared]\nid = \"{shared}\"\ntitle = \"Films\"\nplace = \"home/films\"\n");
        write(&recipe, &format!("{text}\n{place}"))?;
        let listed = Command::new(env!("CARGO_BIN_EXE_hearth-recipe"))
            .args(["index", "--name", "Hearth", "--number", "1", "--output"])
            .args([&dir.path().join("out"), &recipe])
            .output()?;
        assert_eq!(listed.status.success(), is_listed, "{listed:?}");
    }
    Ok(())
}
