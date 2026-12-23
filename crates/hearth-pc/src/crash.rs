//! What tells a crash from a normal end: Wine starts the environment's
//! postmortem debugger for an unhandled exception and nothing else, and the
//! engine registers itself as that debugger.

use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context as _;
use hearth_engine::unit::runtime_directory;

/// The messages of Wine that must stay on: it starts the debugger only while
/// it would log the exception.
pub const WINE_DEBUG: &str = "-all,err+seh";

/// Name of the report in the unit's runtime directory.
const REPORT: &str = "crashed";

/// How long the game may outlive a crash that ended it. A program that
/// crashed longer ago was a helper the game went on without.
const LAST_WORDS: Duration = Duration::from_secs(10);

/// Leaves the report for the engine, in the process Wine started.
pub fn report() -> anyhow::Result<()> {
    let path = report_path()?;
    File::create(&path).with_context(|| format!("cannot create {}", path.display()))?;
    Ok(())
}

/// Forgets a report left in the runtime directory.
pub fn forget() -> anyhow::Result<()> {
    let path = report_path()?;
    match fs::remove_file(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Whether a crash ended the game, which has just ended.
pub fn ended_the_game() -> anyhow::Result<bool> {
    let path = report_path()?;
    let modified = match fs::metadata(&path) {
        Ok(metadata) => metadata.modified()?,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(error).with_context(|| format!("cannot read {}", path.display()));
        }
    };
    Ok(modified.elapsed().is_ok_and(|age| age < LAST_WORDS))
}

fn report_path() -> anyhow::Result<PathBuf> {
    Ok(runtime_directory()?.join(REPORT))
}

/// The registry entries that make `program` the postmortem debugger, for
/// 64-bit and 32-bit programs, in the format `reg import` reads.
pub fn registration(program: &Path) -> anyhow::Result<String> {
    let program = program
        .to_str()
        .context("the engine's path is not UTF-8")?
        .replace('/', r"\");
    let command = format!(r#""\\?\unix{program}" report-crash %ld %ld"#)
        .replace('\\', r"\\")
        .replace('"', "\\\"");
    let mut entries = "Windows Registry Editor Version 5.00\n".to_owned();
    for software in ["Software", r"Software\Wow6432Node"] {
        entries.push_str(&format!(
            "\n[HKEY_LOCAL_MACHINE\\{software}\\Microsoft\\Windows NT\\CurrentVersion\\AeDebug]\n\
             \"Debugger\"=\"{command}\"\n"
        ));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_debugger_is_registered_for_both_kinds_of_programs() -> anyhow::Result<()> {
        assert_eq!(
            registration(Path::new("/usr/bin/hearth-pc"))?,
            r#"Windows Registry Editor Version 5.00

[HKEY_LOCAL_MACHINE\Software\Microsoft\Windows NT\CurrentVersion\AeDebug]
"Debugger"="\"\\\\?\\unix\\usr\\bin\\hearth-pc\" report-crash %ld %ld"

[HKEY_LOCAL_MACHINE\Software\Wow6432Node\Microsoft\Windows NT\CurrentVersion\AeDebug]
"Debugger"="\"\\\\?\\unix\\usr\\bin\\hearth-pc\" report-crash %ld %ld"
"#
        );
        Ok(())
    }
}
