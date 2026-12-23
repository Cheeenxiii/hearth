//! `cargo xtask translations`: extracts the strings of the interface into its
//! translation files with Qt's lupdate, and checks that every language has
//! every string (ADR 0030).

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Subcommand;

use crate::repo_root;

const TRANSLATIONS: &str = "crates/hearth-system/translations";
/// The sources that hold strings, of the shell and of the recovery client.
const SOURCES: [&str; 3] = [
    "crates/hearth-shell/qml",
    "crates/hearth-shell/cpp",
    "crates/hearth-recovery/qml",
];
/// The language of the source text: its translation holds plural forms only.
const SOURCE_LANGUAGE: &str = "hearth_en_GB";

#[derive(clap::Args)]
pub struct Args {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Add the new strings to the translation files, to translate by hand,
    /// and drop those the interface no longer has.
    Update,
    /// Check that the files hold the strings of the interface, all translated.
    Check,
}

pub fn run(args: &Args) -> Result<()> {
    let root = repo_root();
    let files = translation_files(&root.join(TRANSLATIONS))?;
    match args.task {
        Task::Update => files.iter().try_for_each(|file| extract(&root, file)),
        Task::Check => check(&root, &files),
    }
}

fn translation_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = fs::read_dir(dir)
        .with_context(|| format!("cannot read {}", dir.display()))?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<Vec<_>>>()?;
    files.sort();
    Ok(files)
}

fn check(root: &Path, files: &[PathBuf]) -> Result<()> {
    let work = tempfile::tempdir()?;
    let mut failures = Vec::new();
    for file in files {
        let name = file.file_name().context("a translation without a name")?;
        let extracted = work.path().join(name);
        fs::copy(file, &extracted)?;
        extract(root, &extracted)?;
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
fn extract(root: &Path, file: &Path) -> Result<()> {
    // The headers of `cpp` are included from `hearth-shell/`, as cxx-qt-build
    // exports them.
    let includes = tempfile::tempdir()?;
    symlink(
        root.join("crates/hearth-shell/cpp"),
        includes.path().join("hearth-shell"),
    )?;
    let mut lupdate = Command::new(host_tool("lupdate")?);
    lupdate
        .current_dir(root)
        .args(["-silent", "-no-obsolete", "-locations", "none"])
        .args(["-source-language", "en"])
        .arg("-I")
        .arg(includes.path())
        .args(SOURCES);
    if file.file_stem().is_some_and(|name| name == SOURCE_LANGUAGE) {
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

/// A tool of the Qt the shell is built with: `QMAKE`'s, or `qmake6`'s on
/// `PATH`.
fn host_tool(name: &str) -> Result<PathBuf> {
    let qmake = std::env::var_os("QMAKE").unwrap_or_else(|| "qmake6".into());
    let output = Command::new(&qmake)
        .args(["-query", "QT_HOST_BINS"])
        .output()
        .with_context(|| format!("cannot run {}", qmake.display()))?;
    if !output.status.success() {
        bail!("{} failed with {}", qmake.display(), output.status);
    }
    Ok(Path::new(String::from_utf8(output.stdout)?.trim()).join(name))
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
