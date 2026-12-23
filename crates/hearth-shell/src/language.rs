//! What ICU knows of the languages of the interface.

use std::collections::HashMap;
use std::sync::LazyLock;

use hearth_system::language::Language;
use tracing::error;

use crate::bridge::language::{language_name, twelve_hour_clock};
use crate::settings::HourCycle;

/// The name of a language in itself: "Français".
pub fn name(language: Language) -> &'static str {
    static NAMES: LazyLock<HashMap<Language, String>> = LazyLock::new(|| {
        Language::all()
            .filter_map(|language| match language_name(language.locale()) {
                Ok(name) => Some((language, name)),
                Err(error) => {
                    error!(language = language.locale(), %error, "cannot name a language");
                    None
                }
            })
            .collect()
    });
    NAMES
        .get(&language)
        .map_or(language.locale(), String::as_str)
}

/// The hour cycle of its country.
pub fn hour_cycle(language: Language) -> HourCycle {
    static CYCLES: LazyLock<HashMap<Language, HourCycle>> = LazyLock::new(|| {
        Language::all()
            .map(|language| {
                let cycle = match twelve_hour_clock(language.locale()) {
                    Ok(true) => HourCycle::Twelve,
                    Ok(false) => HourCycle::TwentyFour,
                    Err(error) => {
                        error!(language = language.locale(), %error, "no hour cycle");
                        HourCycle::TwentyFour
                    }
                };
                (language, cycle)
            })
            .collect()
    });
    CYCLES
        .get(&language)
        .copied()
        .unwrap_or(HourCycle::TwentyFour)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_named_in_themselves() {
        let names: Vec<_> = Language::all().map(name).collect();
        assert_eq!(names, ["English", "Français"]);
        assert!(Language::all().all(|language| hour_cycle(language) == HourCycle::TwentyFour));
    }
}
