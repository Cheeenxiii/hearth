//! The covers of games that are not in the library: those found on USB drives
//! and those being transferred. The views name them by their address.

use std::sync::{Arc, OnceLock};

use hearth_library::{Library, TransferId};
use tracing::error;

use crate::importer::Finds;
use crate::state::ScanId;

/// Where the views find the cover of the game at `position` in `scan`.
pub fn of_find(scan: ScanId, position: usize) -> String {
    format!("image://cover/drive/{}/{position}", scan.0)
}

/// Where they find that of the recipe at `position` in `scan`.
pub fn of_recipe(scan: ScanId, position: usize) -> String {
    format!("image://cover/recipe/{}/{position}", scan.0)
}

/// Where they find that of a transfer.
pub fn of_transfer(id: TransferId) -> String {
    format!("image://cover/transfer/{id}")
}

#[derive(Clone, Default)]
pub struct Covers {
    finds: Finds,
    library: Arc<OnceLock<Arc<Library>>>,
}

impl Covers {
    pub fn new(finds: Finds) -> Self {
        Self {
            finds,
            library: Arc::default(),
        }
    }

    /// The library is open: the transfers it keeps have their covers.
    pub fn open(&self, library: Arc<Library>) {
        self.library.get_or_init(|| library);
    }

    /// The image file of the cover `id`, the address without its scheme; empty
    /// without one.
    pub fn file(&self, id: &str) -> Vec<u8> {
        self.read(id).unwrap_or_default()
    }

    fn read(&self, id: &str) -> Option<Vec<u8>> {
        let mut parts = id.split('/');
        match (parts.next()?, parts.next()?) {
            (kind @ ("drive" | "recipe"), scan) => {
                let position = parts.next()?.parse().ok()?;
                let scan = ScanId(scan.parse().ok()?);
                if kind == "drive" {
                    self.finds.cover(scan, position)
                } else {
                    self.finds.recipe_cover(scan, position)
                }
            }
            ("transfer", id) => self
                .library
                .get()?
                .transfer_cover(id.parse().ok()?)
                .inspect_err(|error| error!(%error, "cannot read the cover of a transfer"))
                .ok()?,
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use hearth_library::{Carrier, DISC_READER, Place, TransferRequest};

    use super::*;

    #[test]
    fn a_transfer_shows_its_cover() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let library = Arc::new(Library::open(
            &dir.path().join("library"),
            &dir.path().join("catalog"),
            Path::new(DISC_READER),
        )?);
        let transfer = library
            .add_transfer(
                &TransferRequest {
                    title: "A game".to_owned(),
                    cover: Some(vec![1, 2, 3]),
                    origin: "A catalogue".to_owned(),
                    subject: String::new(),
                    carrier: Carrier::Network,
                    resumable: true,
                    place: Place::Console,
                    size: 10,
                    room: 10,
                    hold: None,
                },
                &[],
            )?
            .ok_or("no room")?;
        let address = of_transfer(transfer.id);
        let id = address
            .strip_prefix("image://cover/")
            .ok_or("another scheme")?;
        let covers = Covers::default();
        assert!(covers.file(id).is_empty(), "the library is not open");
        covers.open(library);
        assert_eq!(covers.file(id), [1, 2, 3]);
        assert!(covers.file("drive/1/0").is_empty());
        assert!(covers.file("transfer").is_empty());
        Ok(())
    }
}
