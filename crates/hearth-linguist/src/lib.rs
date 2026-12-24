//! The translations of an interface written in English, kept with Qt Linguist's
//! tools (ADR 0030).
//!
//! The crate of the interface has its strings in `qml` and `cpp`, and one
//! `translations/<program>_<locale>.ts` for each language. That of English
//! holds plural forms only; every other holds all the strings.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf, absolute};
use std::process::Command;

use anyhow::{Context, Result, bail};

const SOURCES: [&str; 2] = ["qml", "cpp"];

/// A translation of an interface.
#[derive(Debug)]
pub struct Translation {
    pub locale: String,
    /// Its `.ts` file, or its `.qm` file once compiled.
    pub file: PathBuf,
}

impl Translation {
    /// Whether its language is that of the source text.
    pub fn is_source(&self) -> bool {
        self.locale.split('_').next() == Some("en")
    }
}

/// Compiles the translations of the crate at `root` into `out`, in the order of
/// their locales. For its build script, which Cargo runs again when they change.
pub fn compile(root: &Path, out: &Path) -> Result<Vec<Translation>> {
    println!(
        "cargo:rerun-if-changed={}",
        root.join("translations").display()
    );
    println!("cargo:rerun-if-env-changed=QMAKE");
    let lrelease = host_tool("lrelease")?;
    translations(root)?
        .into_iter()
        .map(|Translation { locale, file }| {
            let compiled = out
                .join(file.file_name().unwrap_or_default())
                .with_extension("qm");
            run(Command::new(&lrelease)
                .args(["-silent", "-nounfinished"])
                .arg(&file)
                .arg("-qm")
                .arg(&compiled))?;
            Ok(Translation {
                locale,
                file: compiled,
            })
        })
        .collect()
}

/// Adds the new strings of the crate `name`, at `root`, to its translation
/// files, to translate by hand, and drops those its interface no longer has.
pub fn update(root: &Path, name: &str) -> Result<()> {
    let root = absolute(root)?;
    translations(&root)?
        .iter()
        .try_for_each(|translation| extract(&root, name, translation))
}

/// Checks that the translation files of the crate `name`, at `root`, hold the
/// strings of its interface, all translated.
pub fn check(root: &Path, name: &str) -> Result<()> {
    let root = absolute(root)?;
    let work = tempfile::tempdir()?;
    let mut failures = Vec::new();
    for Translation { locale, file } in translations(&root)? {
        let file_name = file.file_name().unwrap_or_default();
        let extracted = Translation {
            locale,
            file: work.path().join(file_name),
        };
        fs::copy(&file, &extracted.file)?;
        extract(&root, name, &extracted)?;
        let text = fs::read_to_string(&extracted.file)?;
        let file_name = file_name.to_string_lossy();
        if text != fs::read_to_string(&file)? {
            failures.push(format!("{file_name} is out of date: update it"));
        }
        failures.extend(
            incomplete(&text)
                .with_context(|| format!("cannot read {file_name}"))?
                .iter()
                .map(|failure| format!("{file_name}: {failure}")),
        );
    }
    if !failures.is_empty() {
        bail!("{}", failures.join("\n"));
    }
    Ok(())
}

/// The locales that the crate at `root` has translations for.
pub fn locales(root: &Path) -> Result<Vec<String>> {
    Ok(translations(root)?
        .into_iter()
        .map(|translation| translation.locale)
        .collect())
}

/// The translation files of the crate at `root`, in the order of their locales.
fn translations(root: &Path) -> Result<Vec<Translation>> {
    let directory = root.join("translations");
    let mut translations = fs::read_dir(&directory)
        .with_context(|| format!("cannot read {}", directory.display()))?
        .map(|entry| {
            let file = entry?.path();
            let locale = file
                .file_name()
                .and_then(|name| name.to_str()?.strip_suffix(".ts")?.split_once('_'))
                .map(|(_, locale)| locale.to_owned())
                .with_context(|| format!("{} is not <program>_<locale>.ts", file.display()))?;
            Ok(Translation { locale, file })
        })
        .collect::<Result<Vec<_>>>()?;
    translations.sort_by(|one, other| one.locale.cmp(&other.locale));
    if !translations.iter().any(Translation::is_source) {
        bail!(
            "{} has no file for the plural forms of the source text",
            directory.display()
        );
    }
    Ok(translations)
}

/// Brings a translation file up to date with the strings of the sources.
fn extract(root: &Path, name: &str, translation: &Translation) -> Result<()> {
    // cxx-qt-build exports the headers under the name of the crate.
    let includes = tempfile::tempdir()?;
    symlink(root.join("cpp"), includes.path().join(name))?;
    let mut lupdate = Command::new(host_tool("lupdate")?);
    lupdate
        .current_dir(root)
        // Qt warns about any other encoding.
        .env("LC_ALL", "C.UTF-8")
        .args(["-silent", "-no-obsolete", "-locations", "none"])
        .args(["-source-language", "en"])
        .arg("-I")
        .arg(includes.path())
        .args(SOURCES);
    if translation.is_source() {
        lupdate.arg("-pluralonly");
    }
    // lupdate succeeds on a source it cannot parse, whose strings it drops.
    let output = lupdate.arg("-ts").arg(&translation.file).output()?;
    let messages = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() || !messages.is_empty() {
        bail!("lupdate failed with {}:\n{messages}", output.status);
    }
    Ok(())
}

