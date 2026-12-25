//! The editors of the console's clock: a date or a time, one field at a
//! time, and the two lists a time zone is chosen from. The first boot and
//! Settings share them (`docs/design/lifecycle.md`, "First boot").

use std::sync::Arc;

use super::{Direction, step_in};
use crate::clock::{City, ClockCommand, Date, Region, Time, TimeZones};

/// The years the date editor offers.
const YEARS: std::ops::RangeInclusive<i32> = 2000..=2099;

/// A part of a date or a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Day,
    Month,
    Year,
    Hour,
    Minute,
}

/// What an editor edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edited {
    Date,
    Time,
}

impl Edited {
    fn fields(self) -> &'static [Field] {
        match self {
            Self::Date => &[Field::Day, Field::Month, Field::Year],
            Self::Time => &[Field::Hour, Field::Minute],
        }
    }
}

/// A row of the clock, or the button that leaves its step of the first boot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ClockRow {
    #[default]
    TimeZone,
    Date,
    Time,
    /// The hour cycle: left and right change it.
    TimeFormat,
    Next,
}

impl ClockRow {
    pub const ALL: [Self; 5] = [
        Self::TimeZone,
        Self::Date,
        Self::Time,
        Self::TimeFormat,
        Self::Next,
    ];

    /// What A edits on the row.
    pub(super) fn edited(self) -> Option<Edited> {
        match self {
            Self::Date => Some(Edited::Date),
            Self::Time => Some(Edited::Time),
            Self::TimeZone | Self::TimeFormat | Self::Next => None,
        }
    }
}

/// A date or a time being edited, from the clock's when the editor opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Editor {
    pub edited: Edited,
    pub field: Field,
    pub date: Date,
    pub time: Time,
}

impl Editor {
    pub(super) fn new(edited: Edited, date: Date, time: Time) -> Self {
        Self {
            edited,
            field: edited.fields()[0],
            date: Date {
                year: date.year.clamp(*YEARS.start(), *YEARS.end()),
                ..date
            }
            .clamped(),
            time,
        }
    }

    /// Left and right change field, up and down its value, past the last one
    /// to the first but for the year; false at an end.
    pub(super) fn act(&mut self, direction: Direction) -> bool {
        let up = direction == Direction::Up;
        match direction {
            Direction::Left | Direction::Right => {
                let fields = self.edited.fields();
                let along = match direction {
                    Direction::Left => Direction::Up,
                    _ => Direction::Down,
                };
                match step_in(fields, Some(self.field), along) {
                    Some(field) => self.field = field,
                    None => return false,
                }
            }
            Direction::Up | Direction::Down => match self.field {
                Field::Year => {
                    let year = self.date.year + if up { 1 } else { -1 };
                    if !YEARS.contains(&year) {
                        return false;
                    }
                    self.date.year = year;
                }
                Field::Month => self.date.month = cycle(self.date.month - 1, 12, up) + 1,
                Field::Day => {
                    let days = self.date.days_in_month();
                    self.date.day = cycle(self.date.day - 1, days, up) + 1;
                }
                Field::Hour => self.time.hour = cycle(self.time.hour, 24, up),
                Field::Minute => self.time.minute = cycle(self.time.minute, 60, up),
            },
        }
        self.date = self.date.clamped();
        true
    }

    /// What sets the clock to the value shown.
    pub(super) fn command(&self) -> ClockCommand {
        match self.edited {
            Edited::Date => ClockCommand::SetDate(self.date),
            Edited::Time => ClockCommand::SetTime(self.time),
        }
    }
}

fn cycle(value: u8, count: u8, up: bool) -> u8 {
    (value + if up { 1 } else { count - 1 }) % count
}

/// The lists of the time zones, open: the regions, then the cities of one.
#[derive(Debug, Clone)]
pub struct ZoneLists {
    zones: Arc<TimeZones>,
    region: usize,
    /// The focused city, once its region is open.
    city: Option<usize>,
    /// The region and the city of the time zone in use.
    current: Option<(usize, usize)>,
    /// Those that the lists open on.
    start: Option<(usize, usize)>,
}

