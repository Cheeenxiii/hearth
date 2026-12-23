//! The language of the failure screen, chosen by the system locale (ADR 0030).

use hearth_system::bus::system;
use hearth_system::locale;

// `TRANSLATIONS`, every translation of the screen by its locale without the
// encoding, and `SOURCE`, the place there of the source text's.
include!(concat!(env!("OUT_DIR"), "/translations.rs"));

/// A language the screen is translated into.
#[derive(Debug, Clone, Copy)]
pub struct Language {
    pub locale: &'static str,
    /// In the form QTranslator loads.
    pub translation: &'static [u8],
}

impl Default for Language {
    /// The language of the source text.
    fn default() -> Self {
        Self::at(SOURCE)
    }
}

impl Language {
    /// The language of the system, or else that of the source text.
    pub async fn of_system() -> zbus::Result<Self> {
        let system = locale::read(&locale::localed(&system().await?).await?).await?;
        let offered = TRANSLATIONS.iter().map(|&(locale, _)| locale);
        Ok(locale::preferred(&system, offered).map_or_else(Self::default, Self::at))
    }

    fn at(place: usize) -> Self {
        let (locale, translation) = TRANSLATIONS[place];
        Self {
            locale,
            translation,
        }
    }
}
