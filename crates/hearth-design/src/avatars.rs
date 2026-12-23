//! The pictures of the players' profiles, in collections (`assets/avatars/`).

use std::path::PathBuf;

/// A collection of pictures: a tab of the grid a player chooses from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Collection {
    /// Its directory in `assets/avatars/`.
    pub name: &'static str,
    /// Its pictures as `<collection>/<picture>`, in the order they show. A
    /// profile stores one of these names, so a picture that has shipped is
    /// never renamed.
    pub pictures: &'static [&'static str],
}

/// The collections, in the order of their tabs (`docs/design/assets.md`).
pub const COLLECTIONS: [Collection; 7] = [
    Collection {
        name: "cubes",
        pictures: &[
            "cubes/fox",
            "cubes/panda",
            "cubes/unicorn",
            "cubes/axolotl",
            "cubes/dragon",
            "cubes/cat",
            "cubes/lion",
            "cubes/penguin",
            "cubes/yeti",
            "cubes/tiger",
            "cubes/bunny",
            "cubes/bee",
            "cubes/koala",
            "cubes/parrot",
            "cubes/crystal-golem",
            "cubes/hamster",
            "cubes/dog",
            "cubes/mallard",
            "cubes/raccoon",
            "cubes/elephant",
            "cubes/giraffe",
            "cubes/caterpillar",
            "cubes/mouse",
            "cubes/polar-bear",
            "cubes/beetle",
            "cubes/deer",
            "cubes/chick",
            "cubes/eagle",
            "cubes/monkey",
            "cubes/pig",
            "cubes/fish",
            "cubes/cow",
            "cubes/squirrel",
            "cubes/zebra",
            "cubes/jackalope",
            "cubes/goat",
            "cubes/platypus",
            "cubes/skunk",
            "cubes/beaver",
            "cubes/buffalo",
        ],
    },
    Collection {
        name: "people",
        pictures: &[
            "people/adult-02",
            "people/child-19",
            "people/adult-08",
            "people/child-25",
            "people/adult-18",
            "people/child-35",
            "people/adult-01",
            "people/child-20",
            "people/adult-20",
            "people/child-27",
            "people/adult-06",
            "people/child-01",
            "people/adult-30",
            "people/child-23",
            "people/adult-03",
            "people/child-11",
            "people/adult-17",
            "people/child-34",
            "people/adult-21",
            "people/child-02",
            "people/adult-11",
            "people/child-28",
            "people/adult-34",
            "people/child-24",
            "people/adult-14",
            "people/child-06",
            "people/adult-07",
            "people/child-31",
            "people/adult-26",
            "people/child-07",
            "people/adult-12",
            "people/child-29",
            "people/adult-16",
            "people/child-33",
            "people/adult-28",
            "people/child-09",
            "people/adult-35",
            "people/child-21",
            "people/adult-10",
            "people/child-30",
        ],
    },
    Collection {
        name: "cuddly",
        pictures: &[
            "cuddly/bear-01",
            "cuddly/cat-01",
            "cuddly/dog-01",
            "cuddly/bear-03",
            "cuddly/cat-04",
            "cuddly/dog-02",
            "cuddly/bear-06",
            "cuddly/cat-06",
            "cuddly/dog-05",
            "cuddly/bear-10",
            "cuddly/cat-09",
            "cuddly/dog-06",
            "cuddly/bear-12",
            "cuddly/cat-13",
            "cuddly/dog-09",
            "cuddly/bear-18",
            "cuddly/cat-17",
            "cuddly/dog-13",
            "cuddly/bear-19",
            "cuddly/cat-20",
            "cuddly/dog-17",
            "cuddly/bear-20",
            "cuddly/cat-22",
            "cuddly/dog-23",
            "cuddly/bear-27",
            "cuddly/cat-25",
            "cuddly/dog-28",
            "cuddly/bear-31",
            "cuddly/cat-34",
            "cuddly/dog-33",
        ],
    },
    Collection {
        name: "birds-and-cats",
        pictures: &[
            "birds-and-cats/bird-00",
            "birds-and-cats/cat-00",
            "birds-and-cats/bird-01",
            "birds-and-cats/cat-01",
            "birds-and-cats/bird-02",
            "birds-and-cats/cat-02",
            "birds-and-cats/bird-03",
            "birds-and-cats/cat-03",
            "birds-and-cats/bird-04",
            "birds-and-cats/cat-04",
            "birds-and-cats/bird-05",
            "birds-and-cats/cat-05",
            "birds-and-cats/bird-06",
            "birds-and-cats/cat-06",
            "birds-and-cats/bird-07",
            "birds-and-cats/cat-07",
            "birds-and-cats/bird-08",
            "birds-and-cats/cat-08",
            "birds-and-cats/bird-09",
            "birds-and-cats/cat-09",
            "birds-and-cats/bird-10",
            "birds-and-cats/cat-10",
            "birds-and-cats/bird-11",
            "birds-and-cats/cat-11",
            "birds-and-cats/bird-12",
            "birds-and-cats/cat-12",
            "birds-and-cats/bird-13",
            "birds-and-cats/cat-13",
            "birds-and-cats/bird-14",
            "birds-and-cats/cat-14",
        ],
    },
    Collection {
        name: "round-animals",
        pictures: &[
            "round-animals/bear",
            "round-animals/buffalo",
            "round-animals/chick",
            "round-animals/chicken",
            "round-animals/cow",
            "round-animals/crocodile",
            "round-animals/dog",
            "round-animals/duck",
            "round-animals/elephant",
            "round-animals/frog",
            "round-animals/giraffe",
            "round-animals/goat",
            "round-animals/gorilla",
            "round-animals/hippo",
            "round-animals/horse",
            "round-animals/monkey",
            "round-animals/moose",
            "round-animals/narwhal",
            "round-animals/owl",
            "round-animals/panda",
            "round-animals/parrot",
            "round-animals/penguin",
            "round-animals/pig",
            "round-animals/rabbit",
            "round-animals/rhino",
            "round-animals/sloth",
            "round-animals/snake",
            "round-animals/walrus",
            "round-animals/whale",
            "round-animals/zebra",
        ],
    },
    Collection {
        name: "emoji",
        pictures: &[
            "emoji/fox",
            "emoji/panda",
            "emoji/koala",
            "emoji/tiger-face",
            "emoji/lion",
            "emoji/grinning-cat",
            "emoji/dog-face",
            "emoji/rabbit-face",
            "emoji/frog",
            "emoji/owl",
            "emoji/penguin",
            "emoji/parrot",
            "emoji/octopus",
            "emoji/spouting-whale",
            "emoji/turtle",
            "emoji/hedgehog",
            "emoji/honeybee",
            "emoji/unicorn",
            "emoji/dragon-face",
            "emoji/sauropod",
            "emoji/robot",
            "emoji/alien",
            "emoji/ghost",
            "emoji/rocket",
            "emoji/ringed-planet",
            "emoji/mushroom",
            "emoji/cactus",
            "emoji/strawberry",
        ],
    },
    Collection {
        name: "prints",
        pictures: &[
            "prints/cockatoo",
            "prints/owl-on-bare-branch",
            "prints/roaring-tiger",
            "prints/tiger",
            "prints/rabbit",
            "prints/crow",
            "prints/crow-in-snow",
            "prints/macaw",
            "prints/monkey",
            "prints/hanging-monkey",
            "prints/mandarin-duck",
            "prints/night-heron",
            "prints/white-rooster",
            "prints/rooster",
            "prints/great-tit",
            "prints/owl-in-ginkgo",
            "prints/woodpecker",
            "prints/pigeon",
            "prints/kingfisher",
            "prints/hawk",
            "prints/goose",
            "prints/heron-in-snow",
            "prints/puppy",
            "prints/goldfish",
        ],
    },
];