impl ZoneLists {
    /// The regions, that of `current` focused.
    pub(super) fn new(zones: TimeZones, current: &str) -> Self {
        let current = zones.position(current);
        Self {
            zones: Arc::new(zones),
            region: current.map_or(0, |(region, _)| region),
            city: None,
            current,
            start: current,
        }
    }

    /// The same for a new console, whose clock is still on UTC, the time of no
    /// place: that of the most likely city focused.
    pub(super) fn of_new_console(zones: TimeZones, current: &str) -> Self {
        let mut lists = Self::new(zones, current);
        let placed = lists
            .current
            .is_some_and(|(region, _)| lists.zones.regions()[region].0 != Region::Utc);
        if !placed && let Some(likely) = lists.zones.likely() {
            lists.start = Some(likely);
            lists.region = likely.0;
        }
        lists
    }

    pub fn regions(&self) -> impl Iterator<Item = Region> {
        self.zones.regions().iter().map(|(region, _)| *region)
    }

    pub fn region(&self) -> usize {
        self.region
    }

    /// The cities of the open region.
    pub fn cities(&self) -> &[City] {
        match self.city {
            Some(_) => &self.zones.regions()[self.region].1,
            None => &[],
        }
    }

    pub fn city(&self) -> Option<usize> {
        self.city
    }

    /// The city of the open region that is in use.
    pub fn current_city(&self) -> Option<usize> {
        self.city?;
        self.in_region(self.current)
    }

    /// The city of `place`, when it is in the focused region.
    fn in_region(&self, place: Option<(usize, usize)>) -> Option<usize> {
        place
            .filter(|&(region, _)| region == self.region)
            .map(|(_, city)| city)
    }

    /// Moves in the list on top; false at an end.
    pub(super) fn step(&mut self, direction: Direction) -> bool {
        let (focus, len) = match &mut self.city {
            Some(city) => (city, self.zones.regions()[self.region].1.len()),
            None => (&mut self.region, self.zones.regions().len()),
        };
        let next = match direction {
            Direction::Up => focus.checked_sub(1),
            Direction::Down => Some(*focus + 1).filter(|&next| next < len),
            Direction::Left | Direction::Right => None,
        };
        next.inspect(|&next| *focus = next).is_some()
    }

    /// Opens the focused region, on the city it starts on or its first; the time
    /// zone of the focused city once one is.
    pub(super) fn accept(&mut self) -> Option<String> {
        if let Some(city) = self.city {
            return Some(self.zones.regions()[self.region].1[city].id.clone());
        }
        self.city = Some(0);
        self.focus_start_city();
        None
    }

    /// Focuses the city the lists start on, or the first, once a region is open.
    pub(super) fn focus_start_city(&mut self) {
        if self.city.is_some() {
            self.city = Some(self.in_region(self.start).unwrap_or(0));
        }
    }

