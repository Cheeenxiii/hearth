//! The console's clock and time zone. timedated owns both: the shell keeps no
//! copy. While the console is connected, timesyncd sets the clock from the
//! network's time: the shell has it run then, and only then, since it asks for
//! the time without a network too. What the shell knows of time zones comes from
//! ICU, which also formats the time (`cpp/wall_clock.h`).

use std::fs;
use std::io;
use std::path::PathBuf;
use std::pin::pin;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_io::Timer;
use futures_util::future::{self, Either};
use futures_util::stream::{self, StreamExt};
use serde::Deserialize;
use tracing::{error, info};
use zbus::fdo::{DBusProxy, PropertiesProxy};
use zbus::names::BusName;
use zbus::proxy::CacheProperties;
use zbus::{Connection, Type};

pub use crate::bridge::clock::City;
use crate::bridge::clock::{
    CivilTime, canonical_time_zone, cities, city as city_of, civil_time, moment,
};
use crate::language::Language;
use hearth_system::bus::{RECONNECT_AFTER, system, within};
use hearth_system::system_units::{self, NETWORK_TIME};

const DESTINATION: &str = "org.freedesktop.timedate1";
const PATH: &str = "/org/freedesktop/timedate1";
const INTERFACE: &str = "org.freedesktop.timedate1";
const TIMESYNCD: &str = "org.freedesktop.timesync1";
const TIMESYNCD_PATH: &str = "/org/freedesktop/timesync1";
const TIMESYNCD_INTERFACE: &str = "org.freedesktop.timesync1.Manager";
/// The longest wait for the answer to a command, connection included.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

/// The time zones of the tz database a person chooses from: each country's
/// own, without aliases.
const ZONE_TABLE: &str = "/usr/share/zoneinfo/zone.tab";
/// Of a console that has not been given a time zone; in no table.
const UTC: &str = "UTC";

/// A day of the Gregorian calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub year: i32,
    /// From 1.
    pub month: u8,
    /// From 1.
    pub day: u8,
}

impl Date {
    pub fn days_in_month(self) -> u8 {
        let leap = self.year % 4 == 0 && (self.year % 100 != 0 || self.year % 400 == 0);
        match self.month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    /// The date itself, or the last day of its month if the month is shorter.
    pub fn clamped(self) -> Self {
        Self {
            day: self.day.clamp(1, self.days_in_month()),
            ..self
        }
    }
}

/// A time of day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time {
    pub hour: u8,
    pub minute: u8,
}

/// The date and time now in `zone`.
pub fn now(zone: &str) -> (Date, Time) {
    let now = civil_time(zone, now_usec() / 1000);
    (
        Date {
            year: now.year,
            month: now.month,
            day: now.day,
        },
        Time {
            hour: now.hour,
            minute: now.minute,
        },
    )
}

/// The Julian day of the Unix epoch.
const UNIX_EPOCH_DAY: i64 = 2_440_588;
const MS_PER_DAY: i64 = 24 * 60 * 60 * 1000;

/// In microseconds since the Unix epoch, which a clock set before it counts
/// as.
fn now_usec() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_micros() as i64)
}

/// What the state machine asks of the clock. Dates and times are those of the
/// current time zone.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ClockCommand {
    /// By its id: "Europe/Paris".
    SetTimeZone(String),
    /// The time of day stays.
    SetDate(Date),
    /// The date stays; the minute starts.
    SetTime(Time),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Of the player.
    Change(ClockCommand),
    /// The network's time sets the clock, asked for at once, or no longer
    /// does.
    FollowNetwork(bool),
}

