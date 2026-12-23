//! The disc drive of a console, for a game of several discs.

use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use hearth_engine::DiscStatus;

use crate::libretro::Drive;

/// How long the lid stays open during a change, in the game's time: some games, such as
/// Metal Gear Solid, do not notice a disc that is changed at once.
const LID_OPEN: Duration = Duration::from_secs(3);

/// The extension of a list of discs.
const LIST_EXTENSION: &str = "m3u";

/// The discs of a game, by their paths from the list that names them.
#[derive(Debug, Default)]
pub struct Set(Vec<String>);

impl Set {
    /// The discs of the game that `content` is the file of: none unless it is a list, which
    /// is one path a line.
    pub fn read(content: &Path) -> io::Result<Set> {
        if content.extension().is_none_or(|it| it != LIST_EXTENSION) {
            return Ok(Set::default());
        }
        let list = fs::read_to_string(content)?;
        Ok(Set(list.lines().map(str::to_owned).collect()))
    }

    /// The path of `disc`, counted from 1.
    fn path(&self, disc: u32) -> Option<&str> {
        let index = usize::try_from(disc.checked_sub(1)?).ok()?;
        self.0.get(index).map(String::as_str)
    }

    /// The disc at `path`, if it is still one of the game's.
    pub fn find<'a>(&self, path: &'a [u8]) -> Option<(u32, &'a str)> {
        let path = str::from_utf8(path).ok()?;
        let (disc, _) = (1..).zip(&self.0).find(|(_, other)| *other == path)?;
        Some((disc, path))
    }
}

/// The drive as a game starts.
pub fn status(drive: &mut dyn Drive) -> DiscStatus {
    DiscStatus {
        discs: drive.discs(),
        disc: drive.disc(),
        error: false,
    }
}

/// Changes the disc as a player does: opens the lid, waits, and closes it on the other
/// disc. It goes on with the game's frames, so a paused game sees all of it once resumed.
pub struct Changer {
    set: Set,
    status: DiscStatus,
    change: Option<Change>,
}

struct Change {
    /// The disc that was in the drive.
    from: u32,
    lid: Lid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lid {
    /// Not opened yet: the disc is still in the drive.
    Closed,
    /// To close after this time.
    Open(Duration),
    /// Open until another disc is chosen: neither disc could be read.
    Stuck,
}

impl Changer {
    pub fn new(set: Set, status: DiscStatus) -> Changer {
        Changer {
            set,
            status,
            change: None,
        }
    }

    pub fn status(&self) -> DiscStatus {
        self.status
    }

    /// The path of the last disc that was read in the drive, for a game that comes as a list.
    pub fn path(&self) -> Option<&str> {
        let change = self.change.as_ref();
        self.set
            .path(change.map_or(self.status.disc, |change| change.from))
    }

    /// Asks for `disc`, one of the game's. It takes the place of one asked for before, and
    /// the lid, if open, stays open for its whole time again.
    pub fn choose(&mut self, disc: u32) {
        self.status.error = false;
        let stuck = self
            .change
            .as_ref()
            .is_some_and(|change| change.lid == Lid::Stuck);
        if disc == self.status.disc && !stuck {
            return;
        }
        let from = std::mem::replace(&mut self.status.disc, disc);
        match &mut self.change {
            None => {
                self.change = Some(Change {
                    from,
                    lid: Lid::Closed,
                })
            }
            // The disc never left the drive.
            Some(change) if change.lid == Lid::Closed && change.from == disc => self.change = None,
            Some(change) if change.lid == Lid::Closed => {}
            Some(change) => change.lid = Lid::Open(LID_OPEN),
        }
    }

    /// Moves a change on before a frame that lasts `period`; whether it failed, which
    /// changes the status.
    pub fn before_frame(&mut self, drive: &mut dyn Drive, period: Duration) -> bool {
        let Some(change) = &mut self.change else {
            return false;
        };
        let from = change.from;
        match change.lid {
            Lid::Stuck => {}
            Lid::Closed if drive.open() => change.lid = Lid::Open(LID_OPEN),
            Lid::Closed => {
                self.change = None;
                self.fail(from);
                return true;
            }
            Lid::Open(left) if left > period => change.lid = Lid::Open(left - period),
            Lid::Open(_) if drive.close(self.status.disc) => {
                self.change = None;
                tracing::info!(disc = self.status.disc, "disc changed");
            }
            Lid::Open(_) => {
                if drive.close(from) {
                    self.change = None;
                } else {
                    tracing::error!(disc = from, "the disc before cannot be read again");
                    change.lid = Lid::Stuck;
                }
                self.fail(from);
                return true;
            }
        }
        false
    }

    fn fail(&mut self, from: u32) {
        tracing::error!(disc = self.status.disc, "cannot change the disc");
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
        /// The discs are gone.
        gone: bool,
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
            disc != 3 && !self.gone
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
        let mut changer = Changer::new(Set::default(), super::status(&mut drive));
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
        let mut changer = Changer::new(Set::default(), super::status(&mut drive));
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
        let mut changer = Changer::new(Set::default(), super::status(&mut drive));
        changer.choose(3);
        changer.run(&mut drive, FRAMES + 1);
        assert_eq!(drive.done, [None, Some(3), Some(1)]);
        assert_eq!(changer.status(), status(1, true));
        changer.choose(1);
        assert_eq!(changer.status(), status(1, false));

        drive.gone = true;
        changer.choose(2);
        changer.run(&mut drive, FRAMES + 1);
        assert_eq!(changer.status(), status(1, true));
        let tried = drive.done.len();
        changer.run(&mut drive, FRAMES + 1);
        assert_eq!(drive.done.len(), tried, "the lid stays open");
        drive.gone = false;
        changer.choose(1);
        changer.run(&mut drive, FRAMES + 1);
        assert_eq!(drive.done.last(), Some(&Some(1)));
        assert_eq!(changer.status(), status(1, false));

        drive.stuck = true;
        changer.choose(2);
        changer.run(&mut drive, 1);
        assert_eq!(changer.status(), status(1, true));
    }

    #[test]
    fn a_disc_is_found_again_in_a_set_that_grew() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let content = directory.path().join("game.m3u");
        fs::write(&content, "a/1.cue\na/3.cue\n")?;
        let changer = Changer::new(Set::read(&content)?, status(2, false));
        assert_eq!(changer.path(), Some("a/3.cue"));

        fs::write(&content, "a/1.cue\na/2.cue\na/3.cue\n")?;
        let set = Set::read(&content)?;
        assert_eq!(set.find(b"a/3.cue"), Some((3, "a/3.cue")));
        assert_eq!(set.find(b"a/4.cue"), None);

        let alone = Set::read(&directory.path().join("game.chd"))?;
        assert_eq!(Changer::new(alone, status(1, false)).path(), None);
        Ok(())
    }
}
