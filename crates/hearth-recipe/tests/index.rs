//! The format of indexes: what a whole one says, and what is refused.

use hearth_recipe::{Index, Kind, RecipeError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const CATALOGUE: &str = r#"
format = 1
name = "Example recipes"

[[recipe]]
id = "example-quest"
title = { en = "Example Quest", fr = "La Quête" }
type = "game"
revision = 3
file = "games/example-quest.hearth-recipe"
size = 40000
sha256 = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
"#;

const OWN: &str = r#"
format = 1
name = "Hearth"
number = 7

[[recipe]]
id = "hearth-films"
title = "Hearth Films"
type = "app"
revision = 2
file = "hearth-films.hearth-recipe"
size = 40000
sha256 = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"
"#;

/// The index with `from`, which it has once, replaced by `to`.
fn changed(index: &str, from: &str, to: &str) -> String {
    assert_eq!(index.matches(from).count(), 1, "{from}");
    index.replace(from, to)
}

#[test]
fn a_catalogue_is_read_whole() -> TestResult {
    let index = Index::parse(CATALOGUE)?;
    assert_eq!(
        (index.name.as_str(), index.number),
        ("Example recipes", None)
    );
    let [quest] = index.recipes.as_slice() else {
        return Err("one recipe".into());
    };
    assert_eq!((quest.id.as_str(), quest.revision), ("example-quest", 3));
    assert_eq!(quest.title.in_language("fr"), "La Quête");
    assert_eq!(quest.kind, Kind::Game);
    assert_eq!(quest.file, "games/example-quest.hearth-recipe");
    assert_eq!(quest.size, 40_000);
    assert_eq!(quest.sha256[..3], [0x00, 0x11, 0x22]);
    Ok(())
}

#[test]
fn the_list_of_hearths_apps_has_a_number() -> TestResult {
    let index = Index::parse(OWN)?;
    assert_eq!(index.number, Some(7));
    assert_eq!(index.recipes[0].kind, Kind::App);

    let empty = Index::parse("format = 1\nname = \"Hearth\"\nnumber = 1\n")?;
    assert!(empty.recipes.is_empty());
    Ok(())
}

#[test]
fn only_hearths_list_bears_its_name() {
    for (index, from, to) in [
        (OWN, "number = 7\n", ""),
        (OWN, "\"hearth-films\"", "\"example-films\""),
        (OWN, "type = \"app\"", "type = \"game\""),
        (CATALOGUE, "\"example-quest\"", "\"hearth-quest\""),
        (CATALOGUE, "Example recipes", "The HEARTH recipes"),
    ] {
        let refused = Index::parse(&changed(index, from, to));
        assert!(matches!(refused, Err(RecipeError::Invalid(_))), "{to:?}");
    }
}

#[test]
fn an_index_that_breaks_the_format_is_refused() {
    let again = CATALOGUE.split_once("[[recipe]]").map(|(_, recipe)| recipe);
    let twice = format!("{CATALOGUE}\n[[recipe]]{}", again.unwrap_or_default());
    assert!(matches!(Index::parse(&twice), Err(RecipeError::Invalid(_))));
    assert_eq!(
        Index::parse(&changed(CATALOGUE, "format = 1", "format = 2")),
        Err(RecipeError::NewerFormat(2))
    );
    let long = format!("{CATALOGUE}#{}", "x".repeat(1024 * 1024));
    assert!(matches!(Index::parse(&long), Err(RecipeError::Invalid(_))));
    for (from, to) in [
        ("format = 1", ""),
        ("\"Example recipes\"", "\" \""),
        ("revision = 3", "revision = 0"),
        ("size = 40000", "size = 0"),
        ("size = 40000", "bytes = 40000"),
        ("\"game\"", "\"theme\""),
        ("games/", "../"),
        ("0011223344", "0011"),
    ] {
        let index = CATALOGUE.replacen(from, to, 1);
        assert_ne!(index, CATALOGUE, "{from}");
        assert!(
            matches!(
                Index::parse(&index),
                Err(RecipeError::Invalid(_) | RecipeError::Syntax(..))
            ),
            "{to:?}"
        );
    }
}
