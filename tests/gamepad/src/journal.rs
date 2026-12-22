//! The guest journal of the current boot, read in order as it grows.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// A journal entry's text fields.
type Entry = HashMap<String, String>;

/// An entry to wait for: what `identifier` logs with exactly `message` and `fields`.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub identifier: &'static str,
    pub message: &'static str,
    pub fields: &'static [(&'static str, &'static str)],
}

impl Event {
    fn matches(&self, entry: &Entry) -> bool {
        field(entry, "SYSLOG_IDENTIFIER") == Some(self.identifier)
            && field(entry, "MESSAGE").map(without_header) == Some(self.message)
            && self
                .fields
                .iter()
                .all(|&(name, value)| field(entry, name) == Some(value))
    }
}

/// Follows the journal from the start of the boot. Each wait consumes the
/// entries up to the one it found, so that a sequence of waits matches events
/// in the order they happened, however early they were logged.
pub struct Journal {
    child: Child,
    entries: Receiver<Result<Entry>>,
}

impl Journal {
    /// Reads the journal of every boot (`--merge`: `--follow` alone implies `--boot`) and keeps
    /// this one here. journald counts an entry in its file before it links it to its fields, and
    /// a journalctl with a filter that wakes between the two takes the entry for read: it shows
    /// it only once another one is logged. Without a filter it needs no such link.
    pub fn follow() -> Result<Self> {
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .context("reading the identifier of the boot")?
            .trim()
            .replace('-', "");
        let mut child = Command::new("journalctl")
            .args(["--merge", "--follow", "--no-tail", "--output=json"])
            .stdout(Stdio::piped())
            .spawn()
            .context("starting journalctl")?;
        let stdout = child.stdout.take().context("journalctl has no output")?;
        let (sender, entries) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let entry = line
                    .context("reading journalctl's output")
                    .and_then(|line| parse(&line));
                let other_boot = |entry| field(entry, "_BOOT_ID") != Some(&boot);
                if entry.as_ref().is_ok_and(other_boot) {
                    continue;
                }
                if sender.send(entry).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, entries })
    }

    /// Waits until each of `events` was logged, in any order: programs log on their own, so
    /// two that follow from the same press have no order between them.
    pub fn wait(&mut self, events: &[Event], timeout: Duration) -> Result<()> {
        self.wait_without(events, &[], timeout)
    }

    /// Waits for `events`, and fails if any of `refused` is logged before the last of them.
    pub fn wait_without(
        &mut self,
        events: &[Event],
        refused: &[Event],
        timeout: Duration,
    ) -> Result<()> {
        let mut awaited = events.to_vec();
        let deadline = Instant::now() + timeout;
        while !awaited.is_empty() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self.entries.recv_timeout(remaining) {
                Ok(entry) => {
                    let entry = entry?;
                    check(&entry, refused)?;
                    awaited.retain(|event| !event.matches(&entry));
                }
                Err(RecvTimeoutError::Timeout) => {
                    bail!("not logged within {timeout:?}: {awaited:?}")
                }
                Err(RecvTimeoutError::Disconnected) => bail!("journalctl stopped"),
            }
        }
        Ok(())
    }

    /// Fails if any of `refused` was logged since the last wait.
    pub fn refuse(&mut self, refused: &[Event]) -> Result<()> {
        while let Ok(entry) = self.entries.try_recv() {
            check(&entry?, refused)?;
        }
        Ok(())
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Fails if `entry` is any of `refused`.
fn check(entry: &Entry, refused: &[Event]) -> Result<()> {
    match refused.iter().find(|event| event.matches(entry)) {
        Some(event) => bail!("logged out of place: {event:?}"),
        None => Ok(()),
    }
}

fn field<'a>(entry: &'a Entry, name: &str) -> Option<&'a str> {
    entry.get(name).map(String::as_str)
}

/// `message` without the `[<time> <level> <module>] ` that InputPlumber starts its own with.
fn without_header(message: &str) -> &str {
    message
        .strip_prefix('[')
        .and_then(|rest| rest.split_once("] "))
        .map_or(message, |(_, text)| text)
}

/// The text fields of one line of `journalctl --output=json`; fields that are
/// not valid UTF-8 come as byte arrays and are left out.
fn parse(line: &str) -> Result<Entry> {
    let Value::Object(fields) = serde_json::from_str(line).context("parsing a journal entry")?
    else {
        bail!("a journal entry is not an object: {line}");
    };
    Ok(fields
        .into_iter()
        .filter_map(|(name, value)| match value {
            Value::String(text) => Some((name, text)),
            _ => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_text_fields() -> Result<()> {
        let entry =
            parse(r#"{"MESSAGE":"home shown","SYSLOG_IDENTIFIER":"hearth-shell","RAW":[1,2]}"#)?;
        assert_eq!(field(&entry, "MESSAGE"), Some("home shown"));
        assert_eq!(field(&entry, "SYSLOG_IDENTIFIER"), Some("hearth-shell"));
        assert_eq!(field(&entry, "RAW"), None);
        Ok(())
    }

    #[test]
    fn leaves_the_header_of_a_message_out() {
        let message = "[2026-12-22T00:12:07Z INFO  inputplumber::input::manager] Finished";
        assert_eq!(without_header(message), "Finished");
        assert_eq!(without_header("home shown"), "home shown");
    }

    #[test]
    fn refuses_what_is_not_an_object() {
        assert!(parse("[]").is_err());
        assert!(parse("not json").is_err());
    }
}
