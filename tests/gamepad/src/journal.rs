//! The guest journal of the current boot, read in order as it grows.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// A journal entry's text fields.
pub type Entry = HashMap<String, String>;

/// Follows the journal from the start of the boot. Each wait consumes the
/// entries up to the one it found, so that a sequence of waits matches events
/// in the order they happened, however early they were logged.
pub struct Journal {
    child: Child,
    entries: Receiver<Result<Entry>>,
}

impl Journal {
    pub fn follow() -> Result<Self> {
        let mut child = Command::new("journalctl")
            .args(["--boot", "--follow", "--no-tail", "--output=json"])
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
                if sender.send(entry).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, entries })
    }

    /// Waits for the next entry that `identifier` logged with exactly `message`.
    pub fn wait(&mut self, identifier: &str, message: &str, timeout: Duration) -> Result<Entry> {
        self.wait_for(identifier, message, None, timeout)
    }

    /// Waits for the next entry that `identifier` logged with exactly `message` and the
    /// field `name` set to `value`.
    pub fn wait_with(
        &mut self,
        identifier: &str,
        message: &str,
        (name, value): (&str, &str),
        timeout: Duration,
    ) -> Result<Entry> {
        self.wait_for(identifier, message, Some((name, value)), timeout)
    }

    fn wait_for(
        &mut self,
        identifier: &str,
        message: &str,
        with: Option<(&str, &str)>,
        timeout: Duration,
    ) -> Result<Entry> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self.entries.recv_timeout(remaining) {
                Ok(entry) => {
                    let entry = entry?;
                    if field(&entry, "SYSLOG_IDENTIFIER") == Some(identifier)
                        && field(&entry, "MESSAGE") == Some(message)
                        && with.is_none_or(|(name, value)| field(&entry, name) == Some(value))
                    {
                        return Ok(entry);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    bail!("{identifier} did not log {message:?} within {timeout:?}")
                }
                Err(RecvTimeoutError::Disconnected) => bail!("journalctl stopped"),
            }
        }
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn field<'a>(entry: &'a Entry, name: &str) -> Option<&'a str> {
    entry.get(name).map(String::as_str)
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
    fn refuses_what_is_not_an_object() {
        assert!(parse("[]").is_err());
        assert!(parse("not json").is_err());
    }
}
