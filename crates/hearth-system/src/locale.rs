//! The system locale, which chooses the language of the interface. localed owns
//! it (ADR 0030). Until one is chosen, the language of the firmware stands for
//! it.

use std::fs;
use std::io;
use std::path::Path;

use tracing::warn;
use zbus::Connection;
use zbus::proxy::CacheProperties;

pub const DESTINATION: &str = "org.freedesktop.locale1";
pub const PATH: &str = "/org/freedesktop/locale1";
const INTERFACE: &str = "org.freedesktop.locale1";

/// The language chosen in the setup of the firmware: the `PlatformLang` variable
/// of the UEFI specification, as efivarfs shows it.
const FIRMWARE_LANGUAGE: &str =
    "/sys/firmware/efi/efivars/PlatformLang-8be4df61-93ca-11d2-aa0d-00e098032b8c";
/// The attributes that efivarfs puts before the value of a variable.
const ATTRIBUTES_SIZE: usize = 4;

pub async fn localed(bus: &Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::proxy::Builder::new(bus)
        .destination(DESTINATION)
        .path(PATH)
        .interface(INTERFACE)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

/// The system locale, a list of assignments as in locale.conf(5), or the
/// language of the firmware in that form while none is chosen.
pub async fn read(localed: &zbus::Proxy<'_>) -> zbus::Result<Vec<String>> {
    let system: Vec<String> = localed.get_property("Locale").await?;
    if is_chosen(&system) {
        return Ok(system);
    }
    Ok(firmware_language(Path::new(FIRMWARE_LANGUAGE))
        .map_or(system, |language| vec![format!("LANG={language}")]))
}

/// Whether `system` names a language. `C`, which systemd assumes without a
/// locale.conf, is none.
fn is_chosen(system: &[String]) -> bool {
    lang(system).is_some_and(|locale| !matches!(locale, "" | "C" | "POSIX"))
}

/// The locale that `LANG` gives in `system`, without its encoding.
fn lang(system: &[String]) -> Option<&str> {
    system
        .iter()
        .find_map(|assignment| assignment.strip_prefix("LANG="))
        .and_then(|locale| locale.split(['.', '@']).next())
}

/// The language that the firmware keeps in `variable`, as a locale. None on a
/// machine without UEFI, or whose firmware keeps none.
fn firmware_language(variable: &Path) -> Option<String> {
    let content = fs::read(variable)
        .inspect_err(|error| {
            if error.kind() != io::ErrorKind::NotFound {
                warn!(%error, "cannot read the language of the firmware");
            }
        })
        .ok()?;
    let tag = content
        .get(ATTRIBUTES_SIZE..)?
        .split(|&byte| byte == 0)
        .next()?;
    let tag = str::from_utf8(tag).ok().filter(|tag| !tag.is_empty())?;
    Some(tag.replace('-', "_"))
}

/// The place in `offered`, locales without their encoding, of the one for the
/// system locale `system`, or else for its language in another country.
pub fn preferred<'a>(
    system: &[String],
    offered: impl Iterator<Item = &'a str> + Clone,
) -> Option<usize> {
    let language = |locale: &str| locale.split('_').next().map(str::to_owned);
    let system = lang(system)?;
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
    fn a_system_without_a_language_has_chosen_none() {
        for (system, chosen) in [
            (&[][..], false),
            (&["LANG="], false),
            (&["LANG=C.UTF-8"], false),
            (&["LC_TIME=fr_FR.UTF-8"], false),
            (&["LANG=en_GB.UTF-8"], true),
            (&["LANG=de_DE.UTF-8"], true),
        ] {
            let system: Vec<String> = system.iter().map(|&part| part.to_owned()).collect();
            assert_eq!(is_chosen(&system), chosen, "{system:?}");
        }
    }

    #[test]
    fn the_language_of_the_firmware_is_read_as_a_locale() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let variable = dir.path().join("PlatformLang");
        assert_eq!(firmware_language(&variable), None);
        for (content, language) in [
            (&b"\x07\0\0\0fr-FR\0"[..], Some("fr_FR")),
            (b"\x07\0\0\0fr", Some("fr")),
            (b"\x07\0\0\0\0", None),
            (b"\x07\0\0\0\xff\xfe\0", None),
            (b"\x07\0", None),
        ] {
            fs::write(&variable, content)?;
            assert_eq!(firmware_language(&variable).as_deref(), language);
        }
        Ok(())
    }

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
