//! Which earlier saves are worth keeping: a count alone would keep three copies of the
//! same evening.

use std::collections::HashSet;
use std::hash::Hash;

use crate::record::{Record, SessionId};

/// How many earlier saves of a game are kept, by what each one ended. One save can count
/// for several.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Spread {
    /// Sessions, each with its last save.
    pub sessions: usize,
    /// Days on which the game was played.
    pub days: usize,
    /// Weeks in which it was played.
    pub weeks: usize,
}

/// A save that is no longer the current one.
#[derive(Clone, Copy, Debug)]
pub struct Earlier<'a> {
    pub record: &'a Record,
    /// Kept whatever the spread says: a choice, an arrival or a return replaced it not long
    /// ago.
    pub is_held: bool,
}

impl Spread {
    /// Which of `earlier` are kept, in the order given. They are in the order in which this
    /// device got them, the oldest first, and `current` are the saves that took their place.
    ///
    /// Dates only group: the session, the day and the week of a current save are its own,
    /// and the saves before it in them are not the last of anything.
    pub fn keeps(&self, earlier: &[Earlier<'_>], current: &[&Record]) -> Vec<bool> {
        let mut kept: Vec<bool> = earlier.iter().map(|save| save.is_held).collect();
        let mut keep = |indexes: Vec<usize>| {
            for index in indexes {
                kept[index] = true;
            }
        };
        let session = |record: &Record| record.made.session;
        let day = |record: &Record| record.made.day();
        // The first of January 1970 was a Thursday.
        let week = |record: &Record| (record.made.day() + 3).div_euclid(7);
        keep(last_of_each::<SessionId>(
            earlier,
            current,
            session,
            self.sessions,
        ));
        keep(last_of_each::<i64>(earlier, current, day, self.days));
        keep(last_of_each::<i64>(earlier, current, week, self.weeks));
        kept
    }
}

/// The last save of each of the `count` latest groups that hold no current save.
fn last_of_each<Group: Hash + Eq>(
    earlier: &[Earlier<'_>],
    current: &[&Record],
    group: impl Fn(&Record) -> Group,
    count: usize,
) -> Vec<usize> {
    let mut seen: HashSet<Group> = current.iter().map(|record| group(record)).collect();
    earlier
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, save)| seen.insert(group(save.record)))
        .map(|(index, _)| index)
        .take(count)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;
    use crate::{Digest, Made};

    const SPREAD: Spread = Spread {
        sessions: 3,
        days: 7,
        weeks: 4,
    };
    const DAY: i64 = 86_400;

    /// A save of a session of its own, on `day`.
    fn save(day: i64) -> io::Result<Record> {
        let made = Made {
            session: SessionId::generate()?,
            console: "console".to_owned(),
            console_name: "Console".to_owned(),
            written: day * DAY,
            play_time: 0,
            unknown: serde_json::Map::new(),
        };
        Record::first(Digest::from_bytes([0; 32]), None, made)
    }

    /// The days of the saves kept of one made at each of `days`, the last one current.
    fn kept(days: &[i64]) -> io::Result<Vec<i64>> {
        let saves: Vec<Record> = days
            .iter()
            .map(|day| save(*day))
            .collect::<Result<_, _>>()?;
        let Some((current, earlier)) = saves.split_last() else {
            return Ok(Vec::new());
        };
        let earlier: Vec<_> = earlier
            .iter()
            .map(|record| Earlier {
                record,
                is_held: false,
            })
            .collect();
        let kept = SPREAD.keeps(&earlier, &[current]);
        Ok(days
            .iter()
            .zip(kept)
            .filter_map(|(day, kept)| kept.then_some(*day))
            .collect())
    }

    #[test]
    fn a_daily_player_keeps_a_week_of_days_then_weeks() -> io::Result<()> {
        // 1970-01-05, day 4, was a Monday: weeks end on days 38, 45, 52 and 59.
        let days: Vec<i64> = (4..=63).collect();
        assert_eq!(kept(&days)?, [38, 45, 52, 56, 57, 58, 59, 60, 61, 62]);
        Ok(())
    }

    #[test]
    fn nothing_leaves_while_nobody_plays() -> io::Result<()> {
        assert_eq!(kept(&[4, 5, 900])?, [4, 5]);
        Ok(())
    }

    #[test]
    fn an_evening_of_many_sessions_keeps_the_last_three() -> io::Result<()> {
        let saves: Vec<Record> = (0..10).map(|_| save(4)).collect::<Result<_, _>>()?;
        let earlier: Vec<_> = saves[..9]
            .iter()
            .enumerate()
            .map(|(index, record)| Earlier {
                record,
                is_held: index == 1,
            })
            .collect();
        let kept = SPREAD.keeps(&earlier, &[&saves[9]]);
        let kept: Vec<_> = (0..9).filter(|index| kept[*index]).collect();
        assert_eq!(kept, [1, 6, 7, 8]);
        Ok(())
    }

    #[test]
    fn the_pauses_of_a_session_are_one_save() -> io::Result<()> {
        let first = save(4)?;
        let mut paused = save(4)?;
        paused.made.session = first.made.session;
        let last = save(4)?;
        let earlier = [&first, &paused].map(|record| Earlier {
            record,
            is_held: false,
        });
        assert_eq!(SPREAD.keeps(&earlier, &[&last]), [false, true]);
        Ok(())
    }
}
