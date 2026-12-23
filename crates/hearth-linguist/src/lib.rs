//! The translation files of an interface, kept with Qt Linguist's tools: one
//! `<prefix>_<locale>.ts` for each language, which holds every string
//! (ADR 0030).

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Subcommand;

/// Relative to the program's directory, as are the sources.
const TRANSLATIONS: &str = "translations";

/// A program with an interface to translate.
#[derive(Debug, Clone, Copy)]
pub struct Program<'a> {
    /// The directory of its crate.
    pub root: &'a Path,
    /// The name of its crate, under which the headers of its `cpp` directory
    /// are included.
    pub name: &'a str,
    /// The directories that hold the strings, in QML or C++.
    pub sources: &'a [&'a str],
    /// How the names of its translation files start.
    pub prefix: &'a str,
    /// The locale of the source text: its translation holds plural forms only.
    pub source_locale: &'a str,
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub enum Task {
    /// Add the new strings to the translation files, to translate by hand,
    /// and drop those the interface no longer has.
    Update,
    /// Check that the files hold the strings of the interface, all translated.
    Check,
}

impl Program<'_> {
    pub fn run(&self, task: Task) -> Result<()> {
        let files = self.files()?;
        match task {
            Task::Update => files
                .iter()
                .try_for_each(|(locale, file)| self.extract(locale, file)),
            Task::Check => self.check(&files),
        }
    }

    /// Compiles each translation into `out`, for a build script; returns the
    /// files by locale.
    pub fn compile(&self, out: &Path) -> Result<BTreeMap<String, PathBuf>> {
        let lrelease = host_tool("lrelease")?;
        self.files()?
            .into_iter()
            .map(|(locale, source)| {
                let compiled = out.join(format!("{}_{locale}.qm", self.prefix));
                run(Command::new(&lrelease)
                    .args(["-silent", "-nounfinished"])
                    .arg(&source)
                    .arg("-qm")
                    .arg(&compiled))?;
                Ok((locale, compiled))
            })
            .collect()
    }

    /// The translation files by locale.
    fn files(&self) -> Result<BTreeMap<String, PathBuf>> {
        let directory = self.root.join(TRANSLATIONS);
        let files = fs::read_dir(&directory)
            .with_context(|| format!("cannot read {}", directory.display()))?
            .map(|entry| {
                let file = entry?.path();
                let locale = self
                    .locale(&file)
                    .with_context(|| {
                        format!("{} is not {}_<locale>.ts", file.display(), self.prefix)
                    })?
                    .to_owned();
                Ok((locale, file))
            })
            .collect::<Result<BTreeMap<_, _>>>()?;
        if !files.contains_key(self.source_locale) {
            bail!(
                "{} has no file for the plural forms of the source text",
                directory.display()
            );
        }
        Ok(files)
    }

    fn locale<'f>(&self, file: &'f Path) -> Option<&'f str> {
        file.file_name()?
            .to_str()?
            .strip_prefix(self.prefix)?
            .strip_prefix('_')?
            .strip_suffix(".ts")
    }

    fn check(&self, files: &BTreeMap<String, PathBuf>) -> Result<()> {
        let work = tempfile::tempdir()?;
        let mut failures = Vec::new();
        for (locale, file) in files {
            let name = file.file_name().unwrap_or_default();
            let extracted = work.path().join(name);
            fs::copy(file, &extracted)?;
            self.extract(locale, &extracted)?;
            let text = fs::read_to_string(&extracted)?;
            let name = name.to_string_lossy();
            if text != fs::read_to_string(file)? {
                failures.push(format!(
                    "{name} is out of date: run `cargo xtask translations update`"
                ));
            }
            failures.extend(
                incomplete(&text)
                    .with_context(|| format!("cannot read {name}"))?
                    .iter()
                    .map(|failure| format!("{name}: {failure}")),
            );
        }
        if !failures.is_empty() {
            bail!("{}", failures.join("\n"));
        }
        Ok(())
    }

    /// Brings `file` up to date with the strings of the sources.
    fn extract(&self, locale: &str, file: &Path) -> Result<()> {
        // cxx-qt-build exports the headers under the name of the crate.
        let includes = tempfile::tempdir()?;
        symlink(self.root.join("cpp"), includes.path().join(self.name))?;
        let mut lupdate = Command::new(host_tool("lupdate")?);
        lupdate
            .current_dir(self.root)
            .args(["-silent", "-no-obsolete", "-locations", "none"])
            .args(["-source-language", "en"])
            .arg("-I")
            .arg(includes.path())
            .args(self.sources);
        if locale == self.source_locale {
            lupdate.arg("-pluralonly");
        }
        // lupdate succeeds on a source it cannot parse, whose strings it drops.
        let output = lupdate.arg("-ts").arg(file).output()?;
        let messages = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() || !messages.is_empty() {
            bail!("lupdate failed with {}:\n{messages}", output.status);
        }
        Ok(())
    }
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
