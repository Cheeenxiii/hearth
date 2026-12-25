//! Dates and times of day, of the Gregorian calendar.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SECONDS_PER_DAY: u64 = 24 * 60 * 60;
/// Days in 400 years, after which the calendar repeats.
const DAYS_PER_ERA: u64 = 146_097;
/// From 1 March of the year 0 to the Unix epoch.
const EPOCH_DAY: u64 = 719_468;

/// A date and time of day, in a time zone that who holds it knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilTime {
    pub year: u64,
    /// From 1.
    pub month: u8,
    /// From 1.
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl CivilTime {
    /// The date and time of `moment` in UTC. A clock set before 1970 counts as its start.
    pub fn utc(moment: SystemTime) -> Self {
        let seconds = moment
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let (days, second) = (seconds / SECONDS_PER_DAY, seconds % SECONDS_PER_DAY);
        // Years are counted from March, so that the day that leap years add comes last.
        let days = days + EPOCH_DAY;
        let (era, day) = (days / DAYS_PER_ERA, days % DAYS_PER_ERA);
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let day = day - (365 * year + year / 4 - year / 100);
        let month = (5 * day + 2) / 153;
        let day = day - (153 * month + 2) / 5 + 1;
        let is_next_year = month >= 10;
        Self {
            year: era * 400 + year + u64::from(is_next_year),
            month: (if is_next_year { month - 9 } else { month + 3 }) as u8,
            day: day as u8,
            hour: (second / 3600) as u8,
            minute: (second / 60 % 60) as u8,
            second: (second % 60) as u8,
        }
    }

    /// The moment of this date and time in UTC, from 1970 on. One that does not exist, as 30
    /// February, gives the moment of another.
    pub(crate) fn moment(self) -> SystemTime {
        let (month, day) = (u64::from(self.month), u64::from(self.day));
        let is_next_year = month <= 2;
        let year = self.year.saturating_sub(u64::from(is_next_year));
        let month = if is_next_year { month + 9 } else { month - 3 };
        let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day;
        let days = days.saturating_sub(EPOCH_DAY + 1);
        let hours = days * 24 + u64::from(self.hour);
        let minutes = hours * 60 + u64::from(self.minute);
        UNIX_EPOCH + Duration::from_secs(minutes * 60 + u64::from(self.second))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_those_of_the_calendar() {
        for (seconds, date) in [
            (0, (1970, 1, 1, 0, 0, 0)),
            (951_782_399, (2000, 2, 28, 23, 59, 59)),
            (951_782_400, (2000, 2, 29, 0, 0, 0)),
            (951_868_800, (2000, 3, 1, 0, 0, 0)),
            (1_798_238_419, (2026, 12, 25, 22, 40, 19)),
            (4_107_542_400, (2100, 3, 1, 0, 0, 0)),
        ] {
            let moment = UNIX_EPOCH + Duration::from_secs(seconds);
            let (year, month, day, hour, minute, second) = date;
            let civil = CivilTime {
                year,
                month,
                day,
                hour,
                minute,
                second,
            };
            assert_eq!(CivilTime::utc(moment), civil);
            assert_eq!(civil.moment(), moment);
        }
    }

    #[test]
    fn every_day_leads_back_to_its_moment() {
        for day in 0..200_000 {
            let moment = UNIX_EPOCH + Duration::from_secs(day * SECONDS_PER_DAY + 1);
            assert_eq!(CivilTime::utc(moment).moment(), moment);
        }
    }
}