    /// Back to the regions; false from there.
    pub(super) fn back(&mut self) -> bool {
        self.city.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language::Language;

    const DATE: Date = Date {
        year: 2027,
        month: 1,
        day: 31,
    };
    const TIME: Time = Time {
        hour: 23,
        minute: 59,
    };

    fn act(editor: &mut Editor, directions: &[Direction]) -> bool {
        directions.iter().all(|&direction| editor.act(direction))
    }

    #[test]
    fn a_date_never_leaves_the_calendar() {
        use Direction::{Down, Right, Up};
        let mut editor = Editor::new(Edited::Date, DATE, TIME);
        assert!(act(&mut editor, &[Up]));
        assert_eq!(editor.date.day, 1, "past the end of January");
        assert!(act(&mut editor, &[Down, Right, Up]));
        assert_eq!((editor.date.month, editor.date.day), (2, 28));
        assert!(act(&mut editor, &[Down, Down]));
        assert_eq!((editor.date.month, editor.date.year), (12, 2027));
        assert!(act(&mut editor, &[Right]));
        assert!(!editor.act(Right));
        editor.date.year = 2099;
        assert!(!editor.act(Up));
        assert_eq!(editor.command(), ClockCommand::SetDate(editor.date));
    }

    #[test]
    fn a_time_wraps_around() {
        use Direction::{Left, Right, Up};
        let mut editor = Editor::new(Edited::Time, DATE, TIME);
        assert!(!editor.act(Left));
        assert!(act(&mut editor, &[Up, Right, Up]));
        assert_eq!(editor.time, Time { hour: 0, minute: 0 });
        assert_eq!(editor.date, DATE);
        assert_eq!(editor.command(), ClockCommand::SetTime(editor.time));
    }

    #[test]
    fn a_clock_that_lost_its_date_starts_in_the_range() {
        let date = Date { year: 1970, ..DATE };
        assert_eq!(Editor::new(Edited::Date, date, TIME).date.year, 2000);
    }

    #[test]
    fn a_time_zone_is_chosen_by_region_then_city() -> Result<(), crate::clock::TimeZonesError> {
        let zones = crate::clock::time_zones(Language::default())?;
        let mut lists = ZoneLists::new(zones, "Europe/Paris");
        assert_eq!(lists.regions().nth(lists.region()), Some(Region::Europe));
        assert_eq!((lists.cities().len(), lists.current_city()), (0, None));
        assert_eq!(lists.accept(), None);
        assert_eq!(lists.city(), lists.current_city());
        assert_eq!(lists.accept().as_deref(), Some("Europe/Paris"));
        assert!(lists.step(Direction::Up));
        assert_ne!(lists.accept().as_deref(), Some("Europe/Paris"));
        assert!(lists.back());
        assert!(lists.step(Direction::Down));
        assert_eq!(lists.accept(), None);
        assert_eq!((lists.city(), lists.current_city()), (Some(0), None));
        assert!(lists.back() && !lists.back());
        Ok(())
    }

    #[test]
    fn a_new_console_starts_on_the_likely_city() -> Result<(), crate::clock::TimeZonesError> {
        let zones = crate::clock::time_zones(Language::default())?;
        for current in ["UTC", ""] {
            let mut lists = ZoneLists::of_new_console(zones.clone(), current);
            assert_eq!(lists.regions().nth(lists.region()), Some(Region::Europe));
            assert_eq!(lists.accept(), None);
            assert_eq!(lists.current_city(), None, "it is not in use");
            assert_eq!(lists.accept().as_deref(), Some("Europe/London"));
        }
        let mut lists = ZoneLists::of_new_console(zones, "Asia/Tokyo");
        assert_eq!(lists.accept(), None);
        assert_eq!(lists.accept().as_deref(), Some("Asia/Tokyo"));
        Ok(())
    }

    #[test]
    fn a_date_past_the_range_or_the_month_starts_within_them() {
        let date = Date { year: 2150, ..DATE };
        assert_eq!(Editor::new(Edited::Date, date, TIME).date.year, 2099);
        let leap_day = Date {
            year: 2028,
            month: 2,
            day: 29,
        };
        let mut editor = Editor::new(Edited::Date, leap_day, TIME);
        assert!(act(
            &mut editor,
            &[Direction::Right, Direction::Right, Direction::Up]
        ));
        assert_eq!((editor.date.year, editor.date.day), (2029, 28));
    }

    #[test]
    fn the_lists_of_time_zones_stop_at_their_ends() -> Result<(), crate::clock::TimeZonesError> {
        let zones = crate::clock::time_zones(Language::default())?;
        let mut lists = ZoneLists::new(zones, "");
        assert_eq!(lists.region(), 0, "the first without one in use");
        assert!(!lists.step(Direction::Up) && !lists.step(Direction::Right));
        while lists.step(Direction::Down) {}
        assert_eq!(lists.region() + 1, lists.regions().count());
        assert_eq!(lists.accept(), None);
        while lists.step(Direction::Down) {}
        assert_eq!(
            lists.city().map(|city| city + 1),
            Some(lists.cities().len())
        );
        Ok(())
    }

    #[test]
    fn the_cities_focus_the_one_in_use_again() -> Result<(), crate::clock::TimeZonesError> {
        let zones = crate::clock::time_zones(Language::default())?;
        let mut lists = ZoneLists::new(zones, "Europe/Paris");
        lists.focus_start_city();
        assert_eq!(lists.city(), None, "no region is open");
        lists.accept();
        assert!(lists.step(Direction::Down));
        lists.focus_start_city();
        assert_eq!(lists.accept().as_deref(), Some("Europe/Paris"));
        Ok(())
    }
}
