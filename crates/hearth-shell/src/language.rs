//! The languages of the interface, and the system locale that chooses among
//! them. localed owns the locale: the shell keeps no copy (ADR 0029).

use async_io::Timer;
use futures_util::StreamExt;
use tracing::{error, info};
use zbus::Connection;
use zbus::fdo::PropertiesProxy;
use zbus::proxy::CacheProperties;

use crate::bus::{RECONNECT_AFTER, system};

const DESTINATION: &str = "org.freedesktop.locale1";
const PATH: &str = "/org/freedesktop/locale1";
const INTERFACE: &str = "org.freedesktop.locale1";

/// A language the interface is translated into, `translations/hearth_*.ts`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Language {
    /// The language of the source text, and of a console that has not been
    /// given one.
    #[default]
    English,
    French,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::French];

    /// Its locale, without the encoding. The country sets the formats of the
    /// time and the date.
    pub fn locale(self) -> &'static str {
        match self {
            Self::English => "en_GB",
            Self::French => "fr_FR",
        }
    }

    /// Its translation, in the form QTranslator loads. English has one for its
    /// plural forms.
    pub fn translation(self) -> &'static [u8] {
        match self {
            Self::English => {
                include_bytes!(concat!(env!("OUT_DIR"), "/translations/hearth_en.qm"))
            }
            Self::French => {
                include_bytes!(concat!(env!("OUT_DIR"), "/translations/hearth_fr.qm"))
            }
        }
    }

    /// The language of a system locale, a list of assignments as in
    /// locale.conf(5). English stands for a language without a translation.
    fn of_system(locale: &[String]) -> Self {
        let code = |locale: &str| locale.split(['_', '.', '@']).next().map(str::to_owned);
        let system = locale
            .iter()
            .find_map(|assignment| assignment.strip_prefix("LANG="))
            .and_then(code);
        Self::ALL
            .into_iter()
            .find(|language| code(language.locale()) == system)
            .unwrap_or_default()
    }
}

/// The language of the system.
pub async fn current() -> zbus::Result<Language> {
    read(&localed(&system().await?).await?).await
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
    info!(?locale, ?language, "system locale");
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
            (&[][..], Language::English),
            (&["LANG=C.UTF-8"], Language::English),
            (&["LANG=en_US.UTF-8"], Language::English),
            (&["LANG=fr_FR.UTF-8"], Language::French),
            (&["LANG=fr_CA"], Language::French),
            (&["LC_TIME=en_GB.UTF-8", "LANG=fr"], Language::French),
            (&["LANG=fro_FR.UTF-8"], Language::English),
            (&["LC_TIME=fr_FR.UTF-8"], Language::English),
        ] {
            let locale: Vec<String> = locale.iter().map(|&part| part.to_owned()).collect();
            assert_eq!(Language::of_system(&locale), language, "{locale:?}");
        }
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
        assert_eq!(reports.recv_timeout(TIMEOUT)?, Language::English);
        for language in [Language::French, Language::English] {
            localed.set_locale(&format!("{}.UTF-8", language.locale()))?;
            assert_eq!(reports.recv_timeout(TIMEOUT)?, language);
        }
        Ok(())
    }
}
