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

#[cfg(test)]
mod tests {
    use super::*;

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