#[derive(Debug, thiserror::Error)]
enum ClockError {
    #[error(transparent)]
    Bus(#[from] zbus::Error),
    #[error("{0}")]
    Civil(#[from] cxx::Exception),
    #[error(transparent)]
    Unit(#[from] system_units::Error),
}

/// Reports the current time zone, now and at each change, for as long as the
/// process lives.
pub async fn watch(report: impl Fn(String)) {
    let mut lost = false;
    loop {
        let result = match system().await {
            Ok(bus) => follow(&bus, &report, || lost = false).await,
            Err(error) => Err(error),
        };
        if !std::mem::replace(&mut lost, true) {
            let error = result.err().map(|error| error.to_string());
            error!(error, "cannot follow the time zone: it stays as it is");
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

/// Follows timedated until the bus connection ends; `following` runs once it
/// does. timedated exits when idle, and starts again for the next call: only
/// its own signal tells of a change.
async fn follow(
    bus: &Connection,
    report: &impl Fn(String),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let timedated = timedated(bus).await?;
    let properties = PropertiesProxy::new(bus, DESTINATION, PATH).await?;
    let mut changes = properties.receive_properties_changed().await?;
    report(read(&timedated).await?);
    following();
    while changes.next().await.is_some() {
        report(read(&timedated).await?);
    }
    Ok(())
}

async fn timedated(bus: &Connection) -> zbus::Result<zbus::Proxy<'static>> {
    proxy(bus, DESTINATION, PATH, INTERFACE).await
}

async fn proxy(
    bus: &Connection,
    destination: &'static str,
    path: &'static str,
    interface: &'static str,
) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::proxy::Builder::new(bus)
        .destination(destination)
        .path(path)
        .interface(interface)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn read(timedated: &zbus::Proxy<'_>) -> zbus::Result<String> {
    let zone = timedated.get_property("Timezone").await?;
    info!(zone, "time zone");
    Ok(zone)
}

/// timesyncd's `NTPMessage`: the last valid answer of a time server, all
/// zeros before the first.
#[derive(Debug, Deserialize, Type)]
struct NtpMessage {
    _leap: u32,
    _version: u32,
    _mode: u32,
    stratum: u32,
    _precision: i32,
    _root_delay_usec: u64,
    _root_dispersion_usec: u64,
    _reference: Vec<u8>,
    _origin_usec: u64,
    _received_usec: u64,
    _sent_usec: u64,
    _arrived_usec: u64,
    _spike: bool,
    _packets: u64,
    _jitter_usec: u64,
}

/// Reports whether the network's time sets the clock, at each change, for as
/// long as the process lives.
pub async fn watch_network_time(report: impl Fn(bool)) {
    let mut set = false;
    let mut lost = false;
    let mut report = |now| {
        if std::mem::replace(&mut set, now) != now {
            info!(network_time = now);
            report(now);
        }
    };
    loop {
        let result = match system().await {
            Ok(bus) => follow_network_time(&bus, &mut report, || lost = false).await,
            Err(error) => Err(error),
        };
        report(false);
        if !std::mem::replace(&mut lost, true) {
            let error = result.err().map(|error| error.to_string());
            error!(error, "cannot follow the network's time");
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

/// Follows timesyncd, which comes and goes with the network, until the bus
/// connection ends; `following` runs once it does.
async fn follow_network_time(
    bus: &Connection,
    report: &mut impl FnMut(bool),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let owners = DBusProxy::new(bus)
        .await?
        .receive_name_owner_changed_with_args(&[(0, TIMESYNCD)])
        .await?;
    let properties = PropertiesProxy::new(bus, TIMESYNCD, TIMESYNCD_PATH).await?;
    let answers = properties.receive_properties_changed().await?;
    let timesyncd = proxy(bus, TIMESYNCD, TIMESYNCD_PATH, TIMESYNCD_INTERFACE).await?;
    let mut changes = pin!(stream::select(
        owners.filter_map(async |change| Some(change.args().ok()?.new_owner().is_some())),
        answers.map(|_| true),
    ));
    following();
    let mut runs = DBusProxy::new(bus)
        .await?
        .name_has_owner(BusName::try_from(TIMESYNCD)?)
        .await?;
    loop {
        let answer = if runs {
            // It may have just gone.
            timesyncd
                .get_property::<NtpMessage>("NTPMessage")
                .await
                .ok()
        } else {
            None
        };
        report(answer.is_some_and(|last| last.stratum > 0));
        match changes.next().await {
            Some(change) => runs = change,
            None => return Ok(()),
        }
    }
}

/// Serves `requests` in their order until their channel closes, and reports
/// whether each change of the player succeeded. timesyncd is asked again until
/// it does as told.
pub async fn serve(
    requests: async_channel::Receiver<Request>,
    report: impl Fn(ClockCommand, bool),
) {
    serve_through(system, requests, report).await;
}

async fn serve_through(
    connect: impl AsyncFn() -> zbus::Result<Connection>,
    requests: async_channel::Receiver<Request>,
    report: impl Fn(ClockCommand, bool),
) {
    // Whether timesyncd is to run, until it does as told.
    let mut due = None;
    let mut failing = false;
    loop {
        if let Some(runs) = due {
            let done = within(COMMAND_TIMEOUT, async {
                Ok(have_timesyncd(&connect().await?, runs).await)
            });
            match done.await.map_err(system_units::Error::from).flatten() {
                Ok(()) => {
                    due = None;
                    failing = false;
                }
                Err(error) => {
                    if !std::mem::replace(&mut failing, true) {
                        error!(runs, %error, "cannot start or stop timesyncd");
                    }
                }
            }
        }
        let request = match due {
            None => requests.recv().await,
            Some(_) => {
                let again = Timer::after(RECONNECT_AFTER);
                match future::select(pin!(requests.recv()), again).await {
                    Either::Left((request, _)) => request,
                    Either::Right(_) => continue,
                }
            }
        };
        let command = match request {
            Ok(Request::Change(command)) => command,
            Ok(Request::FollowNetwork(follow)) => {
                due = Some(follow);
                continue;
            }
            Err(_) => return,
        };
        let done = within(COMMAND_TIMEOUT, async {
            Ok(run(&connect().await?, &command, &mut due).await)
        });
        let done = done.await.map_err(ClockError::from).flatten();
        if let Err(error) = &done {
            error!(?command, %error, "cannot change the clock");
        }
        report(command, done.is_ok());
    }
}

/// Has timesyncd run, and ask at once, or stop.
async fn have_timesyncd(bus: &Connection, runs: bool) -> Result<(), system_units::Error> {
    if runs {
        system_units::restart(bus, NETWORK_TIME).await
    } else {
        system_units::stop(bus, NETWORK_TIME).await
    }
}

/// Has timedated do `command`, without a question to the player: polkit
/// allows it to their session. If timesyncd had to stop for it, it is `due` to
/// run again.
async fn run(
    bus: &Connection,
    command: &ClockCommand,
    due: &mut Option<bool>,
) -> Result<(), ClockError> {
    let timedated = timedated(bus).await?;
    let usec = match command {
        ClockCommand::SetTimeZone(id) => {
            timedated.call_method("SetTimezone", &(id, false)).await?;
            return Ok(());
        }
        ClockCommand::SetDate(date) => with_date(&read(&timedated).await?, now_usec(), *date)?,
        ClockCommand::SetTime(time) => with_time(&read(&timedated).await?, now_usec(), *time)?,
    };
    // On a network that gives no time, the player still sets the clock, which
    // timedated refuses while timesyncd runs.
    if timedated.get_property("NTP").await? {
        due.get_or_insert(true);
        system_units::stop(bus, NETWORK_TIME).await?;
    }
    timedated
        .call_method("SetTime", &(usec, false, false))
        .await?;
    Ok(())
}

/// The moment of the time of day of `now` on `date`, in microseconds.
fn with_date(zone: &str, now: i64, date: Date) -> Result<i64, cxx::Exception> {
    let civil = CivilTime {
        year: date.year,
        month: date.month,
        day: date.day,
        ..civil_time(zone, now / 1000)
    };
    Ok(moment(zone, civil)? * 1000 + now % 1_000_000)
}

/// The moment of `time` on the date of `now`, in microseconds.
fn with_time(zone: &str, now: i64, time: Time) -> Result<i64, cxx::Exception> {
    let civil = CivilTime {
        hour: time.hour,
        minute: time.minute,
        second: 0,
        ..civil_time(zone, now / 1000)
    };
    Ok(moment(zone, civil)? * 1000)
}

/// Where the player looks for a time zone first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Region {
    Africa,
    America,
    Antarctica,
    Asia,
    Atlantic,
    Australia,
    Europe,
    Indian,
    Pacific,
    /// UTC alone, which belongs to no place.
    Utc,
}

impl Region {
    pub const ALL: [Self; 10] = [
        Self::Africa,
        Self::America,
        Self::Antarctica,
        Self::Asia,
        Self::Atlantic,
        Self::Australia,
        Self::Europe,
        Self::Indian,
        Self::Pacific,
        Self::Utc,
    ];

    /// The region of a time zone [`time_zones`] lists. The Arctic has a
    /// single one, that of Svalbard, in Norway.
    fn of(id: &str) -> Option<Self> {
        let area = id.split_once('/').map_or(id, |(area, _)| area);
        Some(match area {
            "Africa" => Self::Africa,
            "America" => Self::America,
            "Antarctica" => Self::Antarctica,
            "Asia" => Self::Asia,
            "Atlantic" => Self::Atlantic,
            "Australia" => Self::Australia,
            "Europe" | "Arctic" => Self::Europe,
            "Indian" => Self::Indian,
            "Pacific" => Self::Pacific,
            UTC => Self::Utc,
            _ => return None,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TimeZonesError {
    #[error("cannot read {}: {error}", path.display())]
    Table { path: PathBuf, error: io::Error },
    #[error("ICU cannot name the time zones: {0}")]
    Names(#[from] cxx::Exception),
}

/// The time zones the player chooses from, each under its city, with the
/// offsets of the moment they were listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeZones {
    regions: Vec<(Region, Vec<City>)>,
    /// The first time zone listed for the country of the language.
    of_language: Option<String>,
}

impl TimeZones {
    /// Every region, in the order of [`Region::ALL`], with its cities in the
    /// order of their names in `language`.
    pub fn regions(&self) -> &[(Region, Vec<City>)] {
        &self.regions
    }

    /// The place of the time zone `id`, or of the city it is an alias of, as
    /// indexes of a region and of its city. None for a time zone of no city,
    /// which the shell never sets.
    pub fn position(&self, id: &str) -> Option<(usize, usize)> {
        let canonical = canonical_time_zone(id);
        self.find(|city| city.id == id)
            .or_else(|| self.find(|city| canonical_time_zone(&city.id) == canonical))
    }

    /// The place, as [`Self::position`] tells it, of the city most likely for
    /// a player of the language: the first of its country.
    pub fn likely(&self) -> Option<(usize, usize)> {
        self.position(self.of_language.as_deref()?)
    }

    fn find(&self, wanted: impl Fn(&City) -> bool) -> Option<(usize, usize)> {
        self.regions
            .iter()
            .enumerate()
            .find_map(|(region, (_, cities))| Some((region, cities.iter().position(&wanted)?)))
    }
}

/// The time zones of the tz database that ICU knows, named in `language`.
pub fn time_zones(language: Language) -> Result<TimeZones, TimeZonesError> {
    let table = fs::read_to_string(ZONE_TABLE).map_err(|error| TimeZonesError::Table {
        path: ZONE_TABLE.into(),
        error,
    })?;
    let locale = language.locale();
    let country = locale.split_once('_').map(|(_, country)| country);
    let of_language = listed(&table)
        .find(|&(of, _)| Some(of) == country)
        .map(|(_, id)| id.to_owned());
    let mut ids: Vec<_> = listed(&table).map(|(_, id)| id.to_owned()).collect();
    ids.push(UTC.to_owned());
    let mut regions = Region::ALL.map(|region| (region, Vec::new()));
    for city in cities(locale, &ids, now_usec() / 1000)? {
        let region = Region::of(&city.id);
        if let Some((_, cities)) = regions.iter_mut().find(|(of, _)| Some(*of) == region) {
            cities.push(city);
        }
    }
    Ok(TimeZones {
        regions: regions.into(),
        of_language,
    })
}

/// The country and the id of each line in a table of the tz database: country,
/// coordinates, id and comments, separated by tabs.
fn listed(table: &str) -> impl Iterator<Item = (&str, &str)> {
    table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.split('\t');
            Some((fields.next()?, fields.nth(1)?))
        })
}

/// The city of the time zone `id`, whichever it is, named in `language`, with
/// the offset of a Julian day at noon UTC.
pub fn city(language: Language, id: &str, day: i64) -> Result<City, TimeZonesError> {
    let noon = (day - UNIX_EPOCH_DAY)
        .saturating_mul(MS_PER_DAY)
        .saturating_add(MS_PER_DAY / 2);
    Ok(city_of(language.locale(), id, noon)?)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::sync::mpsc;
    use std::thread;

    use async_io::block_on;
    use hearth_test_inputplumber::SystemBus;
    use hearth_test_timedated::FakeTimedated;
    use zbus::connection::Builder;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(10);
    const PARIS: &str = "Europe/Paris";

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn date(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    fn at(zone: &str, date: Date, hour: u8, minute: u8, second: u8) -> Result<i64, cxx::Exception> {
        let civil = CivilTime {
            year: date.year,
            month: date.month,
            day: date.day,
            hour,
            minute,
            second,
        };
        Ok(moment(zone, civil)? * 1000)
    }

    #[test]
    fn a_day_is_clamped_to_its_month() {
        for (from, to) in [
            (date(2026, 2, 31), date(2026, 2, 28)),
            (date(2028, 2, 31), date(2028, 2, 29)),
            (date(2000, 2, 30), date(2000, 2, 29)),
            (date(2100, 2, 29), date(2100, 2, 28)),
            (date(2026, 4, 31), date(2026, 4, 30)),
            (date(2026, 12, 31), date(2026, 12, 31)),
            (date(2026, 1, 0), date(2026, 1, 1)),
        ] {
            assert_eq!(from.clamped(), to, "{from:?}");
        }
    }

    #[test]
    fn a_date_keeps_the_time_of_day_across_summer_time() -> TestResult {
        // 22:15:30 UTC+2 in summer, UTC+1 in winter.
        let now = at("UTC", date(2026, 7, 14), 20, 15, 30)? + 123_456;
        assert_eq!(
            with_date(PARIS, now, date(2026, 12, 25))?,
            at("UTC", date(2026, 12, 25), 21, 15, 30)? + 123_456
        );
        // The date is the time zone's, not that of UTC.
        assert_eq!(
            with_time("Asia/Tokyo", now, Time { hour: 0, minute: 5 })?,
            at("UTC", date(2026, 7, 14), 15, 5, 0)?
        );
        Ok(())
    }

    #[test]
    fn a_time_that_is_skipped_moves_on_and_one_that_repeats_is_the_first() -> TestResult {
        let half_past_two = Time {
            hour: 2,
            minute: 30,
        };
        let spring = at(PARIS, date(2026, 3, 29), 12, 0, 0)?;
        let skipped = with_time(PARIS, spring, half_past_two)?;
        assert_eq!(skipped, at("UTC", date(2026, 3, 29), 1, 30, 0)?);
        assert_eq!(civil_time(PARIS, skipped / 1000).hour, 3);

        let autumn = at(PARIS, date(2026, 10, 25), 12, 0, 0)?;
        assert_eq!(
            with_time(PARIS, autumn, half_past_two)?,
            at("UTC", date(2026, 10, 25), 0, 30, 0)?
        );
        // A gap of half an hour, on Lord Howe Island.
        let howe = "Australia/Lord_Howe";
        let skipped = with_date(
            howe,
            at(howe, date(2026, 10, 3), 2, 15, 0)?,
            date(2026, 10, 4),
        )?;
        let civil = civil_time(howe, skipped / 1000);
        assert_eq!((civil.day, civil.hour, civil.minute), (4, 2, 45));
        Ok(())
    }

    #[test]
    fn a_date_or_time_that_does_not_exist_is_refused() {
        assert!(with_date(PARIS, 0, date(2026, 2, 29)).is_err());
        assert!(with_date(PARIS, 0, date(2026, 13, 1)).is_err());
        let late = Time {
            hour: 24,
            minute: 0,
        };
        assert!(with_time(PARIS, 0, late).is_err());
    }

    #[test]
    fn a_time_zone_unknown_to_icu_counts_as_utc() {
        assert_eq!(
            civil_time("Europe/Atlantis", 1_800_000_000_000),
            civil_time("UTC", 1_800_000_000_000)
        );
    }

    fn french() -> Language {
        Language::all()
            .find(|language| language.locale() == "fr_FR")
            .unwrap_or_default()
    }

    fn names(zones: &TimeZones, wanted: Region) -> Vec<&str> {
        zones
            .regions()
            .iter()
            .filter(|(region, _)| *region == wanted)
            .flat_map(|(_, cities)| cities)
            .map(|city| city.name.as_str())
            .collect()
    }

    #[test]
    fn cities_are_named_and_sorted_in_the_language() -> TestResult {
        let french = time_zones(french())?;
        let europe = names(&french, Region::Europe);
        assert!(europe.contains(&"Londres"), "{europe:?}");
        // A sort by code points puts the accent after every letter.
        let place = |name| europe.iter().position(|&city| city == name);
        let sorted = ["Andorre", "Athènes", "Londres", "Zurich"].map(place);
        assert!(sorted.iter().all(Option::is_some), "{europe:?}");
        assert!(sorted.is_sorted(), "{europe:?}");
        let atlantic = names(&french, Region::Atlantic);
        let place = |name| atlantic.iter().position(|&city| city == name);
        let sorted = ["Bermudes", "Îles Féroé", "Madère", "Reykjavik"].map(place);
        assert!(sorted.iter().all(Option::is_some), "{atlantic:?}");
        assert!(sorted.is_sorted(), "{atlantic:?}");

        let english = time_zones(Language::default())?;
        assert!(names(&english, Region::Europe).contains(&"London"));
        Ok(())
    }

    #[test]
    fn every_region_has_cities_and_none_is_there_twice() -> TestResult {
        let zones = time_zones(Language::default())?;
        let mut seen = HashSet::new();
        for (region, cities) in zones.regions() {
            assert!(!cities.is_empty(), "{region:?}");
            for city in cities {
                assert!(seen.insert(canonical_time_zone(&city.id)), "{city:?}");
                assert!(!city.id.starts_with("Etc/"), "{city:?}");
                assert!(!city.name.is_empty(), "{city:?}");
            }
        }
        assert_eq!(names(&zones, Region::Utc), ["UTC"]);
        assert!(names(&zones, Region::Europe).contains(&"Longyearbyen"));
        Ok(())
    }

    #[test]
    fn the_likely_city_is_in_the_country_of_the_language() -> TestResult {
        for (language, city) in [(french(), PARIS), (Language::default(), "Europe/London")] {
            let zones = time_zones(language)?;
            assert_eq!(zones.likely(), zones.position(city));
            assert!(zones.likely().is_some());
        }
        Ok(())
    }

    #[test]
    fn a_time_zone_is_found_by_its_id_and_its_aliases() -> TestResult {
        let zones = time_zones(Language::default())?;
        let found = |id| {
            let (region, city) = zones.position(id)?;
            Some(zones.regions()[region].1[city].id.as_str())
        };
        assert_eq!(found("Europe/Kyiv"), Some("Europe/Kyiv"));
        assert_eq!(found("Europe/Kiev"), Some("Europe/Kyiv"));
        assert_eq!(found("Etc/UTC"), Some("UTC"));
        assert_eq!(found("Etc/GMT+5"), None);
        assert_eq!(city(french(), "GB", UNIX_EPOCH_DAY)?.name, "Londres");
        assert_eq!(
            city(Language::default(), "Etc/GMT+5", UNIX_EPOCH_DAY)?,
            City {
                id: "Etc/GMT+5".into(),
                name: "GMT+5".into(),
                offset_minutes: -300,
            }
        );
        Ok(())
    }

    #[test]
    fn an_offset_follows_summer_time() -> TestResult {
        let offset = |zone, date| -> Result<i32, cxx::Exception> {
            Ok(city_of("en_GB", zone, at("UTC", date, 12, 0, 0)? / 1000)?.offset_minutes)
        };
        assert_eq!(offset(PARIS, date(2026, 1, 15))?, 60);
        assert_eq!(offset(PARIS, date(2026, 7, 15))?, 120);
        assert_eq!(offset("Asia/Kathmandu", date(2026, 7, 15))?, 345);
        assert_eq!(offset("America/St_Johns", date(2026, 1, 15))?, -210);
        Ok(())
    }

    #[test]
    fn a_change_of_the_time_zone_by_anyone_is_reported() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let timedated = FakeTimedated::start(bus.address())?;
        let connection = block_on(Builder::address(bus.address()).build())?;
        let (sender, reports) = mpsc::channel();
        thread::spawn(move || {
            block_on(async {
                // The test may have ended.
                let report = |zone| {
                    let _ = sender.send(zone);
                };
                follow(&connection, &report, || ()).await
            })
        });
        assert_eq!(reports.recv_timeout(TIMEOUT)?, "UTC");
        timedated.set_time_zone("Asia/Tokyo")?;
        assert_eq!(reports.recv_timeout(TIMEOUT)?, "Asia/Tokyo");
        assert_eq!(
            change_all(&bus, [ClockCommand::SetTimeZone(PARIS.into())])?,
            []
        );
        assert_eq!(reports.recv_timeout(TIMEOUT)?, PARIS);
        Ok(())
    }

    fn change_all<const N: usize>(
        bus: &SystemBus,
        commands: [ClockCommand; N],
    ) -> Result<Vec<ClockCommand>, Box<dyn std::error::Error>> {
        serve_all(bus, commands.map(Request::Change))
    }

    /// Serves `requests` on `bus`; returns the changes that failed.
    fn serve_all<const N: usize>(
        bus: &SystemBus,
        requests: [Request; N],
    ) -> Result<Vec<ClockCommand>, Box<dyn std::error::Error>> {
        let (sender, receiver) = async_channel::unbounded();
        for request in requests {
            sender.try_send(request)?;
        }
        drop(sender);
        let failed = RefCell::new(Vec::new());
        block_on(serve_through(
            async || Builder::address(bus.address()).build().await,
            receiver,
            |command, taken| {
                if !taken {
                    failed.borrow_mut().push(command);
                }
            },
        ));
        Ok(failed.into_inner())
    }

    #[test]
    fn the_clock_is_set_in_the_current_time_zone() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let timedated = FakeTimedated::start(bus.address())?;
        let kathmandu = "Asia/Kathmandu";
        let christmas = date(2030, 12, 25);
        let time = Time {
            hour: 14,
            minute: 30,
        };
        let failed = change_all(
            &bus,
            [
                ClockCommand::SetTimeZone(kathmandu.into()),
                ClockCommand::SetDate(christmas),
                ClockCommand::SetTime(time),
            ],
        )?;
        assert_eq!(failed, []);
        let times = timedated.times()?;
        let set: Vec<CivilTime> = times
            .iter()
            .map(|usec| civil_time(kathmandu, usec / 1000))
            .collect();
        let [by_date, by_time] = set.as_slice() else {
            return Err(format!("set {} times", set.len()).into());
        };
        assert_eq!(date(by_date.year, by_date.month, by_date.day), christmas);
        assert_eq!((by_time.hour, by_time.minute, by_time.second), (14, 30, 0));
        Ok(())
    }

    #[test]
    fn a_command_that_fails_is_reported_and_the_next_is_served() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let timedated = FakeTimedated::start(bus.address())?;
        let nowhere = ClockCommand::SetTimeZone("Europe/Atlantis".into());
        let never = ClockCommand::SetDate(date(2026, 2, 30));
        let next = ClockCommand::SetDate(date(2026, 2, 28));
        let failed = change_all(&bus, [nowhere.clone(), never.clone(), next])?;
        assert_eq!(failed, [nowhere, never]);
        assert_eq!(timedated.times()?.len(), 1);

        drop(timedated);
        let unserved = ClockCommand::SetTimeZone(PARIS.into());
        assert_eq!(change_all(&bus, [unserved.clone()])?, [unserved]);
        Ok(())
    }

    #[test]
    fn the_time_is_the_networks_once_a_server_has_answered() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let timedated = FakeTimedated::with_network_time(bus.address())?;
        let connection = block_on(Builder::address(bus.address()).build())?;
        let (sender, reports) = mpsc::channel();
        thread::spawn(move || {
            block_on(async {
                // The test may have ended.
                let mut report = |set| {
                    let _ = sender.send(set);
                };
                follow_network_time(&connection, &mut report, || ()).await
            })
        });
        let until = |wanted| -> TestResult {
            while reports.recv_timeout(TIMEOUT)? != wanted {}
            Ok(())
        };
        until(false)?;
        assert_eq!(serve_all(&bus, [Request::FollowNetwork(true)])?, []);
        timedated.time_server_answers()?;
        until(true)?;
        // On another network, whose server has not answered.
        assert_eq!(serve_all(&bus, [Request::FollowNetwork(true)])?, []);
        until(false)?;
        timedated.time_server_answers()?;
        until(true)?;
        assert_eq!(serve_all(&bus, [Request::FollowNetwork(false)])?, []);
        until(false)
    }

    #[test]
    fn the_player_sets_the_clock_while_no_time_server_answers() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let timedated = FakeTimedated::with_network_time(bus.address())?;
        let christmas = Request::Change(ClockCommand::SetDate(date(2030, 12, 25)));
        let follow = Request::FollowNetwork(true);
        assert_eq!(serve_all(&bus, [follow, christmas.clone()])?, []);
        assert_eq!(timedated.times()?.len(), 1);
        assert!(timedated.follows_network()?, "it still waits for an answer");

        let leave = Request::FollowNetwork(false);
        assert_eq!(serve_all(&bus, [leave, christmas])?, []);
        assert_eq!(timedated.times()?.len(), 2);
        assert!(!timedated.follows_network()?);
        Ok(())
    }

    #[test]
    fn timesyncd_runs_again_though_the_clock_stays_as_it_was() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let timedated = FakeTimedated::with_network_time(bus.address())?;
        let before_the_epoch = ClockCommand::SetDate(date(1960, 1, 1));
        let failed = serve_all(
            &bus,
            [
                Request::FollowNetwork(true),
                Request::Change(before_the_epoch.clone()),
            ],
        )?;
        assert_eq!(failed, [before_the_epoch]);
        assert!(timedated.follows_network()?);
        Ok(())
    }
}
