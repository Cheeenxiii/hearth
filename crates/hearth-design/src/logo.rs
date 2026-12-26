//! Hearth's logo: the name, whose H is an arch with a flame in it, in the units of
//! its files, where the H is [`HEIGHT`] high.

use std::fmt::Write;

use crate::svg::{attribute, element};

/// The height of the H in every file.
pub const HEIGHT: f64 = 1000.0;

/// An optical size of the logo: its strokes are heavier as it gets smaller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Size {
    Large,
    Medium,
    Small,
}

impl Size {
    /// The size for an H of `pixels`.
    pub fn of(pixels: f64) -> Size {
        if pixels >= 96.0 {
            Size::Large
        } else if pixels >= 40.0 {
            Size::Medium
        } else {
            Size::Small
        }
    }

    fn file(self) -> &'static str {
        match self {
            Size::Large => include_str!("../assets/logo/large.svg"),
            Size::Medium => include_str!("../assets/logo/medium.svg"),
            Size::Small => include_str!("../assets/logo/small.svg"),
        }
    }
}

/// The SVG path data of `part`: `arch`, `letters`, `flame` or `embers`.
pub fn path(size: Size, part: &str) -> Option<&'static str> {
    attribute(element(size.file(), part)?, "d")
}

/// The colour of the flame, which no other element of the interface has.
pub fn flame_color() -> Option<&'static str> {
    attribute(element(Size::Large.file(), "flame")?, "fill")
}

/// The width of the name.
pub fn width(size: Size) -> Option<f64> {
    let mut view_box = attribute(size.file(), "viewBox")?.split(' ');
    view_box.nth(2)?.parse().ok()
}

/// Where the middle of the arch is, across: that of the flame at rest.
pub fn middle(size: Size) -> Option<f64> {
    let (left, right) = sides(&points(path(size, "flame")?)?);
    Some(f64::midpoint(left, right))
}

/// How the flame stands at a moment.
#[derive(Clone, Copy, Debug)]
pub struct Flame {
    /// From 0, as it burns, to 1, its embers.
    pub low: f64,
    /// How much its tongues move, from 0 to 1.
    pub life: f64,
    /// Where they are in their movement, in seconds.
    pub time: f64,
}

/// The SVG path data of the flame as it stands. Its foot never leaves the hearth.
pub fn flame(size: Size, flame: Flame) -> Option<String> {
    let burning = path(size, "flame")?;
    let (burns, embers) = (points(burning)?, points(path(size, "embers")?)?);
    let (left, right) = sides(&burns);
    let top = burns.iter().map(|(_, y)| *y).fold(f64::MAX, f64::min);
    let middle = f64::midpoint(left, right);
    let (half, height) = ((right - left) / 2.0, HEIGHT - top);

    let Flame { low, life, time } = flame;
    let wave = |speed: f64, start: f64| (time * speed + start).sin();
    let mut moved = burns.iter().zip(&embers).map(|(burn, ember)| {
        let (across, up) = ((burn.0 - middle) / half, (HEIGHT - burn.1) / height);
        // Of the two tongues, the small one is on the right and quicker.
        let (sway, lift) = if across > 0.36 && up > 0.4 {
            (
                0.135 * wave(7.7, 0.5),
                0.12 * wave(10.3, 2.0) + 0.067 * wave(17.1, 0.0),
            )
        } else {
            (
                0.13 * wave(6.3, 0.0) + 0.05 * wave(12.1, 1.0),
                0.045 * wave(8.1, 0.0) + 0.025 * wave(14.7, 1.0),
            )
        };
        let reach = life * ((up - 0.45) / 0.55).max(0.0);
        (
            burn.0 + (ember.0 - burn.0) * low + reach * sway * half,
            burn.1 + (ember.1 - burn.1) * low - reach * lift * height,
        )
    });

    let mut path = String::new();
    for command in burning.chars().filter(char::is_ascii_alphabetic) {
        path.push(command);
        for index in 0..arguments(command)? {
            let (x, y) = moved.next()?;
            let space = if index == 0 { "" } else { " " };
            write!(path, "{space}{x:.1} {y:.1}").ok()?;
        }
    }
    Some(path)
}

/// How many points a command of the files takes.
fn arguments(command: char) -> Option<usize> {
    match command {
        'M' | 'L' => Some(1),
        'C' => Some(3),
        'Z' => Some(0),
        _ => None,
    }
}

/// The least and the greatest distance across of the points.
fn sides(points: &[(f64, f64)]) -> (f64, f64) {
    points
        .iter()
        .fold((f64::MAX, f64::MIN), |(left, right), (x, _)| {
            (left.min(*x), right.max(*x))
        })
}

fn points(path: &str) -> Option<Vec<(f64, f64)>> {
    let numbers = path
        .split(|c: char| c == ' ' || c.is_ascii_alphabetic())
        .filter(|number| !number.is_empty())
        .map(|number| number.parse().ok())
        .collect::<Option<Vec<f64>>>()?;
    Some(numbers.chunks_exact(2).map(|p| (p[0], p[1])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [Size; 3] = [Size::Large, Size::Medium, Size::Small];

    #[test]
    fn every_size_has_every_part() {
        for size in SIZES {
            for part in ["arch", "letters", "flame", "embers"] {
                assert!(path(size, part).is_some(), "{part} of {size:?}");
            }
            assert!(width(size).is_some_and(|width| width > 4.0 * HEIGHT));
        }
        assert_eq!(flame_color(), Some("#ff7a33"));
    }

    #[test]
    fn a_still_flame_is_the_drawing_and_low_the_embers() {
        let points = |path: &str| points(path).unwrap_or_default();
        for size in SIZES {
            for (low, part) in [(0.0, "flame"), (1.0, "embers")] {
                let still = flame(
                    size,
                    Flame {
                        low,
                        life: 0.0,
                        time: 3.0,
                    },
                );
                let drawn = path(size, part).map(points).unwrap_or_default();
                assert_eq!(still.as_deref().map(points), Some(drawn), "{size:?}");
            }
        }
    }

    #[test]
    fn a_living_flame_stays_in_its_arch() {
        // The arch's posts and crown, from `large.svg`.
        for step in 0..600 {
            let time = f64::from(step) / 60.0;
            let moment = Flame {
                low: 0.0,
                life: 1.0,
                time,
            };
            let path = flame(Size::Large, moment).unwrap_or_default();
            for (x, y) in points(&path).unwrap_or_default() {
                assert!((134.0..=674.0).contains(&x), "{x} at {time}");
                assert!((420.0..=HEIGHT).contains(&y), "{y} at {time}");
            }
        }
    }

    #[test]
    fn the_strokes_get_heavier_as_the_logo_gets_smaller() {
        assert_eq!(Size::of(150.0), Size::Large);
        assert_eq!(Size::of(52.0), Size::Medium);
        assert_eq!(Size::of(24.0), Size::Small);
    }
}