/// A tool of the Qt the program is built with: that of `QMAKE`, or of
/// `qmake6` or `qmake` on `PATH`.
fn host_tool(name: &str) -> Result<PathBuf> {
    let bins = match env::var_os("QMAKE") {
        Some(qmake) => host_bins(&qmake)?,
        None => ["qmake6", "qmake"]
            .iter()
            .find_map(|qmake| host_bins(qmake.as_ref()).ok())
            .context("qmake not found: set QMAKE or put qmake6 on PATH")?,
    };
    Ok(bins.join(name))
}

fn host_bins(qmake: &OsStr) -> Result<PathBuf> {
    let output = run(Command::new(qmake).args(["-query", "QT_HOST_BINS"]))?;
    Ok(String::from_utf8(output)?.trim().into())
}

/// Runs a tool and returns its standard output.
fn run(command: &mut Command) -> Result<Vec<u8>> {
    let output = command
        .output()
        .with_context(|| format!("cannot run {command:?}"))?;
    if !output.status.success() {
        bail!(
            "{command:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(output.stdout)
}

/// The strings of a translation file that are not translated, whose
/// translation does not show the same values, or whose values are not
/// explained to translators.
fn incomplete(text: &str) -> Result<Vec<String>> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let document = roxmltree::Document::parse_with_options(text, options)?;
    let mut failures = Vec::new();
    for message in document
        .descendants()
        .filter(|node| node.has_tag_name("message"))
    {
        let child = |name| message.children().find(|node| node.has_tag_name(name));
        let source = child("source")
            .and_then(|node| node.text())
            .unwrap_or_default();
        let translation = child("translation").context("a message has no translation element")?;
        let mut forms: Vec<_> = translation
            .children()
            .filter(|node| node.has_tag_name("numerusform"))
            .collect();
        if forms.is_empty() {
            forms.push(translation);
        }
        let forms: Vec<&str> = forms
            .iter()
            .map(|form| form.text().unwrap_or_default().trim())
            .collect();
        if translation.has_attribute("type") || forms.contains(&"") {
            failures.push(format!("not translated: \"{source}\""));
        } else if markers(source).iter().any(|marker| !marker.ends_with('n'))
            && child("extracomment").is_none()
        {
            failures.push(format!(
                "a `//:` comment must tell translators what the values are in \"{source}\""
            ));
        } else if forms.iter().any(|form| markers(form) != markers(source)) {
            failures.push(format!("other values than in \"{source}\": {forms:?}"));
        }
    }
    Ok(failures)
}

/// The places of values in a string: `%1` to `%9`, and `%n`, each with an `L`
/// when written in the locale's digits.
fn markers(text: &str) -> BTreeSet<&str> {
    text.split('%')
        .skip(1)
        .filter_map(|rest| {
            let end = usize::from(rest.starts_with('L')) + 1;
            rest.get(..end)
        })
        .filter(|marker| marker.ends_with(|end: char| end == 'n' || end.is_ascii_digit()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(messages: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE TS>\n\
             <TS version=\"2.1\" language=\"fr_FR\"><context><name>Home</name>{messages}</context></TS>"
        )
    }

    #[test]
    fn translated_strings_pass() -> Result<()> {
        let text = file(
            "<message><source>Close %1?</source><extracomment>%1 is a game.</extracomment>\
             <translation>Fermer %1 ?</translation></message>\
             <message numerus=\"yes\"><source>%n games</source><translation>\
             <numerusform>%n jeu</numerusform><numerusform>%n jeux</numerusform>\
             </translation></message>",
        );
        assert_eq!(incomplete(&text)?, [""; 0]);
        Ok(())
    }

    #[test]
    fn missing_translations_and_values_are_found() -> Result<()> {
        let text = file(
            "<message><source>Play</source><translation type=\"unfinished\">Jouer</translation></message>\
             <message><source>Back</source><translation></translation></message>\
             <message numerus=\"yes\"><source>%n games</source><translation>\
             <numerusform>%n jeu</numerusform><numerusform></numerusform>\
             </translation></message>\
             <message><source>Close %1?</source><extracomment>%1 is a game.</extracomment>\
             <translation>Fermer ?</translation></message>\
             <message><source>%L1 h</source><translation>%L1 h</translation></message>\
             <message numerus=\"yes\"><source>%n of %1</source><translation>\
             <numerusform>%n sur %1</numerusform><numerusform>%n sur %1</numerusform>\
             </translation></message>",
        );
        assert_eq!(
            incomplete(&text)?,
            [
                "not translated: \"Play\"",
                "not translated: \"Back\"",
                "not translated: \"%n games\"",
                "other values than in \"Close %1?\": [\"Fermer ?\"]",
                "a `//:` comment must tell translators what the values are in \"%L1 h\"",
                "a `//:` comment must tell translators what the values are in \"%n of %1\"",
            ]
        );
        Ok(())
    }
}
