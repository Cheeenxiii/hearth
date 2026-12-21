//! Notices: one sentence about a game, shown for a fixed time without
//! taking focus.

use hearth_games::Exit;

/// How long a notice about a game shows.
pub const NOTICE_MS: u64 = 6000;
/// Notices shown at once; an older one gives way to a new one.
pub const MAX_NOTICES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    /// The game ended unexpectedly.
    Crashed,
    /// The game was closed because its display connection was lost.
    DisplayLost,
    /// The game ended because its save could not be written.
    SaveFailed,
    /// The game's content cannot be read.
    ContentUnreadable,
    /// The game could not set up its picture.
    DisplayFailed,
    /// The game ended before showing its first frame.
    StartFailed,
    /// The game stopped answering pause or resume and was closed.
    Unresponsive,
    /// Closing the game failed; it is still suspended.
    CloseFailed,
}

impl NoticeKind {
    /// The notice for a game that ended without being asked to; none for a
    /// normal end.
    pub fn of(exit: Exit) -> Option<Self> {
        match exit {
            Exit::Normal => None,
            Exit::DisplayLost => Some(Self::DisplayLost),
            Exit::SaveFailed => Some(Self::SaveFailed),
            Exit::ContentUnreadable => Some(Self::ContentUnreadable),
            Exit::GpuFailed => Some(Self::DisplayFailed),
            Exit::Crashed(_) => Some(Self::Crashed),
        }
    }

    /// The notice for a game that ended before showing its first frame.
    pub fn of_start(exit: Option<Exit>) -> Self {
        exit.and_then(Self::of).unwrap_or(Self::StartFailed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Notice {
    pub kind: NoticeKind,
    /// The game it is about, as a library position.
    pub game: usize,
    expires_ms: u64,
}

/// The notices shown, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notices(Vec<Notice>);

impl Notices {
    pub fn push(&mut self, kind: NoticeKind, game: usize, now_ms: u64) {
        self.0.insert(
            0,
            Notice {
                kind,
                game,
                expires_ms: now_ms + NOTICE_MS,
            },
        );
        self.0.truncate(MAX_NOTICES);
    }

    /// Removes the notices whose time is up.
    pub fn expire(&mut self, now_ms: u64) {
        self.0.retain(|notice| notice.expires_ms > now_ms);
    }

    pub fn next_expiry_ms(&self) -> Option<u64> {
        self.0.iter().map(|notice| notice.expires_ms).min()
    }

    pub fn as_slice(&self) -> &[Notice] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use hearth_games::Termination;

    use super::*;

    #[test]
    fn notices_stack_newest_first_and_expire_in_turn() {
        let mut notices = Notices::default();
        for game in 0..4 {
            notices.push(NoticeKind::Crashed, game, game as u64 * 1000);
        }
        let games: Vec<_> = notices.as_slice().iter().map(|n| n.game).collect();
        assert_eq!(games, [3, 2, 1], "at most three, newest first");
        assert_eq!(notices.next_expiry_ms(), Some(1000 + NOTICE_MS));
        notices.expire(1000 + NOTICE_MS);
        assert_eq!(notices.as_slice().len(), 2);
        notices.expire(3000 + NOTICE_MS);
        assert_eq!(notices.next_expiry_ms(), None);
    }

    #[test]
    fn a_normal_exit_has_no_notice_except_before_the_first_frame() {
        assert_eq!(NoticeKind::of(Exit::Normal), None);
        assert_eq!(
            NoticeKind::of(Exit::DisplayLost),
            Some(NoticeKind::DisplayLost)
        );
        assert_eq!(
            NoticeKind::of(Exit::SaveFailed),
            Some(NoticeKind::SaveFailed)
        );
        assert_eq!(
            NoticeKind::of(Exit::Crashed(Termination::Unknown)),
            Some(NoticeKind::Crashed)
        );
        assert_eq!(
            NoticeKind::of_start(Some(Exit::Normal)),
            NoticeKind::StartFailed
        );
        assert_eq!(NoticeKind::of_start(None), NoticeKind::StartFailed);
        assert_eq!(
            NoticeKind::of_start(Some(Exit::GpuFailed)),
            NoticeKind::DisplayFailed
        );
    }
}
