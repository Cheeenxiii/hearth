//! What tells the saves of a game apart, and which of two is the newer
//! ([ADR 0046](../../../docs/adr/0046-saves-and-profiles-across-consoles.md)).
//!
//! A save is the content of a directory, with a [`Record`] that says which revision it is
//! and which ones it comes from. Consoles and the home service share this crate, so that
//! they give the same answer about the same two saves. It decides, and reads and writes the
//! record: who keeps a save, and how one takes the place of another, is for its user.

mod contents;
mod hexadecimal;
mod history;
mod record;
mod revision;
mod shared;

pub use contents::{Contents, Digest, Entry, InvalidContents, Meaning, Part};
pub use hexadecimal::InvalidHexadecimal;
pub use history::{Earlier, Spread};
pub use record::{LocalRecord, Made, RECORD_FILE, ReadError, Record, SessionId};
pub use revision::{Relation, Revision, RevisionId};
pub use shared::Shared;
