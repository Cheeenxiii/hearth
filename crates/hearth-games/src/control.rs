//! `org.hearth.Game1`, served by the engine on its unit's control socket.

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

    #[zbus(property)]
    fn set_button_labels(&self, value: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn set_confirm_button(&self, value: &str) -> zbus::Result<()>;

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

#[cfg(test)]
mod tests {
    use super::*;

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
