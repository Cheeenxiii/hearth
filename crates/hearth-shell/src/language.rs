//! The languages of the interface, and the system locale that chooses among
//! them. localed owns the locale: the shell keeps no copy (ADR 0030).

use std::sync::LazyLock;

use async_channel::Receiver;
use async_io::Timer;
use futures_util::StreamExt;
use tracing::{error, info};
use zbus::Connection;
use zbus::fdo::PropertiesProxy;
use zbus::proxy::CacheProperties;

use crate::bridge::language::{language_name, twelve_hour_clock};
use crate::bus::{RECONNECT_AFTER, system};
use crate::settings::HourCycle;

const DESTINATION: &str = "org.freedesktop.locale1";
const PATH: &str = "/org/freedesktop/locale1";
const INTERFACE: &str = "org.freedesktop.locale1";

// `TRANSLATIONS`, every translation of the interface by its locale without the
// encoding, and `SOURCE`, the place there of the source text's.
include!(concat!(env!("OUT_DIR"), "/translations.rs"));

/// A language the interface is translated into: a file of `translations/`,
/// `hearth_<locale>.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Language(usize);

impl Default for Language {
    /// The language of the source text, and of a console that has not been
    /// given one.
    fn default() -> Self {
        Self(SOURCE)
    }
}

impl Language {
    pub fn all() -> impl Iterator<Item = Self> {
        (0..TRANSLATIONS.len()).map(Self)
    }

    /// Its locale, without the encoding. The country sets the formats of the
    /// time and the date.
    pub fn locale(self) -> &'static str {
        TRANSLATIONS[self.0].0
    }

    /// Its translation, in the form QTranslator loads.
    pub fn translation(self) -> &'static [u8] {
        TRANSLATIONS[self.0].1
    }

    /// Its name in itself: "Français".
    pub fn name(self) -> &'static str {
        static NAMES: LazyLock<Vec<String>> = LazyLock::new(|| {
            Language::all()
                .map(|language| {
                    language_name(language.locale()).unwrap_or_else(|error| {
                        error!(language = language.locale(), %error, "cannot name a language");
                        language.locale().to_owned()
                    })
                })
                .collect()
        });
        &NAMES[self.0]
    }

    /// The hour cycle of its country.
    pub fn hour_cycle(self) -> HourCycle {
        static CYCLES: LazyLock<Vec<HourCycle>> = LazyLock::new(|| {
            Language::all()
                .map(|language| match twelve_hour_clock(language.locale()) {
                    Ok(true) => HourCycle::Twelve,
                    Ok(false) => HourCycle::TwentyFour,
                    Err(error) => {
                        error!(language = language.locale(), %error, "no hour cycle");
                        HourCycle::TwentyFour
                    }
                })
                .collect()
        });
        CYCLES[self.0]
    }

    /// The language of a system locale, a list of assignments as in
    /// locale.conf(5): the translation for that locale, or else for its
    /// language in another country, or else the source text.
    fn of_system(locale: &[String]) -> Self {
        let code = |locale: &str| locale.split('_').next().map(str::to_owned);
        let Some(system) = locale
            .iter()
            .find_map(|assignment| assignment.strip_prefix("LANG="))
            .and_then(|locale| locale.split(['.', '@']).next())
        else {
            return Self::default();
        };
        Self::all()
            .find(|language| language.locale() == system)
            .or_else(|| Self::all().find(|language| code(language.locale()) == code(system)))
            .unwrap_or_default()
    }
}

/// The language of the system.
pub async fn current() -> zbus::Result<Language> {
    read(&localed(&system().await?).await?).await
}

/// Gives the system the languages asked for, and reports whether it took each.
pub async fn serve(choices: Receiver<Language>, report: impl Fn(Language, bool)) {
    while let Ok(language) = choices.recv().await {
        let done = set(language).await.inspect_err(|error| {
            error!(language = language.locale(), %error, "cannot set the system locale");
        });
        report(language, done.is_ok());
    }
}

async fn set(language: Language) -> zbus::Result<()> {
    choose(&localed(&system().await?).await?, language).await
}

async fn choose(localed: &zbus::Proxy<'_>, language: Language) -> zbus::Result<()> {
    let locale = [format!("LANG={}.UTF-8", language.locale())];
    let interactive = false;
    localed
        .call_method("SetLocale", &(&locale[..], interactive))
        .await?;
    Ok(())
}

