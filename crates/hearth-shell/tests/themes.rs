//! `textPrimary`, the one colour of the text over the picture of a theme, can be
//! read on every picture.

use std::error::Error;
use std::path::Path;

use cxx_qt_lib::{QColor, QImage, TransformationMode};
use hearth_design::themes::THEMES;

const ASSETS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../hearth-design/assets/themes"
);
const TOKENS: &str = include_str!("../../hearth-design/qml/Tokens.qml");
/// WCAG 2, level AA.
const LEAST_CONTRAST: f64 = 4.5;
/// The pictures are measured at this height, where a pixel is as wide as the
/// stroke of a letter.
const HEIGHT: i32 = 270;

type Colour = [f64; 3];

/// The value of a colour of the design system.
fn token(name: &str) -> Result<Colour, Box<dyn Error>> {
    let start = format!("readonly property color {name}: \"#");
    let hex = TOKENS
        .lines()
        .find_map(|line| line.trim().strip_prefix(&start)?.strip_suffix('"'))
        .ok_or_else(|| format!("Tokens.qml has no value for {name}"))?;
    let mut colour = Colour::default();
    for (channel, value) in colour.iter_mut().enumerate() {
        let digits = hex
            .get(2 * channel..2 * channel + 2)
            .ok_or("a short colour")?;
        *value = f64::from(u8::from_str_radix(digits, 16)?) / 255.0;
    }
    Ok(colour)
}

fn luminance(colour: Colour) -> f64 {
    let [red, green, blue] = colour.map(|channel| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

#[test]
fn text_is_readable_on_the_brightest_place_of_each_picture() -> Result<(), Box<dyn Error>> {
    let (ground, text) = (token("bgBase")?, luminance(token("textPrimary")?));
    for theme in &THEMES {
        let Some((file, opacity)) = theme.file().zip(theme.picture) else {
            continue;
        };
        let bytes = std::fs::read(Path::new(ASSETS).join(&file))?;
        let picture = QImage::from_data(&bytes, Some("JPG")).ok_or("not a picture")?;
        let small = picture.scaled_to_height(HEIGHT, TransformationMode::SmoothTransformation);
        let over = |pixel: QColor| {
            let channels = [pixel.red_f(), pixel.green_f(), pixel.blue_f()].map(f64::from);
            std::array::from_fn(|i| ground[i] + (channels[i] - ground[i]) * opacity)
        };
        let brightest = (0..small.height())
            .flat_map(|y| (0..small.width()).map(move |x| (x, y)))
            .map(|(x, y)| luminance(over(small.pixel_color(x, y))))
            .fold(0.0, f64::max);
        let contrast = (text + 0.05) / (brightest + 0.05);
        assert!(contrast >= LEAST_CONTRAST, "{}: {contrast:.2}", theme.name);
    }
    Ok(())
}