/// The picture of the first profile of a console, until its player chooses one.
pub const DEFAULT: &str = "cubes/fox";

/// Where the picture called `name` is: its collection, by its place in
/// [`COLLECTIONS`], and its place there.
pub fn position(name: &str) -> Option<(usize, usize)> {
    COLLECTIONS
        .iter()
        .enumerate()
        .find_map(|(index, collection)| {
            let picture = collection
                .pictures
                .iter()
                .position(|&other| other == name)?;
            Some((index, picture))
        })
}

/// The file of the picture called `name`, in `assets/avatars/` or where the
/// image installs it.
pub fn file(name: &str) -> Option<PathBuf> {
    position(name).map(|_| format!("{name}.jpg").into())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    #[test]
    fn the_names_are_those_of_the_vendored_files() -> std::io::Result<()> {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/avatars");
        let mut collections = BTreeSet::new();
        for entry in directory.read_dir()? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                collections.insert(entry.file_name().to_string_lossy().into_owned());
            }
        }
        assert_eq!(
            collections,
            COLLECTIONS
                .map(|collection| collection.name.to_owned())
                .into()
        );
        for collection in COLLECTIONS {
            let mut files = BTreeSet::new();
            for entry in directory.join(collection.name).read_dir()? {
                let path = entry?.path();
                if path.extension().is_some_and(|extension| extension == "jpg") {
                    files.insert(path);
                }
            }
            let names: BTreeSet<_> = collection
                .pictures
                .iter()
                .filter_map(|name| Some(directory.join(file(name)?)))
                .collect();
            assert_eq!(
                names.len(),
                collection.pictures.len(),
                "a name is listed twice"
            );
            assert_eq!(names, files);
        }
        Ok(())
    }

    #[test]
    fn a_name_leads_to_its_collection_and_its_place() {
        assert_eq!(position("cubes/fox"), Some((0, 0)));
        assert_eq!(position("emoji/panda"), Some((5, 1)));
        assert_eq!(position("round-animals/panda"), Some((4, 19)));
    }

    #[test]
    fn an_unknown_picture_has_no_file() {
        for name in ["", "fox", "cubes/unknown", "../cubes/fox"] {
            assert_eq!(file(name), None, "{name}");
        }
    }

    #[test]
    fn the_default_picture_is_the_first_one() {
        assert_eq!(position(DEFAULT), Some((0, 0)));
    }
}
