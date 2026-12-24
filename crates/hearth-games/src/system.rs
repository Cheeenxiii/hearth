//! The systems that games were made for.

use std::fmt;
use std::str::FromStr;

/// A system games are made for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SystemId {
    Gba,
    Gb,
    Gbc,
    Nes,
    Snes,
    Md,
    Ps1,
    Nds,
    N3ds,
    Psp,
    /// Windows games.
    Pc,
    /// Native games and apps, installed from recipes.
    Native,
    /// A system that Hearth does not know and a player engine declares.
    Declared(DeclaredSystem),
}

impl SystemId {
    /// The systems that Hearth knows.
    pub const ALL: [Self; 12] = [
        Self::Gba,
        Self::Gb,
        Self::Gbc,
        Self::Nes,
        Self::Snes,
        Self::Md,
        Self::Ps1,
        Self::Nds,
        Self::N3ds,
        Self::Psp,
        Self::Pc,
        Self::Native,
    ];

    /// The id used in manifests and in the `{system}` placeholder.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Gba => "gba",
            Self::Gb => "gb",
            Self::Gbc => "gbc",
            Self::Nes => "nes",
            Self::Snes => "snes",
            Self::Md => "md",
            Self::Ps1 => "ps1",
            Self::Nds => "nds",
            Self::N3ds => "3ds",
            Self::Psp => "psp",
            Self::Pc => "pc",
            Self::Native => "native",
            Self::Declared(system) => system.as_str(),
        }
    }

    pub fn is_declared(self) -> bool {
        matches!(self, Self::Declared(_))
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
            .or_else(|| DeclaredSystem::parse(s).map(Self::Declared))
            .ok_or_else(|| UnknownSystem(s.to_owned()))
    }
}

/// The start of the id of every declared system, and of none that Hearth knows.
const DECLARED_PREFIX: &str = "x-";

/// Longest id of a declared system, in bytes.
const DECLARED_LIMIT: usize = 32;

/// The id of a system that a player engine declares: `x-`, then lowercase letters, digits and
/// `-`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeclaredSystem {
    /// ASCII, followed by zeros.
    id: [u8; DECLARED_LIMIT],
    length: usize,
}

impl DeclaredSystem {
    fn parse(id: &str) -> Option<Self> {
        let is_valid = |byte: u8| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-');
        let name = id.strip_prefix(DECLARED_PREFIX)?;
        if name.is_empty() || !name.bytes().all(is_valid) {
            return None;
        }
        let mut bytes = [0; DECLARED_LIMIT];
        bytes.get_mut(..id.len())?.copy_from_slice(id.as_bytes());
        Some(Self {
            id: bytes,
            length: id.len(),
        })
    }

    fn as_str(&self) -> &str {
        str::from_utf8(&self.id[..self.length]).unwrap_or_default()
    }
}

impl fmt::Debug for DeclaredSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DeclaredSystem({})", self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ids_round_trip() -> Result<(), UnknownSystem> {
        let expected = [
            "gba", "gb", "gbc", "nes", "snes", "md", "ps1", "nds", "3ds", "psp", "pc", "native",
        ];
        assert_eq!(
            SystemId::ALL.map(|system| system.to_string()),
            expected.map(str::to_owned)
        );
        for system in SystemId::ALL {
            assert_eq!(system.as_str().parse::<SystemId>()?, system);
            assert!(!system.is_declared());
        }
        Ok(())
    }

    #[test]
    fn declared_ids_round_trip() -> Result<(), UnknownSystem> {
        let longest = format!("x-{}", "a".repeat(30));
        for id in ["x-example", "x-2", longest.as_str()] {
            let system: SystemId = id.parse()?;
            assert!(system.is_declared());
            assert_eq!(system.to_string(), id);
        }
        Ok(())
    }

    #[test]
    fn other_ids_are_unknown() {
        let too_long = format!("x-{}", "a".repeat(31));
        for id in [
            "", "GBA", "saturn", "x", "x-", "X-a", "x-A", "x-a b", "x-é", &too_long,
        ] {
            assert_eq!(
                id.parse::<SystemId>(),
                Err(UnknownSystem(id.to_owned())),
                "{id:?}"
            );
        }
    }
}
