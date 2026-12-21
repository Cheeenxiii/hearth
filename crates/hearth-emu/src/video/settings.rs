//! The picture options of the shell's settings, as the engine takes them.

use clap::ValueEnum;

/// How the picture is filtered when it is scaled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Sharpness {
    /// Sharp-bilinear: each source pixel stays a solid block.
    #[default]
    Sharp,
    /// Plain bilinear.
    Soft,
}

impl Sharpness {
    pub fn as_str(self) -> &'static str {
        match self {
            Sharpness::Sharp => "sharp",
            Sharpness::Soft => "soft",
        }
    }

    pub fn parse(value: &str) -> Option<Sharpness> {
        Sharpness::from_str(value, false).ok()
    }
}

/// What fills the screen around the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Surround {
    #[default]
    Black,
    /// The game's own frame, blurred and darkened.
    Blurred,
}

impl Surround {
    pub fn as_str(self) -> &'static str {
        match self {
            Surround::Black => "black",
            Surround::Blurred => "blurred",
        }
    }

    pub fn parse(value: &str) -> Option<Surround> {
        Surround::from_str(value, false).ok()
    }
}

/// The three options; their defaults are those of the design.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PictureSettings {
    pub sharpness: Sharpness,
    pub surround: Surround,
    /// Whether the picture is stretched to the whole toplevel.
    pub fill_screen: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for value in [Sharpness::Sharp, Sharpness::Soft] {
            assert_eq!(Sharpness::parse(value.as_str()), Some(value));
        }
        for value in [Surround::Black, Surround::Blurred] {
            assert_eq!(Surround::parse(value.as_str()), Some(value));
        }
    }

    #[test]
    fn other_names_are_refused() {
        assert_eq!(Sharpness::parse("Sharp"), None);
        assert_eq!(Sharpness::parse(""), None);
        assert_eq!(Surround::parse("blur"), None);
    }
}
