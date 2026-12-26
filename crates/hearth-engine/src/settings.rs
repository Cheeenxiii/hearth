//! The shell's settings, as engines take them.

use clap::ValueEnum;

/// How the game's pixels are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Picture {
    /// Sharp-bilinear: each source pixel stays a solid block.
    #[default]
    Sharp,
    /// Plain bilinear.
    Soft,
    /// The screen the game's system was made for.
    Original,
}

impl Picture {
    pub fn as_str(self) -> &'static str {
        match self {
            Picture::Sharp => "sharp",
            Picture::Soft => "soft",
            Picture::Original => "original",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Picture> {
        Picture::from_str(value, false).ok()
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

    pub(crate) fn parse(value: &str) -> Option<Surround> {
        Surround::from_str(value, false).ok()
    }
}

/// The three options; their defaults are those of the design.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PictureSettings {
    pub picture: Picture,
    pub surround: Surround,
    /// Whether the picture is stretched to the whole toplevel.
    pub fill_screen: bool,
}

/// What the buttons of the controller last used are marked with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum ButtonLabels {
    /// Not known: buttons are named by their position.
    #[default]
    Position,
    Xbox,
    Playstation,
    Nintendo,
}

impl ButtonLabels {
    pub fn as_str(self) -> &'static str {
        match self {
            ButtonLabels::Position => "position",
            ButtonLabels::Xbox => "xbox",
            ButtonLabels::Playstation => "playstation",
            ButtonLabels::Nintendo => "nintendo",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<ButtonLabels> {
        ButtonLabels::from_str(value, false).ok()
    }
}

/// The button of that controller that the player presses to confirm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum ConfirmButton {
    #[default]
    Bottom,
    Right,
}

impl ConfirmButton {
    pub fn as_str(self) -> &'static str {
        match self {
            ConfirmButton::Bottom => "bottom",
            ConfirmButton::Right => "right",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<ConfirmButton> {
        ConfirmButton::from_str(value, false).ok()
    }
}

/// What an app says of the buttons in its hints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControllerHints {
    pub button_labels: ButtonLabels,
    pub confirm_button: ConfirmButton,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for value in [Picture::Sharp, Picture::Soft, Picture::Original] {
            assert_eq!(Picture::parse(value.as_str()), Some(value));
        }
        for value in [Surround::Black, Surround::Blurred] {
            assert_eq!(Surround::parse(value.as_str()), Some(value));
        }
        for value in ButtonLabels::value_variants() {
            assert_eq!(ButtonLabels::parse(value.as_str()), Some(*value));
        }
        for value in ConfirmButton::value_variants() {
            assert_eq!(ConfirmButton::parse(value.as_str()), Some(*value));
        }
    }

    #[test]
    fn other_names_are_refused() {
        assert_eq!(Picture::parse("Sharp"), None);
        assert_eq!(Picture::parse(""), None);
        assert_eq!(Surround::parse("blur"), None);
    }
}
