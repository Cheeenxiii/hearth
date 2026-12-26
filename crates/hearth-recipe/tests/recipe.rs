//! The format of recipes: what a whole one says, and what is refused.

use std::collections::BTreeMap;

use hearth_games::Position;
use hearth_recipe::{
    ArchiveFormat, Build, Content, Kind, Layer, LayerPath, Marks, Offered, Place, Recipe,
    RecipeError, SettingValues, read_toml,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const GAME: &str = include_str!("game.toml");
const APP: &str = include_str!("app.toml");

fn settings() -> SettingValues {
    let text = str::to_owned;
    SettingValues {
        language: text("fr"),
        interface_size: text("large"),
        reduced_motion: text("false"),
        button_labels: text("xbox"),
        confirm_button: text("bottom"),
        picture: text("sharp"),
        surround: text("black"),
        fill_screen: text("true"),
        vibration: text("true"),
        player: text("Ana {home}"),
    }
}

fn files(present: &[(&str, Option<&str>)]) -> BTreeMap<String, Option<String>> {
    present
        .iter()
        .map(|&(id, extension)| (id.to_owned(), extension.map(str::to_owned)))
        .collect()
}

/// The recipe with `from`, which it has once, replaced by `to`.
fn changed(recipe: &str, from: &str, to: &str) -> String {
    assert_eq!(recipe.matches(from).count(), 1, "{from}");
    recipe.replace(from, to)
}

#[test]
fn a_game_is_read_whole() -> TestResult {
    let recipe = Recipe::parse(GAME)?;
    assert_eq!((recipe.id.as_str(), recipe.revision), ("example-quest", 3));
    assert_eq!(recipe.kind, Kind::Game);
    assert_eq!(recipe.title.in_language("fr"), "La Quête");
    assert!(!recipe.network && !recipe.drives && !recipe.keyboard_on_request);
    assert_eq!(
        recipe.build,
        Build::Modified {
            builder: "Example Builds".to_owned()
        }
    );
    let [program, data, list] = recipe.downloads.as_slice() else {
        return Err("three downloads".into());
    };
    assert_eq!(
        program.content,
        Content::Archive {
            format: ArchiveFormat::Tar,
            unpacked: 60_000_000,
            inner: None,
            root: Some("quest-1.4.0".to_owned()),
        }
    );
    assert_eq!(program.sha256[..2], [0x01, 0x23]);
    assert_eq!(data.into.as_deref(), Some("data/music"));
    let publisher = data.publisher.as_ref().ok_or("a publisher")?;
    assert_eq!(publisher.name, "Example Music");
    assert_eq!(
        list.content,
        Content::File {
            name: "list.txt".to_owned(),
            executable: false
        }
    );
    let [original, patch, extra] = recipe.files.as_slice() else {
        return Err("three files".into());
    };
    assert_eq!(
        original.offered,
        Offered::FolderWith("quest.dat".to_owned())
    );
    assert!(patch.optional);
    assert_eq!(
        extra.place,
        Some(Place::In(LayerPath {
            layer: Layer::Home,
            path: ".local/share/quest".to_owned()
        }))
    );
    assert_eq!(recipe.preparation_space, Some(300_000_000));
    assert_eq!(recipe.marks, Some(Marks::Xbox));
    assert_eq!(recipe.actions[1].sends, [Position::Select, Position::Start]);
    assert_eq!(recipe.actions[1].at, Some(Position::L3));
    let shared = recipe.shared.as_ref().ok_or("shared data")?;
    assert_eq!(shared.place, ".local/share/heroes");
    assert_eq!(recipe.local[0].path, ".config/quest/video.cfg");
    assert_eq!(recipe.claim_to_be_hearths(), None);
    Ok(())
}

#[test]
fn a_command_has_its_placeholders_replaced_once() -> TestResult {
    let recipe = Recipe::parse(GAME)?;
    let both = files(&[("original", None), ("patch", Some("exa"))]);
    let start = recipe.start(&both, &settings());
    assert_eq!(
        start.arguments,
        [
            "/run/hearth/program/bin/quest",
            "--data",
            "/run/hearth/files/original",
            "--patch=/run/hearth/files/patch.exa",
            "--name=Ana {home}",
            "--language=french",
        ]
    );
    assert_eq!(
        start.environment,
        BTreeMap::from(
            [
                ("QUEST_FULL", "true"),
                ("QUEST_LIBS", "/run/hearth/program/lib:/run/hearth/home/lib"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
        )
    );
    let mut german = settings();
    german.language = "de".to_owned();
    let start = recipe.start(&files(&[("original", None)]), &german);
    assert_eq!(
        start.arguments[3..],
        ["--name=Ana {home}", "--language=english"]
    );
    Ok(())
}

#[test]
fn a_preparation_is_told_nothing_of_the_player() -> TestResult {
    let recipe = Recipe::parse(GAME)?;
    let preparation = recipe
        .preparation(&files(&[("original", None)]))
        .ok_or("a preparation")?;
    assert_eq!(
        preparation.arguments,
        [
            "/run/hearth/program/bin/quest",
            "--prepare",
            "/run/hearth/files/original"
        ]
    );
    assert_eq!(
        preparation.environment.keys().collect::<Vec<_>>(),
        ["QUEST_LIBS"]
    );
    Ok(())
}

#[test]
fn an_app_reads_the_drives_and_follows_the_buttons() -> TestResult {
    let recipe = Recipe::parse(APP)?;
    assert_eq!(recipe.kind, Kind::App);
    assert!(recipe.network && recipe.drives && recipe.keyboard_on_request);
    assert_eq!(recipe.preparation(&BTreeMap::new()), None);
    let start = recipe.start(&BTreeMap::new(), &settings());
    assert_eq!(
        start.arguments,
        [
            "/run/hearth/program/AppRun",
            "--films",
            "/run/hearth/drives",
            "--marks=xbox",
            "--confirm=bottom",
        ]
    );
    assert_eq!(
        start.environment,
        BTreeMap::from(
            [("APPDIR", "/run/hearth/program"), ("FILMS_CACHE", "small"),]
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
        )
    );
    assert_eq!(recipe.claim_to_be_hearths(), None);
    Ok(())
}

#[test]
fn tables_too_deep_for_the_stack_are_refused() {
    let key = ["a"; 79].join(".");
    let nested = |depth: usize| {
        let open = format!("{{ {key} = ").repeat(depth);
        let (arrays, end) = ("[".repeat(78 - depth), "]".repeat(78 - depth));
        let close = "}".repeat(depth);
        format!("format = 1\n[{key}]\n{key} = {open}{arrays}1{end}{close}")
    };
    for (depth, is_read) in [(0, true), (2, true), (3, false), (78, false)] {
        assert_eq!(read_toml(&nested(depth)).is_ok(), is_read, "{depth}");
    }
    // The parser goes on after a bracket that closes nothing, with the tables still open.
    for open in [format!("{{ {key} = [ }}, "), format!("{{ [ }} ] {key} = ")] {
        assert!(read_toml(&format!("a = {}", open.repeat(39))).is_err());
    }
}

#[test]
fn a_newer_format_is_told_from_a_wrong_one() {
    let format = |format: &str| Recipe::parse(&changed(GAME, "format = 1", format));
    assert_eq!(format("format = 2"), Err(RecipeError::NewerFormat(2)));
    // Whatever else it holds, which this version cannot know.
    assert_eq!(
        Recipe::parse("format = 2\nnew = true"),
        Err(RecipeError::NewerFormat(2))
    );
    for wrong in ["format = 0", "format = \"1\"", ""] {
        assert!(
            matches!(format(wrong), Err(RecipeError::Invalid(_))),
            "{wrong}"
        );
    }
}

#[test]
fn what_breaks_the_format_is_refused() {
    for (from, to) in [
        ("revision = 3", "revision = 0"),
        ("revision = 3", "revision = 3\nunknown = true"),
        ("id = \"example-quest\"", "id = \"Example\""),
        ("type = \"game\"", "type = \"tool\""),
        ("type = \"game\"", "type = \"game\"\ndrives = true"),
        (
            "type = \"game\"",
            "type = \"game\"\nkeyboard = \"on-request\"",
        ),
        ("version = \"1.4.0\"", "version = \"\""),
        ("cover = \"cover.png\"", "cover = \"../cover.png\""),
        ("licence = \"GPL-2.0-only\"", "licence = \"GPL v2\""),
        ("builder = \"Example Builds\"", ""),
        ("build = \"modified\"", "build = \"official\""),
        (
            "\"{program}/bin/quest\", \"--data\"",
            "\"/usr/bin/sh\", \"--data\"",
        ),
        (
            "\"{program}/bin/quest\", \"--data\"",
            "\"{program}/../sh\", \"--data\"",
        ),
        (
            "\"{program}/bin/quest\", \"--data\"",
            "\"{program}/{language}\", \"--data\"",
        ),
        ("--name={player}", "{player}"),
        ("--name={player}", "--name={unknown}"),
        ("--name={player}", "--name={player"),
        ("--name={player}", "--name=player}"),
        ("--name={player}", "--name={button_labels}"),
        ("--name={player}", "--name={confirm_button}"),
        ("--name={player}", "--name={drives}"),
        ("--patch={file:patch}", "--patch={file:extra}"),
        ("--patch={file:patch}", "--patch={file:absent}"),
        ("\"--prepare\"", "\"--prepare={language}\""),
        ("space = 300000000", "space = 0"),
        ("QUEST_FULL", "HOME"),
        ("QUEST_FULL", "XDG_DATA_HOME"),
        ("QUEST_FULL", "HEARTH_APP"),
        ("QUEST_FULL", "\"1QUEST\""),
        (
            "https://example.org/quest/1.4.0/quest.tar.xz",
            "http://example.org/quest",
        ),
        (
            "https://example.org/quest/1.4.0/quest.tar.xz",
            "https:///quest",
        ),
        (
            "https://example.org/quest/1.4.0/quest.tar.xz",
            "https://a@example.org/quest",
        ),
        ("unpacked = 60000000", ""),
        (
            "unpacked = 60000000",
            "unpacked = 60000000\nname = \"quest\"",
        ),
        ("root = \"quest-1.4.0\"", "root = \"/quest\""),
        ("into = \"data/music\"", "into = \"data/../..\""),
        ("from = \"Example Music\"", ""),
        ("name = \"list.txt\"", ""),
        ("name = \"list.txt\"", "name = \"a/list.txt\""),
        ("name = \"list.txt\"", "name = \"list.txt\"\nroot = \"a\""),
        ("folder_with = \"quest.dat\"", ""),
        (
            "folder_with = \"quest.dat\"",
            "folder_with = \"quest.dat\"\nnames = [\"a\"]",
        ),
        ("extensions = [\"exa\"]", "extensions = []"),
        ("extensions = [\"exa\"]", "extensions = [\".exa\"]"),
        (
            "extensions = [\"exa\"]",
            "extensions = [\"exa\"]\nplace = \"home/.quest/\"",
        ),
        ("id = \"patch\"", "id = \"original\""),
        ("home/.local/share/quest/", "/home/quest"),
        ("home/.local/share/quest/", "home"),
        ("home/.local/share/quest/", "home/.local/share/heroes/"),
        ("home/.local/share/quest/", "home/.local/share"),
        (
            "[prepare]",
            "[[file]]\nid = \"map\"\nlabel = \"Map\"\nnames = [\"a\"]\nplace = \"program/a\"\n[[file]]\nid = \"text\"\nlabel = \"Text\"\nnames = [\"b\"]\nplace = \"program/A/b\"\n[prepare]",
        ),
        ("other = \"english\"", "other = \"a\\u0000\""),
        ("--name={player}", "{language}{player}"),
        ("QUEST_FULL", "STATE_DIRECTORY"),
        ("[settings.language]", "[settings.button_labels]"),
        (
            "[[file]]\nid = \"patch\"",
            "[[file]]\nid = \"demo\"\nlabel = \"Demo\"\nnames = [\"a\"]\nplace = \"home/.local/share/quest/DEMO.dat\"\n[[file]]\nid = \"patch\"",
        ),
        (
            "[prepare]",
            "[[download]]\nurl = \"https://a.b\"\nsize = 1\nsha256 = \"2123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\"\nkind = \"file\"\nname = \"list.txt\"\n[prepare]",
        ),
        ("sends = [\"south\"]", "sends = []"),
        ("sends = [\"south\"]", "sends = [\"south\", \"south\"]"),
        ("sends = [\"south\"]", "sends = [\"start\", \"select\"]"),
        ("sends = [\"south\"]", "sends = [\"south\"]\nat = \"l3\""),
        ("sends = [\"south\"]", "sends = [\"home\"]"),
        (
            "name = { en = \"Jump\", fr = \"Sauter\" }",
            "name = { fr = \"Sauter\" }",
        ),
        ("other = \"english\"", ""),
        ("[settings.language]", "[settings.player]"),
        (
            "place = \"home/.local/share/heroes\"",
            "place = \"program/heroes\"",
        ),
        (
            "local = [\"home/.config/quest/video.cfg\"]",
            "local = [\"home/\"]",
        ),
        (
            "local = [\"home/.config/quest/video.cfg\"]",
            "local = [\"etc/video.cfg\"]",
        ),
    ] {
        let refused = Recipe::parse(&changed(GAME, from, to));
        assert!(
            matches!(
                refused,
                Err(RecipeError::Invalid(_) | RecipeError::Syntax(..))
            ),
            "{from} as {to}: {refused:?}"
        );
    }
    for (from, to) in [
        ("[environment]", "[environment]\nAPPDIR = \"/\""),
        (
            "[environment]",
            "[[action]]\nname = \"Go\"\nsends = [\"south\"]\n[environment]",
        ),
        ("type = \"app\"", "type = \"app\"\nmarks = \"xbox\""),
        ("drives = true", ""),
    ] {
        let refused = Recipe::parse(&changed(APP, from, to));
        assert!(
            matches!(refused, Err(RecipeError::Invalid(_))),
            "{from} as {to}: {refused:?}"
        );
    }
}

#[test]
fn a_file_may_not_take_the_place_of_the_shared_data() {
    let taken = changed(GAME, "home/.local/share/quest/", "home/.local/share/")
        .replace("demo.dat", "heroes");
    assert_eq!(
        Recipe::parse(&taken),
        Err(RecipeError::Invalid(
            "the file extra is in the way of shared.place".to_owned()
        ))
    );
}

#[test]
fn only_hearths_own_recipes_may_bear_its_name() -> TestResult {
    for (from, to) in [
        ("id = \"example-quest\"", "id = \"hearth-quest\""),
        ("id = \"example-heroes\"", "id = \"hearth-heroes\""),
        ("\"Example Builds\"", "\"The Hearth Team\""),
        ("\"Example Music\"", "\"HEARTH\""),
        ("\"Example Music\"", "\"H\u{200d}earth\""),
        ("\"Example Music\"", "\"Hea\u{fe0f}rth\""),
    ] {
        let recipe = Recipe::parse(&changed(GAME, from, to))?;
        assert!(recipe.claim_to_be_hearths().is_some(), "{to}");
    }
    Ok(())
}
