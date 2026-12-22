# 0030: Interface translations with Qt Linguist, following the system locale

Status: accepted (2026-12-22)

## Context
The interface is written in English and must exist in other languages, French first. The language is chosen at first boot and in Settings, and changes at once, without a restart ([lifecycle.md](../design/lifecycle.md#first-boot), [content.md](../design/content.md#language-and-region)). [ADR 0015](0015-text-is-a-client-surface.md) makes the system locale the only record of it. The strings are in QML, with a few in C++; the Rust state holds none, it publishes values that the view words. Several changes to the interface are in progress at any time, so a string without its translation must be found by a machine.

## Decision
- **Qt Linguist.** Strings are marked with `qsTr` and `tr`. `crates/hearth-shell/translations/hearth_<language>.ts` holds the translations. The build compiles them with `lrelease`, and the shell's binary contains the result, so a console never lacks the file of a language it offers.
- **Plural forms** go through `%n` (`qsTr("%n games", "", count)`), never through a comparison with 1: each language has its own number of forms. `hearth_en.ts` holds the English forms and nothing else.
- **The check.** `cargo xtask translations check`, in CI, extracts the strings with `lupdate` and fails when a file differs from the sources, when a string has no translation, or when a translation does not show the same values (`%1`, `%n`). A change to a string therefore carries its translations. The files have no line numbers, so that moving code does not change them.
- **The system locale decides, live.** The shell reads localed's `Locale` at startup and follows its changes. Setting the language means calling localed; the interface changes because the locale did, whoever changed it. On a change the shell replaces the translation and the default locale, which sets the formats of the time and the date, then has the QML engine evaluate every translated string again.
- **One region per language**: English is `en_GB` and French `fr_FR`. A locale of another region gets the translation of its language and these formats. A locale without a translation gets English.
- **The image contains the glibc locales** of these languages, because localed refuses a locale that is not installed.

## Alternatives rejected
- **gettext**: a second extraction tool and a runtime library beside the ones Qt already has; QML needs a wrapper to use it.
- **Fluent**: better for agreement and gender, but QML has no binding for it, and its strings are named by keys, which moves the English text out of the views.
- **Text in the Rust state**: the state machine would depend on the language, and its tests on the wording.
- **Reading `LANG` from the environment**: the user manager keeps the value of its own start, so a shell that restarts after a change would come back in the previous language.
- **Files of translations beside the binary**: a path to configure and a file that may be missing, to save a few kilobytes.

## Consequences
- The build needs `lrelease` and the check `lupdate`, both from Qt's tools (`qt6-tools` in the image's build).
- A new language is a `.ts` file, a value of `Language` and a locale in the image's build script.
- Every pull request that changes a string touches the `.ts` files. Conflicts are resolved by keeping both sides and running `cargo xtask translations update`.
- The captures of `cargo xtask shell-screens` switch to French before a game plays, so its layout checks also run on the longer strings.
- The last-resort sentence of [ADR 0015](0015-text-is-a-client-surface.md) stays in English.

## What would change it
A language whose sentences need more than plural forms, or a part of the interface that is not Qt.
