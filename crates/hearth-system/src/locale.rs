//! The system locale, which chooses the language of the interface. localed owns
//! it (ADR 0030).

use zbus::Connection;
use zbus::proxy::CacheProperties;

pub const DESTINATION: &str = "org.freedesktop.locale1";
pub const PATH: &str = "/org/freedesktop/locale1";
const INTERFACE: &str = "org.freedesktop.locale1";

pub async fn localed(bus: &Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::proxy::Builder::new(bus)
        .destination(DESTINATION)
        .path(PATH)
        .interface(INTERFACE)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// The system locale, a list of assignments as in locale.conf(5).
pub async fn read(localed: &zbus::Proxy<'_>) -> zbus::Result<Vec<String>> {
    localed.get_property("Locale").await
}

/// The place in `offered`, locales without their encoding, of the one for the
/// system locale `system`, or else for its language in another country.
pub fn preferred<'a>(
    system: &[String],
    offered: impl Iterator<Item = &'a str> + Clone,
) -> Option<usize> {
    let language = |locale: &str| locale.split('_').next().map(str::to_owned);
    let system = system
        .iter()
        .find_map(|assignment| assignment.strip_prefix("LANG="))
        .and_then(|locale| locale.split(['.', '@']).next())?;
    offered
        .clone()
        .position(|locale| locale == system)
        .or_else(|| {
            offered
                .clone()
                .position(|locale| language(locale) == language(system))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locale_of_the_system_chooses_among_those_offered() {
        for (system, chosen) in [
            (&[][..], None),
            (&["LANG=C.UTF-8"], None),
            (&["LANG=en_US.UTF-8"], Some("en_GB")),
            (&["LANG=fr_FR.UTF-8"], Some("fr_FR")),
            (&["LANG=fr_CA"], Some("fr_FR")),
            (&["LC_TIME=en_GB.UTF-8", "LANG=fr"], Some("fr_FR")),
            (&["LANG=fro_FR.UTF-8"], None),
            (&["LC_TIME=fr_FR.UTF-8"], None),
        ] {
            let system: Vec<String> = system.iter().map(|&part| part.to_owned()).collect();
            let offered = ["en_GB", "fr_FR"];
            assert_eq!(
                preferred(&system, offered.into_iter()).map(|place| offered[place]),
                chosen,
                "{system:?}"
            );
        }
    }
}
