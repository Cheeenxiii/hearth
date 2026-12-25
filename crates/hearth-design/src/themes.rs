//! What a player can have behind Home (`assets/themes/`).

use std::path::PathBuf;

/// What is behind Home for the profiles that chose it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// A profile stores it, so a theme that has shipped is never renamed.
    pub name: &'static str,
    /// The opacity of its picture over the background of the screens, low enough
    /// for the text over it to be read; none for the background alone.
    pub picture: Option<f64>,
}

impl Theme {
    const fn new(name: &'static str, opacity: f64) -> Self {
        Self {
            name,
            picture: Some(opacity),
        }
    }

    /// The file of its picture, in `assets/themes/` or where the image installs it.
    pub fn file(&self) -> Option<PathBuf> {
        self.picture.map(|_| format!("{}.jpg", self.name).into())
    }
}

/// The themes, in the order they show. The first one is that of a profile whose
/// player chose none.
pub const THEMES: [Theme; 13] = [
    Theme {
        name: "graphite",
        picture: None,
    },
    Theme::new("ribbons", 0.6),
    Theme::new("canyon", 0.55),
    Theme::new("coast", 0.7),
    Theme::new("forest", 0.65),
    Theme::new("meteors", 0.6),
    Theme::new("stardust", 0.75),
    Theme::new("river", 0.55),
    Theme::new("honeycomb", 0.55),
    Theme::new("mountain", 0.45),
    Theme::new("nebula", 0.35),
    Theme::new("city-lights", 0.4),
    Theme::new("great-wave", 0.4),
];

/// The place in [`THEMES`] of the theme called `name`; the first one's for a
/// name that is not there.
pub fn position(name: &str) -> usize {
    THEMES
        .iter()
        .position(|theme| theme.name == name)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    #[test]
    fn the_pictures_are_the_vendored_files() -> std::io::Result<()> {
        let mut files = BTreeSet::new();
        for entry in Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/themes")
            .read_dir()?
        {
            let file = PathBuf::from(entry?.file_name());
            if file.extension().is_some_and(|extension| extension == "jpg") {
                files.insert(file);
            }
        }
        let named: Vec<_> = THEMES.iter().filter_map(Theme::file).collect();
        assert_eq!(named.iter().cloned().collect::<BTreeSet<_>>(), files);
        assert_eq!(named.len(), files.len(), "a name is listed twice");
        Ok(())
    }

    #[test]
    fn an_unknown_theme_is_the_first_one() {
        assert_eq!(position("canyon"), 2);
        for name in ["", "unknown", "../canyon"] {
            assert_eq!(position(name), 0, "{name}");
        }
        assert_eq!(THEMES[0].file(), None);
    }
}
