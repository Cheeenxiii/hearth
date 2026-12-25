//! Where the pictures of a game come from.

use hearth_album::Picture;
use hearth_games::GameId;

/// What shows the games.
pub trait Source: Send + Sync + 'static {
    /// The picture of a game as it is shown, alone, at the size of the display; none when
    /// the game shows nothing, or is gone. Blocks until it is there.
    fn picture(&self, game: &GameId) -> anyhow::Result<Option<Picture>>;
}

/// The compositor. Its client library is not there yet: no picture can be taken.
pub struct Compositor;

impl Source for Compositor {
    fn picture(&self, _: &GameId) -> anyhow::Result<Option<Picture>> {
        anyhow::bail!("the compositor gives no pictures yet")
    }
}
