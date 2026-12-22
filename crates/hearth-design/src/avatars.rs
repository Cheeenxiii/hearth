//! The pictures of the players' profiles: Fluent Emoji (`assets/avatars/`),
//! compiled into the `Hearth.Design` module.

/// The pictures a player chooses from, in the order they show
/// (`docs/design/assets.md`). A profile stores one of these names, so a
/// picture that has shipped is never renamed.
pub const NAMES: [&str; 28] = [
    "fox",
    "panda",
    "koala",
    "tiger_face",
    "lion",
    "cat_face",
    "dog_face",
    "rabbit_face",
    "frog",
    "owl",
    "penguin",
    "parrot",
    "octopus",
    "whale",
    "turtle",
    "hedgehog",
    "honeybee",
    "unicorn",
    "dragon_face",
    "sauropod",
    "robot",
    "alien",
    "ghost",
    "rocket",
    "ringed_planet",
    "mushroom",
    "cactus",
    "strawberry",
];

/// The Qt resource of the picture called `name`.
pub fn resource(name: &str) -> Option<String> {
    NAMES
        .contains(&name)
        .then(|| format!("qrc:/qt/qml/Hearth/Design/assets/avatars/{name}_3d.png"))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    #[test]
    fn the_names_are_those_of_the_vendored_files() -> std::io::Result<()> {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/avatars");
        let mut files = BTreeSet::new();
        for entry in directory.read_dir()? {
            let file = entry?.file_name().to_string_lossy().into_owned();
            if let Some(name) = file.strip_suffix("_3d.png") {
                files.insert(name.to_owned());
            }
        }
        let names: BTreeSet<String> = NAMES.map(str::to_owned).into();
        assert_eq!(names.len(), NAMES.len(), "a name is listed twice");
        assert_eq!(names, files);
        Ok(())
    }

    #[test]
    fn an_unknown_picture_has_no_resource() {
        assert_eq!(resource("unknown"), None);
    }
}
