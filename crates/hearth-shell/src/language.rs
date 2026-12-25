//! The languages of the interface, and the system locale that chooses among
//! them. localed owns the locale: the shell keeps no copy (ADR 0030).

use std::sync::LazyLock;

use async_channel::Receiver;
use async_io::Timer;
use futures_util::StreamExt;
use hearth_games::Games;
use hearth_system::bus::{RECONNECT_AFTER, system};
use hearth_system::locale::{self, localed};
use tracing::{error, info};
use zbus::Connection;
use zbus::fdo::PropertiesProxy;

use crate::bridge::language::{language_name, twelve_hour_clock};
use crate::settings::HourCycle;

// `TRANSLATIONS`, every translation of the interface by its locale without the
// encoding, and `SOURCE`, the place there of the source text's.
include!(concat!(env!("OUT_DIR"), "/translations.rs"));

/// A language the interface is translated into: a file of `translations/`,
/// `hearth_<locale>.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Language(usize);

impl Default for Language {
    /// The language of the source text, for a console whose language is
    /// unknown or not offered.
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

    /// Its code, without the country: no two translations are of one language.
    pub fn code(self) -> &'static str {
        let locale = self.locale();
        locale.split_once('_').map_or(locale, |(code, _)| code)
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
    fn of_system(system: &[String]) -> Self {
        let offered = TRANSLATIONS.iter().map(|&(locale, _)| locale);
        locale::preferred(system, offered).map_or_else(Self::default, Self)
    }
}

/// The language of the system, or of the firmware until one is chosen.
pub async fn current() -> zbus::Result<Language> {
    read(&localed(&system().await?).await?).await
}

/// Gives the system the languages asked for, and the games started after, and reports whether
/// the system took each.
pub async fn serve(choices: Receiver<Language>, games: Games, report: impl Fn(Language, bool)) {
    while let Ok(language) = choices.recv().await {
        let done = set(language).await.inspect_err(|error| {
            error!(language = language.locale(), %error, "cannot set the system locale");
        });
        if done.is_ok()
            && let Err(error) = games.set_locale(&system_locale(language)).await
        {
            error!(language = language.locale(), %error, "cannot set the locale of the games");
        }
        report(language, done.is_ok());
    }
}

async fn set(language: Language) -> zbus::Result<()> {
    choose(&localed(&system().await?).await?, language).await
}

fn system_locale(language: Language) -> String {
    format!("{}.UTF-8", language.locale())
}

async fn choose(localed: &zbus::Proxy<'_>, language: Language) -> zbus::Result<()> {
    let locale = [format!("LANG={}", system_locale(language))];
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
    let properties = PropertiesProxy::new(bus, locale::DESTINATION, locale::PATH).await?;
    let mut changes = properties.receive_properties_changed().await?;
    report(read(&localed).await?);
    following();
    while changes.next().await.is_some() {
        report(read(&localed).await?);
    }
    Ok(())
}

async fn read(localed: &zbus::Proxy<'_>) -> zbus::Result<Language> {
    let locale = locale::read(localed).await?;
    let language = Language::of_system(&locale);
    info!(?locale, language = language.locale(), "system locale");
    Ok(language)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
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
            (&["LANG=fr_CA.UTF-8"][..], "fr_FR"),
            (&["LANG=C.UTF-8"], "en_GB"),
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
    fn a_code_names_one_language() {
        let codes: HashSet<_> = Language::all().map(Language::code).collect();
        assert_eq!(codes.len(), Language::all().count());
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
        localed.set_locale("en_GB.UTF-8")?;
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