/// Reports the language of the system, now and at each change, for as long as
/// the process lives.
pub async fn watch(report: impl Fn(Language)) {
    let mut lost = false;
    loop {
        let result = match system().await {
            Ok(bus) => follow(&bus, &report, || lost = false).await,
            Err(error) => Err(error),
        };
        if !std::mem::replace(&mut lost, true) {
            let error = result.err().map(|error| error.to_string());
            error!(
                error,
                "cannot follow the system locale: the language stays as it is"
            );
        }
        Timer::after(RECONNECT_AFTER).await;
    }
}

/// Follows localed until the bus connection ends; `following` runs once it
/// does. localed exits when idle, and starts again for the next call: only
/// its own signal tells of a change.
async fn follow(
    bus: &Connection,
    report: &impl Fn(Language),
    following: impl FnOnce(),
) -> zbus::Result<()> {
    let localed = localed(bus).await?;
    let properties = PropertiesProxy::new(bus, DESTINATION, PATH).await?;
    let mut changes = properties.receive_properties_changed().await?;
    report(read(&localed).await?);
    following();
    while changes.next().await.is_some() {
        report(read(&localed).await?);
    }
    Ok(())
}

async fn localed(bus: &Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::proxy::Builder::new(bus)
        .destination(DESTINATION)
        .path(PATH)
        .interface(INTERFACE)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

async fn read(localed: &zbus::Proxy<'_>) -> zbus::Result<Language> {
    let locale: Vec<String> = localed.get_property("Locale").await?;
    let language = Language::of_system(&locale);
    info!(?locale, language = language.locale(), "system locale");
    Ok(language)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use async_io::block_on;
    use hearth_test_inputplumber::SystemBus;
    use hearth_test_localed::FakeLocaled;
    use zbus::connection::Builder;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(10);

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn the_language_follows_the_system_locale() {
        for (locale, language) in [
            (&[][..], "en_GB"),
            (&["LANG=C.UTF-8"], "en_GB"),
            (&["LANG=en_US.UTF-8"], "en_GB"),
            (&["LANG=fr_FR.UTF-8"], "fr_FR"),
            (&["LANG=fr_CA"], "fr_FR"),
            (&["LC_TIME=en_GB.UTF-8", "LANG=fr"], "fr_FR"),
            (&["LANG=fro_FR.UTF-8"], "en_GB"),
            (&["LC_TIME=fr_FR.UTF-8"], "en_GB"),
        ] {
            let locale: Vec<String> = locale.iter().map(|&part| part.to_owned()).collect();
            assert_eq!(
                Language::of_system(&locale).locale(),
                language,
                "{locale:?}"
            );
        }
    }

    #[test]
    fn a_language_becomes_the_system_locale_unless_refused() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let connection = block_on(Builder::address(bus.address()).build())?;
        let localed = block_on(localed(&connection))?;
        assert!(block_on(choose(&localed, Language::default())).is_err());
        let _running = FakeLocaled::start(bus.address())?;
        for language in Language::all() {
            block_on(choose(&localed, language))?;
            assert_eq!(block_on(read(&localed))?, language);
        }
        Ok(())
    }

    #[test]
    fn languages_are_named_in_themselves() {
        let names: Vec<_> = Language::all().map(Language::name).collect();
        assert_eq!(names, ["English", "Français"]);
        assert!(Language::all().all(|language| language.hour_cycle() == HourCycle::TwentyFour));
    }

    #[test]
    fn a_change_of_the_system_locale_is_reported() -> TestResult {
        let dir = tempfile::tempdir()?;
        let bus = SystemBus::start(dir.path())?;
        let localed = FakeLocaled::start(bus.address())?;
        let connection = block_on(Builder::address(bus.address()).build())?;
        let (sender, reports) = mpsc::channel();
        thread::spawn(move || {
            block_on(async {
                // The test may have ended.
                let report = |language| {
                    let _ = sender.send(language);
                };
                follow(&connection, &report, || ()).await
            })
        });
        assert_eq!(reports.recv_timeout(TIMEOUT)?, Language::default());
        for language in Language::all().chain([Language::default()]) {
            localed.set_locale(&format!("{}.UTF-8", language.locale()))?;
            assert_eq!(reports.recv_timeout(TIMEOUT)?, language);
        }
        Ok(())
    }
}
