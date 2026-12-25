//! `org.hearth.Game1`, served by the engine on its unit's control socket.

use std::collections::HashSet;

use zbus::proxy;

/// The connection is peer-to-peer, where names mean nothing, but a proxy needs a
/// destination: the interface name serves.
#[proxy(
    interface = "org.hearth.Game1",
    default_service = "org.hearth.Game1",
    default_path = "/org/hearth/Game1"
)]
pub(crate) trait Game1 {
    fn pause(&self) -> zbus::Result<()>;

    fn resume(&self) -> zbus::Result<()>;

    /// `running` or `paused`.
    #[zbus(property)]
    fn state(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn play_time(&self) -> zbus::Result<u64>;

    #[zbus(property)]
    fn save_error(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn set_picture(&self, value: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn set_surround(&self, value: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn set_fill_screen(&self, value: bool) -> zbus::Result<()>;

    #[zbus(property)]
    fn set_vibration(&self, value: bool) -> zbus::Result<()>;

    #[zbus(property(emits_changed_signal = "const"))]
    fn discs(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn disc(&self) -> zbus::Result<u32>;

    #[zbus(property)]
    fn set_disc(&self, value: u32) -> zbus::Result<()>;

    #[zbus(property)]
    fn disc_error(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn speed(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn set_console_busy(&self, value: bool) -> zbus::Result<()>;

    #[zbus(property)]
    fn unlocked(&self) -> zbus::Result<Vec<(u32, u64)>>;

    #[zbus(property)]
    fn progress(&self) -> zbus::Result<Vec<(u32, u32, u32)>>;
}

/// Whether the console keeps up with a game, by the last times that it was played.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Speed {
    InTime,
    Slow,
}

impl Speed {
    /// Reads the `Speed` property: `None` while the engine cannot tell.
    pub(crate) fn from_property(value: &str) -> Option<Self> {
        match value {
            "in-time" => Some(Self::InTime),
            "slow" => Some(Self::Slow),
            _ => None,
        }
    }
}

/// Why the engine's last attempt to write the game's save failed. The game keeps running
/// and the engine retries at its next write and every few seconds.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SaveError {
    /// No room left on the storage, or the quota used up.
    NoSpace,
    /// Any other cause.
    Failed,
}

impl SaveError {
    /// Reads the `SaveError` property: `None` while every save so far is on the storage. A
    /// value this library does not know still means the save is not on the storage.
    pub(crate) fn from_property(value: &str) -> Option<Self> {
        match value {
            "" => None,
            "no-space" => Some(Self::NoSpace),
            _ => Some(Self::Failed),
        }
    }
}

/// The disc drive of the console of an open game.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DiscDrive {
    /// How many discs the game has; 0 or 1 when there is none to change to.
    pub discs: u32,
    /// The disc in the drive, or going in, from 1.
    pub disc: u32,
    /// The last change failed.
    pub failed: bool,
}

/// How many achievements of a game are believed: the engine may be one that a player brought.
const MOST_ACHIEVEMENTS: usize = 4096;

/// An achievement that was unlocked since the game started.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Unlocked {
    /// The id that the watch list of the launch gave it.
    pub id: u32,
    /// In seconds since 1 January 1970, by the console's clock.
    pub at: u64,
}

impl Unlocked {
    /// Reads the `Unlocked` property at `now`, in seconds since 1970: each id once, and none
    /// unlocked later than that.
    pub(crate) fn from_property(value: &[(u32, u64)], now: u64) -> Vec<Self> {
        let mut seen = HashSet::new();
        value
            .iter()
            .take(MOST_ACHIEVEMENTS)
            .filter(|&&(id, _)| id != 0 && seen.insert(id))
            .map(|&(id, at)| Self {
                id,
                at: at.min(now),
            })
            .collect()
    }
}

/// How far the player is in an achievement that counts something.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AchievementProgress {
    /// The id that the watch list of the launch gave it.
    pub id: u32,
    /// The count, from 1 to `target`.
    pub value: u32,
    /// What it takes to unlock it.
    pub target: u32,
}

impl AchievementProgress {
    /// Reads the `Progress` property: each id once, without those that count nothing.
    pub(crate) fn from_property(value: &[(u32, u32, u32)]) -> Vec<Self> {
        let mut seen = HashSet::new();
        value
            .iter()
            .take(MOST_ACHIEVEMENTS)
            .filter(|&&(id, value, target)| id != 0 && value != 0 && target != 0 && seen.insert(id))
            .map(|&(id, value, target)| Self {
                id,
                value: value.min(target),
                target,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlocks_are_bounded() {
        let read = Unlocked::from_property(&[(7, 10), (0, 10), (3, u64::MAX), (7, 20)], 100);
        let expected = [Unlocked { id: 7, at: 10 }, Unlocked { id: 3, at: 100 }];
        assert_eq!(read, expected);
        let many: Vec<_> = (1..=2 * MOST_ACHIEVEMENTS as u32)
            .map(|id| (id, 1))
            .collect();
        assert_eq!(Unlocked::from_property(&many, 100).len(), MOST_ACHIEVEMENTS);
    }

    #[test]
    fn progress_is_bounded() {
        let read = AchievementProgress::from_property(&[
            (7, 37, 100),
            (0, 1, 2),
            (2, 0, 5),
            (3, 1, 0),
            (4, 9, 5),
            (7, 38, 100),
        ]);
        let progress = |id, value, target| AchievementProgress { id, value, target };
        assert_eq!(read, [progress(7, 37, 100), progress(4, 5, 5)]);
        let many: Vec<_> = (1..=2 * MOST_ACHIEVEMENTS as u32)
            .map(|id| (id, 1, 2))
            .collect();
        let read = AchievementProgress::from_property(&many);
        assert_eq!(read.len(), MOST_ACHIEVEMENTS);
    }

    #[test]
    fn reads_the_speed_property() {
        assert_eq!(Speed::from_property(""), None);
        assert_eq!(Speed::from_property("in-time"), Some(Speed::InTime));
        assert_eq!(Speed::from_property("slow"), Some(Speed::Slow));
    }

    #[test]
    fn reads_the_save_error_property() {
        assert_eq!(SaveError::from_property(""), None);
        assert_eq!(
            SaveError::from_property("no-space"),
            Some(SaveError::NoSpace)
        );
        assert_eq!(SaveError::from_property("failed"), Some(SaveError::Failed));
        assert_eq!(
            SaveError::from_property("read-only"),
            Some(SaveError::Failed)
        );
    }
}
