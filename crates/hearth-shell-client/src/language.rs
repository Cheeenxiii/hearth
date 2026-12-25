//! The language of a program in the shell's place, chosen by the system locale
//! (ADR 0030).

use hearth_system::bus::system;
use hearth_system::locale;

/// The translations of a program, as `hearth_qt_build::compile_translations`
/// lists them.
#[derive(Debug, Clone, Copy)]
pub struct Translations {
    /// Each by its locale without the encoding.
    pub all: &'static [(&'static str, &'static [u8])],
    /// The place of the source text's.
    pub source: usize,
}

/// A language that a program is translated into.
#[derive(Debug, Clone, Copy)]
pub struct Language {
    pub locale: &'static str,
    /// In the form QTranslator loads.
    pub translation: &'static [u8],
}

impl Translations {
    /// The language of the source text.
    pub fn source_language(&self) -> Language {
        self.at(self.source)
    }

    /// The language of the system, or else that of the source text.
    pub async fn system_language(&self) -> zbus::Result<Language> {
        let system = locale::read(&locale::localed(&system().await?).await?).await?;
        let offered = self.all.iter().map(|&(locale, _)| locale);
        Ok(locale::preferred(&system, offered)
            .map_or_else(|| self.source_language(), |place| self.at(place)))
    }

    fn at(&self, place: usize) -> Language {
        let (locale, translation) = self.all[place];
        Language {
            locale,
            translation,
        }
    }
}
