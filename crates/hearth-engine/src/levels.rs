//! The levels at which an engine can draw a game, and what is remembered of the games played, which
//! gives the level of the next start of one
//! ([ADR 0048](../../../docs/adr/0048-what-a-machine-can-run.md)). What a level is and how play is
//! measured are the engine's own.

mod memory;
mod record;

use std::str::FromStr;

pub use self::memory::{Machine, Memory};
pub use self::record::{Games, Play};

/// How large a level draws, in both directions: of two levels, the one with twice the scale has
/// four times the pixels.
pub type Scale = u32;

/// How many times the power that a picture needs the GPU must have. The needs in the manifests
/// are estimates, and the same raw power is not the same speed from one GPU to the next.
const MARGIN: u64 = 4;

/// How a stretch of play went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stretch {
    /// In time, and the GPU would draw the next level in time too.
    Spare,
    Steady,
    /// Late because of the GPU.
    GpuLate,
    /// Late because of something else, which no level makes up for.
    Late,
}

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

impl GpuPower {
    /// Whether the GPU is known to draw pictures of `pixels` with a wide margin, when each pixel
    /// takes `pixel_power` thousands of operations a second.
    pub fn draws(self, pixels: u64, pixel_power: u32) -> bool {
        let need = pixels * u64::from(pixel_power) * MARGIN;
        self.0
            .is_some_and(|power| need <= u64::from(power) * 1_000_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_power_is_a_whole_number_or_unknown() {
        assert_eq!("1638".parse(), Ok(GpuPower(Some(1638))));
        assert_eq!("unknown".parse(), Ok(GpuPower(None)));
        assert!("-1".parse::<GpuPower>().is_err());
    }
}
