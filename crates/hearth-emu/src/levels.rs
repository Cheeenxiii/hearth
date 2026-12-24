//! The size at which a core draws a 3D game
//! ([ADR 0048](../../../docs/adr/0048-what-a-machine-can-run.md)): the levels that the engine
//! manifest lists, each a whole number of times the console's own size, and the one a game
//! starts with.

use std::str::FromStr;

use hearth_engine::PictureSettings;

use crate::libretro::OptionOverride;
use crate::video::layout;

/// How many times the power that a level needs the GPU must have. The needs in the manifests
/// are estimates, and the same raw power is not the same speed from one GPU to the next.
const MARGIN: u64 = 4;

/// The raw power of the GPU, in billions of operations a second, if its driver tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuPower(pub Option<u32>);

impl FromStr for GpuPower {
    type Err = String;

    fn from_str(argument: &str) -> Result<GpuPower, String> {
        match argument {
            "unknown" => Ok(GpuPower(None)),
            number => number
                .parse()
                .map(|power| GpuPower(Some(power)))
                .map_err(|_| "expected a whole number or unknown".to_owned()),
        }
    }
}

/// The width and height of a screen of the console, in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl FromStr for Size {
    type Err = String;

    fn from_str(argument: &str) -> Result<Size, String> {
        let length = |text: &str| text.parse().ok().filter(|&length| length > 0);
        argument
            .split_once('x')
            .and_then(|(width, height)| {
                Some(Size {
                    width: length(width)?,
                    height: length(height)?,
                })
            })
            .ok_or_else(|| "expected <width>x<height>".to_owned())
    }
}

/// `--level <scale>:<key>=<value>`: the option that makes the core draw `scale` times the
/// console's pixels in both directions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Level {
    pub scale: u32,
    pub option: OptionOverride,
}

impl FromStr for Level {
    type Err = String;

    fn from_str(argument: &str) -> Result<Level, String> {
        let (scale, option) = argument
            .split_once(':')
            .and_then(|(scale, option)| Some((scale.parse().ok().filter(|&s| s > 0)?, option)))
            .ok_or("expected <scale>:<key>=<value>")?;
        Ok(Level {
            scale,
            option: option.parse()?,
        })
    }
}

/// A screen of the console and the window that shows it.
#[derive(Clone, Copy, Debug)]
pub struct Shown {
    pub screen: Size,
    /// Width and height of the window; zero when the compositor leaves them to the game.
    pub window: (u32, u32),
}

impl Shown {
    /// The smallest whole number of times the console's size that covers the drawn picture.
    fn covering(self, settings: PictureSettings) -> u32 {
        let Size { width, height } = self.screen;
        let aspect = width as f32 / height as f32;
        let picture = layout::picture(self.window, aspect, settings.fill_screen);
        picture
            .width
            .div_ceil(width)
            .max(picture.height.div_ceil(height))
            .max(1)
    }
}

