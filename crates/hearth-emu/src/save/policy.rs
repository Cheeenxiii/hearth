//! When memory media are committed during play.
//!
//! No medium of the original hardware signals the end of a game's save:
//! battery RAM takes bytes, command chips and memory cards take blocks.
//! Every copy taken at a frame boundary is a state the original medium
//! could have held at a power cut, so committing at any frame is correct;
//! the policy only decides how often, trading storage writes for the play
//! time a crash can lose.

use std::time::Duration;

/// How long the media must stay unchanged before a commit: a save written
/// over several frames is committed once, whole.
pub const SETTLE: Duration = Duration::from_millis(500);
/// Longest a change waits for its commit. Some games use their battery RAM
/// as work memory and never stop writing it; they are committed at this
/// pace instead of never.
pub const DEADLINE: Duration = Duration::from_secs(5);

/// Decides, frame after frame, when to commit.
pub trait CommitPolicy: Send {
    /// Called after every frame: `changed` says whether the media differ
    /// from the previous frame, `dirty` whether they hold anything not
    /// committed. Returns whether to commit now.
    fn frame(&mut self, changed: bool, dirty: bool) -> bool;
    /// A commit was made, by this policy or by a flush.
    fn committed(&mut self);
    /// The game's frame rate changed.
    fn set_frame_rate(&mut self, fps: f64);
}

/// Commits once the media have settled for [`SETTLE`], or [`DEADLINE`]
/// after the first change at the latest, in emulated time.
#[derive(Debug)]
pub struct SettleOrDeadline {
    settle_frames: u32,
    deadline_frames: u32,
    unchanged: u32,
    /// Frames since the first change not yet committed.
    pending: Option<u32>,
}

impl SettleOrDeadline {
    pub fn new(fps: f64) -> SettleOrDeadline {
        let mut policy = SettleOrDeadline {
            settle_frames: 1,
            deadline_frames: 1,
            unchanged: 0,
            pending: None,
        };
        policy.set_frame_rate(fps);
        policy
    }
}

impl CommitPolicy for SettleOrDeadline {
    fn frame(&mut self, changed: bool, dirty: bool) -> bool {
        if changed {
            self.unchanged = 0;
        } else {
            self.unchanged = self.unchanged.saturating_add(1);
        }
        if !dirty {
            self.pending = None;
            return false;
        }
        let pending = self.pending.map_or(1, |frames| frames.saturating_add(1));
        self.pending = Some(pending);
        self.unchanged >= self.settle_frames || pending >= self.deadline_frames
    }

    fn committed(&mut self) {
        self.pending = None;
    }

    fn set_frame_rate(&mut self, fps: f64) {
        // A core reporting no usable rate is taken at 60 frames a second,
        // the rate of nearly every system.
        let fps = if fps.is_finite() && fps >= 1.0 {
            fps
        } else {
            60.0
        };
        // Within u32 for any real frame rate; the deadline rounds down so
        // that it is never late.
        self.settle_frames = (SETTLE.as_secs_f64() * fps).ceil() as u32;
        self.deadline_frames = ((DEADLINE.as_secs_f64() * fps).floor() as u32).max(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the policy over a sequence of per-frame changes; returns the
    /// frames that committed.
    fn commits(changes: impl IntoIterator<Item = bool>) -> Vec<u32> {
        let mut policy = SettleOrDeadline::new(60.0);
        let mut dirty = false;
        let mut out = Vec::new();
        for (frame, changed) in (0u32..).zip(changes) {
            dirty |= changed;
            if policy.frame(changed, dirty) {
                policy.committed();
                dirty = false;
                out.push(frame);
            }
        }
        out
    }

    #[test]
    fn unchanged_media_are_never_committed() {
        assert!(commits(std::iter::repeat_n(false, 10_000)).is_empty());
    }

    #[test]
    fn a_save_over_several_frames_is_committed_once_it_settles() {
        let save = [true, true, false, true, true];
        let frames = save.into_iter().chain(std::iter::repeat_n(false, 100));
        assert_eq!(commits(frames), vec![4 + 30]);
    }

    #[test]
    fn media_that_never_settle_are_committed_at_the_deadline() {
        let committed = commits(std::iter::repeat_n(true, 1000));
        assert_eq!(committed, vec![299, 599, 899]);
    }

    #[test]
    fn a_flush_restarts_the_deadline() {
        let mut policy = SettleOrDeadline::new(60.0);
        for _ in 0..290 {
            assert!(!policy.frame(true, true));
        }
        policy.committed();
        for _ in 0..299 {
            assert!(!policy.frame(true, true));
        }
        assert!(policy.frame(true, true));
    }

    #[test]
    fn the_deadline_is_in_time_not_frames() {
        let mut policy = SettleOrDeadline::new(50.0);
        let frames = (1..).take_while(|_| !policy.frame(true, true)).count() + 1;
        assert_eq!(frames, 250);
        policy.set_frame_rate(59.7275);
        policy.committed();
        let frames = (1..).take_while(|_| !policy.frame(true, true)).count() + 1;
        assert_eq!(frames, 298);
    }
}
