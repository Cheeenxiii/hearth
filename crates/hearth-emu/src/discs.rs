//! The disc drive of a console, for a game of several discs.

use std::time::Duration;

use crate::libretro::Drive;

/// How long the lid stays open during a change, in the game's time: some games, such as
/// Metal Gear Solid, do not notice a disc that is changed at once.
const LID_OPEN: Duration = Duration::from_secs(3);

/// What the player sees of the drive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiscStatus {
    /// How many discs the game has; 0 when it has none to change.
    pub discs: u32,
    /// The disc in the drive, or going in.
    pub disc: u32,
    /// The last change failed: the disc before it is back.
    pub error: bool,
}

impl DiscStatus {
    pub fn of(drive: &mut dyn Drive) -> DiscStatus {
        DiscStatus {
            discs: drive.discs(),
            disc: drive.disc(),
            error: false,
        }
    }
}

/// Changes the disc as a player does: opens the lid, waits, and closes it on the other
/// disc. It goes on with the game's frames, so a paused game sees all of it once resumed.
pub struct Changer {
    status: DiscStatus,
    change: Option<Change>,
}

struct Change {
    /// The disc that was in the drive.
    from: u32,
    /// The time left before the lid closes; none while it has not been opened.
    left: Option<Duration>,
}

impl Changer {
    pub fn new(status: DiscStatus) -> Changer {
        Changer {
            status,
            change: None,
        }
    }

    pub fn status(&self) -> DiscStatus {
        self.status
    }

    /// Asks for `disc`, one of the game's. It takes the place of one asked for before, and
    /// the lid, if open, stays open for its whole time again.
    pub fn choose(&mut self, disc: u32) {
        self.status.error = false;
        if disc == self.status.disc {
            return;
        }
        let from = std::mem::replace(&mut self.status.disc, disc);
        match &mut self.change {
            None => self.change = Some(Change { from, left: None }),
            // The disc never left the drive.
            Some(change) if change.left.is_none() && change.from == disc => self.change = None,
            Some(change) => change.left = change.left.map(|_| LID_OPEN),
        }
    }

    /// Moves a change on before a frame that lasts `period`; whether it failed, which
    /// changes the status.
    pub fn before_frame(&mut self, drive: &mut dyn Drive, period: Duration) -> bool {
        let Some(change) = &mut self.change else {
            return false;
        };
        let from = change.from;
        match change.left {
            None if drive.open() => change.left = Some(LID_OPEN),
            None => {
                self.fail(from);
                return true;
            }
            Some(left) if left > period => change.left = Some(left - period),
            Some(_) if drive.close(self.status.disc) => {
                self.change = None;
                tracing::info!(disc = self.status.disc, "disc changed");
            }
            Some(_) => {
                if !drive.close(from) {
                    tracing::error!(disc = from, "the disc before cannot be read again");
                }
                self.fail(from);
                return true;
            }
        }
        false
    }

    fn fail(&mut self, from: u32) {
        tracing::error!(disc = self.status.disc, "cannot change the disc");
        self.change = None;
        self.status.disc = from;
        self.status.error = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(20);
    const FRAMES: usize = 150;

    /// A drive of three discs, the third of which cannot be read.
    #[derive(Default)]
    struct Fake {
        /// What was done to it: the lid opened, or closed on a disc.
        done: Vec<Option<u32>>,
        stuck: bool,
    }

    impl Drive for Fake {
        fn discs(&mut self) -> u32 {
            3
        }

        fn disc(&mut self) -> u32 {
            1
        }

        fn open(&mut self) -> bool {
            if !self.stuck {
                self.done.push(None);
            }
            !self.stuck
        }

        fn close(&mut self, disc: u32) -> bool {
            self.done.push(Some(disc));
            disc != 3
        }
    }

    impl Changer {
        fn run(&mut self, drive: &mut Fake, frames: usize) {
            for _ in 0..frames {
                self.before_frame(drive, FRAME);
            }
        }
    }

    fn status(disc: u32, error: bool) -> DiscStatus {
        DiscStatus {
            discs: 3,
            disc,
            error,
        }
    }

    #[test]
    fn the_lid_stays_open_before_it_closes_on_the_other_disc() {
        let mut drive = Fake::default();
        let mut changer = Changer::new(DiscStatus::of(&mut drive));
        assert_eq!(changer.status(), status(1, false));
        changer.run(&mut drive, 1);
        assert_eq!(drive.done, [], "nothing to do");

        changer.choose(2);
        assert_eq!(changer.status(), status(2, false), "at once");
        changer.run(&mut drive, FRAMES);
        assert_eq!(drive.done, [None]);
        changer.run(&mut drive, 1);
        assert_eq!(drive.done, [None, Some(2)]);
        changer.run(&mut drive, FRAMES);
        assert_eq!(drive.done.len(), 2);
        assert_eq!(changer.status(), status(2, false));
    }

    #[test]
    fn another_choice_takes_the_place_of_the_first() {
        let mut drive = Fake::default();
        let mut changer = Changer::new(DiscStatus::of(&mut drive));
        changer.choose(2);
        changer.choose(1);
        changer.run(&mut drive, FRAMES + 1);
        assert_eq!(drive.done, [], "the disc never left");

        changer.choose(3);
        changer.choose(2);
        changer.run(&mut drive, FRAMES);
        changer.choose(1);
        changer.run(&mut drive, FRAMES - 1);
        assert_eq!(drive.done, [None], "open for the whole time again");
        changer.run(&mut drive, 1);
        assert_eq!(drive.done, [None, Some(1)]);
        assert_eq!(changer.status(), status(1, false));
    }

    #[test]
    fn a_disc_that_cannot_be_read_gives_way_to_the_one_before() {
        let mut drive = Fake::default();
        let mut changer = Changer::new(DiscStatus::of(&mut drive));
        changer.choose(3);
        changer.run(&mut drive, FRAMES + 1);
        assert_eq!(drive.done, [None, Some(3), Some(1)]);
        assert_eq!(changer.status(), status(1, true));
        changer.choose(1);
        assert_eq!(changer.status(), status(1, false));

        drive.stuck = true;
        changer.choose(2);
        changer.run(&mut drive, 1);
        assert_eq!(changer.status(), status(1, true));
    }
}
