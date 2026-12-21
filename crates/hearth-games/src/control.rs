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

    #[zbus(property)]
    fn play_time(&self) -> zbus::Result<u64>;
}
