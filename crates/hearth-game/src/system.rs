//! The systems whose games Hearth runs.

use std::fmt;
use std::str::FromStr;

/// A system Hearth runs games for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SystemId {
    Gba,
    Gb,
    Gbc,
    Nes,
    Snes,
    Md,
    /// Master System.
    Sms,
    /// Game Gear.
    Gg,
    Ps1,
    Nds,
    N3ds,
    Psp,
    /// Windows games.
    Pc,
    /// Native games and apps, installed from recipes.
    Native,
}

impl SystemId {
    pub const ALL: [Self; 14] = [
        Self::Gba,
        Self::Gb,
        Self::Gbc,
        Self::Nes,
        Self::Snes,
        Self::Md,
        Self::Sms,
        Self::Gg,
        Self::Ps1,
        Self::Nds,
        Self::N3ds,
        Self::Psp,
        Self::Pc,
        Self::Native,
    ];

    /// The id used in manifests and in the `{system}` placeholder.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gba => "gba",
            Self::Gb => "gb",
            Self::Gbc => "gbc",
            Self::Nes => "nes",
            Self::Snes => "snes",
            Self::Md => "md",
            Self::Sms => "sms",
            Self::Gg => "gg",
            Self::Ps1 => "ps1",
            Self::Nds => "nds",
            Self::N3ds => "3ds",
            Self::Psp => "psp",
            Self::Pc => "pc",
            Self::Native => "native",
        }
    }
}

impl fmt::Display for SystemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("unknown system id {0:?}")]
pub struct UnknownSystem(pub String);

impl FromStr for SystemId {
    type Err = UnknownSystem;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|system| system.as_str() == s)
            .ok_or_else(|| UnknownSystem(s.to_owned()))
    }
}
