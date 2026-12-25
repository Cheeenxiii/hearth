//! The names of the files of the album, which say when each was taken and of which game.

use std::fmt;
use std::str::FromStr;
use std::time::SystemTime;

use hearth_games::GameId;

use crate::civil::CivilTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A PNG file.
    Picture,
    /// An MP4 file.
    Clip,
}

impl Kind {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Picture => "png",
            Self::Clip => "mp4",
        }
    }
}

/// A picture or a clip of the album. Its text is the name of its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Entry {
    pub kind: Kind,
    pub game: GameId,
    /// To the second.
    pub taken_at: SystemTime,
    /// From 1, among those of the same kind, game and second.
    pub ordinal: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not the name of an entry of the album")]
pub struct InvalidEntryName;

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let CivilTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        } = CivilTime::utc(self.taken_at);
        write!(
            f,
            "{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z-"
        )?;
        if self.ordinal > 1 {
            write!(f, "{}-", self.ordinal)?;
        }
        write!(f, "{}.{}", self.game, self.kind.extension())
    }
}

impl FromStr for Entry {
    type Err = InvalidEntryName;

    fn from_str(name: &str) -> Result<Self, InvalidEntryName> {
        parse(name)
            // One name for each entry: what is not written as Hearth does is not one.
            .filter(|entry| entry.to_string() == name)
            .ok_or(InvalidEntryName)
    }
}

fn parse(name: &str) -> Option<Entry> {
    let (stem, extension) = name.rsplit_once('.')?;
    let kind = [Kind::Picture, Kind::Clip]
        .into_iter()
        .find(|kind| kind.extension() == extension)?;
    let (time, rest) = stem.split_once('-')?;
    let (ordinal, game) = match rest.split_once('-') {
        Some((ordinal, game)) => (ordinal.parse().ok()?, game),
        None => (1, rest),
    };
    let two = |at: usize| time.get(at..at + 2)?.parse().ok();
    let civil = CivilTime {
        year: time.get(..4)?.parse().ok()?,
        month: two(4)?,
        day: two(6)?,
        hour: two(9)?,
        minute: two(11)?,
        second: two(13)?,
    };
    // The arithmetic of dates counts on a month there is.
    (1..=12).contains(&civil.month).then_some(Entry {
        kind,
        game: game.parse().ok()?,
        taken_at: civil.moment(),
        ordinal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_back_to_its_entry() -> Result<(), InvalidEntryName> {
        let game = "0c".repeat(32);
        for name in [
            format!("20261225T224019Z-{game}.png"),
            format!("20280229T000000Z-12-{game}.mp4"),
        ] {
            assert_eq!(name.parse::<Entry>()?.to_string(), name);
        }
        Ok(())
    }

    #[test]
    fn other_names_are_refused() {
        let game = "0c".repeat(32);
        for name in [
            String::new(),
            format!("{game}.png"),
            format!("20261225T224019Z-{game}"),
            format!("20261225T224019Z-{game}.jpg"),
            format!("20261225T224019Z-{game}.png.partial"),
            format!("20261225T224019Z-1-{game}.png"),
            format!("20261225T224019Z-02-{game}.png"),
            format!("20261225T224019Z-{}.png", "0C".repeat(32)),
            format!("20261225T224019Z-{}.png", "0c".repeat(31)),
            format!("20260230T224019Z-{game}.png"),
            format!("20260030T224019Z-{game}.png"),
            format!("20261225T246019Z-{game}.png"),
            format!("20261225 224019Z-{game}.png"),
            format!("+0261225T224019Z-{game}.png"),
            format!("00001225T224019Z-{game}.png"),
            format!("2026é225T224019Z-{game}.png"),
        ] {
            assert_eq!(name.parse::<Entry>(), Err(InvalidEntryName), "{name}");
        }
    }
}