/// The level a game starts with, when nothing was measured of it: the richest whose need
/// leaves the GPU a wide margin, and no richer than the smallest that covers the picture on
/// every screen. Without the GPU's power, the lightest. `pixel_power` is what a pixel takes,
/// in thousands of operations a second.
pub fn first<'a>(
    levels: &'a [Level],
    pixel_power: u32,
    gpu: GpuPower,
    shown: &[Shown],
    settings: PictureSettings,
) -> Option<&'a Level> {
    let covering = shown.iter().map(|shown| shown.covering(settings)).max()?;
    let ceiling = levels
        .iter()
        .map(|level| level.scale)
        .filter(|&scale| scale >= covering)
        .min()
        .unwrap_or(covering);
    let console: u64 = shown
        .iter()
        .map(|shown| u64::from(shown.screen.width) * u64::from(shown.screen.height))
        .sum();
    let fits = |level: &&Level| {
        let pixels = console * u64::from(level.scale).pow(2);
        let need = pixels * u64::from(pixel_power) * MARGIN;
        gpu.0
            .is_some_and(|power| need <= u64::from(power) * 1_000_000)
    };
    levels
        .iter()
        .filter(|level| level.scale <= ceiling)
        .filter(fits)
        .max_by_key(|level| level.scale)
        .or_else(|| levels.iter().min_by_key(|level| level.scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the manifests of the PSP and the Nintendo 3DS say.
    const PSP: Size = Size {
        width: 480,
        height: 272,
    };
    const PSP_PIXEL: u32 = 130;
    const N3DS: [Size; 2] = [
        Size {
            width: 400,
            height: 240,
        },
        Size {
            width: 320,
            height: 240,
        },
    ];
    const N3DS_PIXEL: u32 = 260;

    const HANDHELD: (u32, u32) = (1280, 800);
    const FULL_HD: (u32, u32) = (1920, 1080);
    const ULTRA_HD: (u32, u32) = (3840, 2160);

    const FIT: PictureSettings = PictureSettings {
        picture: hearth_engine::Picture::Sharp,
        surround: hearth_engine::Surround::Black,
        fill_screen: false,
    };

    fn levels(scales: impl IntoIterator<Item = u32>) -> Result<Vec<Level>, String> {
        scales
            .into_iter()
            .map(|scale| format!("{scale}:size={scale}").parse())
            .collect()
    }

    fn psp(gpu: Option<u32>, window: (u32, u32)) -> Result<Option<u32>, String> {
        let levels = levels(1..=8)?;
        let shown = [Shown {
            screen: PSP,
            window,
        }];
        Ok(first(&levels, PSP_PIXEL, GpuPower(gpu), &shown, FIT).map(|level| level.scale))
    }

    /// The powers read for a UHD Graphics 620, a Steam Deck and a Radeon RX 7600, from their
    /// specifications, and one below them all.
    #[test]
    fn a_stronger_gpu_starts_a_game_at_a_richer_level() -> Result<(), String> {
        for (gpu, handheld, television) in [(50, 1, 1), (441, 2, 2), (1638, 3, 4), (10_874, 3, 8)] {
            assert_eq!(psp(Some(gpu), HANDHELD)?, Some(handheld), "{gpu}");
            assert_eq!(psp(Some(gpu), ULTRA_HD)?, Some(television), "{gpu}");
        }
        Ok(())
    }

    #[test]
    fn without_the_gpu_s_power_a_game_starts_at_its_console_s_size() -> Result<(), String> {
        for window in [HANDHELD, FULL_HD, ULTRA_HD] {
            assert_eq!(psp(None, window)?, Some(1));
        }
        Ok(())
    }

    #[test]
    fn no_level_is_richer_than_the_picture_shows() -> Result<(), String> {
        let strongest = Some(u32::MAX);
        for (window, scale) in [
            ((480, 272), 1),
            ((481, 273), 2),
            (HANDHELD, 3),
            (FULL_HD, 4),
            (ULTRA_HD, 8),
            ((7680, 4320), 8),
            ((0, 0), 1),
        ] {
            assert_eq!(psp(strongest, window)?, Some(scale), "{window:?}");
        }
        // The smallest that covers it, where the levels skip some sizes.
        let levels = levels([1, 2, 4, 8])?;
        let shown = [Shown {
            screen: PSP,
            window: HANDHELD,
        }];
        let level = first(&levels, PSP_PIXEL, GpuPower(strongest), &shown, FIT);
        assert_eq!(level.map(|level| level.scale), Some(4));
        Ok(())
    }

    #[test]
    fn a_stretched_picture_is_covered_in_both_directions() -> Result<(), String> {
        let shown = Shown {
            screen: N3DS[1],
            window: (1920, 720),
        };
        assert_eq!(shown.covering(FIT), 3);
        let fill_screen = PictureSettings {
            fill_screen: true,
            ..FIT
        };
        assert_eq!(shown.covering(fill_screen), 6);
        Ok(())
    }

    #[test]
    fn two_screens_cost_both_and_the_larger_picture_decides() -> Result<(), String> {
        let levels = levels(1..=10)?;
        let on = |gpu, windows: [(u32, u32); 2]| {
            let shown = [0, 1].map(|index| Shown {
                screen: N3DS[index],
                window: windows[index],
            });
            first(&levels, N3DS_PIXEL, GpuPower(Some(gpu)), &shown, FIT).map(|level| level.scale)
        };
        assert_eq!(on(u32::MAX, [(640, 800), (640, 800)]), Some(2));
        assert_eq!(on(u32::MAX, [FULL_HD, HANDHELD]), Some(5));
        // 172800 pixels at four times the need of 260 thousand each take 180 billion.
        assert_eq!(on(4 * 180, [FULL_HD, HANDHELD]), Some(2));
        assert_eq!(on(4 * 179, [FULL_HD, HANDHELD]), Some(1));
        Ok(())
    }

    #[test]
    fn arguments_are_read_as_the_manifest_writes_them() {
        assert_eq!("1638".parse(), Ok(GpuPower(Some(1638))));
        assert_eq!("unknown".parse(), Ok(GpuPower(None)));
        assert!("-1".parse::<GpuPower>().is_err());
        assert_eq!("480x272".parse(), Ok(PSP));
        for size in ["480", "0x272", "480x", "480x272x1"] {
            assert!(size.parse::<Size>().is_err(), "{size}");
        }
        let level = "2:a=b:c".parse::<Level>();
        assert_eq!(
            level,
            "a=b:c".parse().map(|option| Level { scale: 2, option })
        );
        for level in ["a=b", "0:a=b", "x:a=b", "2:a"] {
            assert!(level.parse::<Level>().is_err(), "{level}");
        }
    }
}
