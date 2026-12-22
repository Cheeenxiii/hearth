//! What errors on the bus mean, whichever the service.

use zbus::fdo;

/// Whether the object called is gone.
pub fn is_gone(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::FDO(error) if matches!(
        **error,
        fdo::Error::UnknownObject(_) | fdo::Error::UnknownMethod(_) | fdo::Error::UnknownInterface(_)
    ))
}
