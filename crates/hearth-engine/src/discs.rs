//! The disc drive of a console, as `org.hearth.Game1` shows it.

/// What the player sees of the drive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiscStatus {
    /// How many discs the game has; 0 when it has none to change.
    pub discs: u32,
    /// The disc in the drive, or going in.
    pub disc: u32,
    /// The last change failed: the disc before it is back, or the lid stays open when
    /// that one cannot be read either.
    pub error: bool,
}
