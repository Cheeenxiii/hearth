//! What an engine tells of the achievements of a game.

/// How far the player is in an achievement that counts something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AchievementProgress {
    /// The id that the file of `protocols/achievements.md` gives.
    pub id: u32,
    /// The count.
    pub value: u32,
    /// What it takes to unlock it.
    pub target: u32,
}
