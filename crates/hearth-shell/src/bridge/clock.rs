//! ICU's time zones (`cpp/time_zone.h`): the names of their cities, and civil
//! time. Moments are in milliseconds since the Unix epoch.

pub use ffi::{City, CivilTime, canonical_time_zone, cities, city, civil_time, moment};

#[cxx::bridge(namespace = "hearth")]
mod ffi {
    /// A date and time of day in some time zone.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct CivilTime {
        year: i32,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
        second: u8,
    }

    /// The city that stands for a time zone.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct City {
        /// The time zone, as timedated takes it: "Europe/London".
        id: String,
        /// In the language of the interface: "Londres".
        name: String,
        /// The current offset from UTC, summer time included.
        offset_minutes: i32,
    }

    // SAFETY: the declarations match cpp/time_zone.h.
    unsafe extern "C++" {
        include!("hearth-shell/time_zone.h");

        #[rust_name = "canonical_time_zone"]
        fn canonicalTimeZone(id: &str) -> String;
        #[rust_name = "civil_time"]
        fn civilTime(zone: &str, moment: i64) -> CivilTime;
        fn moment(zone: &str, civil: CivilTime) -> Result<i64>;
        fn city(locale: &str, zone: &str, moment: i64) -> Result<City>;
        fn cities(locale: &str, zones: &[String], moment: i64) -> Result<Vec<City>>;
    }
}
