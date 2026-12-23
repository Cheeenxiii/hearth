//! Minimal QMP client over a Unix socket.

use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

/// Longest wait for the answer to a command.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// `reason` of the `SHUTDOWN` event of a guest that powered off. A restart, a panic and a
/// signal to QEMU have their own.
const GUEST_SHUTDOWN: &str = "guest-shutdown";

/// Whether a command failed because QEMU has ended.
pub fn is_closed(err: &anyhow::Error) -> bool {
    err.downcast_ref::<io::Error>().is_some_and(|err| {
        matches!(
            err.kind(),
            ErrorKind::UnexpectedEof | ErrorKind::BrokenPipe | ErrorKind::ConnectionReset
        )
    })
}

pub struct Qmp {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Qmp {
    /// Connects to the QMP socket at `path` and negotiates capabilities.
    pub fn connect(path: &Path) -> Result<Self> {
        let stream = UnixStream::connect(path)
            .with_context(|| format!("failed to connect to QMP at {}", path.display()))?;
        Self::handshake(stream)
    }

    pub(super) fn handshake(stream: UnixStream) -> Result<Self> {
        let mut qmp = Self {
            reader: BufReader::new(stream.try_clone()?),
            writer: stream,
        };
        let greeting = qmp.read_reply()?;
        if greeting.get("QMP").is_none() {
            bail!("unexpected QMP greeting: {greeting}");
        }
        qmp.execute("qmp_capabilities", None)?;
        Ok(qmp)
    }

    /// Runs `command` and returns its result, skipping asynchronous events.
    pub fn execute(&mut self, command: &str, arguments: Option<Value>) -> Result<Value> {
        let mut request = json!({ "execute": command });
        if let Some(arguments) = arguments {
            request["arguments"] = arguments;
        }
        writeln!(self.writer, "{request}")?;
        self.writer.flush()?;
        loop {
            let mut message = self.read_reply()?;
            if let Some(result) = message.get_mut("return") {
                return Ok(result.take());
            }
            if let Some(error) = message.get("error") {
                let description = error
                    .get("desc")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error");
                bail!("QMP command `{command}` failed: {description}");
            }
        }
    }

    /// Waits up to `timeout` for the machine to stop, and fails unless the guest powered it
    /// off.
    pub fn wait_power_off(&mut self, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        let still_runs = || format!("the machine still runs after {timeout:.0?}");
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            ensure!(!remaining.is_zero(), still_runs());
            let message = self.read_message(remaining)?.with_context(still_runs)?;
            if message["event"] == "SHUTDOWN" {
                let reason = &message["data"]["reason"];
                ensure!(reason == GUEST_SHUTDOWN, "the machine stopped on {reason}");
                return Ok(());
            }
        }
    }

    /// Reads a message that QEMU owes.
    fn read_reply(&mut self) -> Result<Value> {
        self.read_message(REPLY_TIMEOUT)?
            .with_context(|| format!("no message from QMP within {REPLY_TIMEOUT:.0?}"))
    }

    /// Reads the next message, or returns `None` if there is none within `timeout`.
    fn read_message(&mut self, timeout: Duration) -> Result<Option<Value>> {
        self.reader.get_ref().set_read_timeout(Some(timeout))?;
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => {
                let closed = io::Error::new(ErrorKind::UnexpectedEof, "QMP connection closed");
                Err(closed.into())
            }
            Ok(_) => serde_json::from_str(&line)
                .map(Some)
                .with_context(|| format!("invalid QMP message: {line}")),
            Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                Ok(None)
            }
            Err(err) => Err(err).context("failed to read from QMP"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    /// Answers each expected request with the scripted replies.
    fn serve(stream: UnixStream, script: Vec<(&'static str, Vec<&'static str>)>) {
        let mut reader = BufReader::new(stream.try_clone().unwrap_or_else(|err| panic!("{err}")));
        let mut writer = stream;
        let mut send = |line: &str| {
            writeln!(writer, "{line}").unwrap_or_else(|err| panic!("{err}"));
        };
        send(r#"{"QMP": {"version": {}, "capabilities": []}}"#);
        for (expected, replies) in script {
            let mut request = String::new();
            reader
                .read_line(&mut request)
                .unwrap_or_else(|err| panic!("{err}"));
            let request: Value =
                serde_json::from_str(&request).unwrap_or_else(|err| panic!("{err}"));
            assert_eq!(request["execute"], expected);
            for reply in replies {
                send(reply);
            }
        }
    }

    #[test]
    fn executes_commands_and_skips_events() -> Result<()> {
        let (client, server) = UnixStream::pair()?;
        let server = thread::spawn(move || {
            serve(
                server,
                vec![
                    ("qmp_capabilities", vec![r#"{"return": {}}"#]),
                    (
                        "screendump",
                        vec![
                            r#"{"event": "RESET", "data": {}}"#,
                            r#"{"return": {"ok": true}}"#,
                        ],
                    ),
                    (
                        "quit",
                        vec![r#"{"error": {"class": "GenericError", "desc": "nope"}}"#],
                    ),
                ],
            );
        });

        let mut qmp = Qmp::handshake(client)?;
        let result = qmp.execute("screendump", Some(json!({ "filename": "/tmp/a.png" })))?;
        assert_eq!(result, json!({ "ok": true }));
        let error = qmp.execute("quit", None).err().map(|err| err.to_string());
        assert_eq!(error.as_deref(), Some("QMP command `quit` failed: nope"));
        assert!(server.join().is_ok());
        let closed = qmp.execute("quit", None).err();
        assert!(closed.is_some_and(|err| is_closed(&err)));
        Ok(())
    }

    /// Waits for the machine to stop while QEMU sends `events`, then closes the connection.
    fn wait_power_off(events: &[&str]) -> Result<()> {
        let (client, mut server) = UnixStream::pair()?;
        for message in [r#"{"QMP": {}}"#, r#"{"return": {}}"#].iter().chain(events) {
            writeln!(server, "{message}")?;
        }
        let mut qmp = Qmp::handshake(client)?;
        drop(server);
        qmp.wait_power_off(REPLY_TIMEOUT)
    }

    #[test]
    fn only_a_power_off_by_the_guest_counts() {
        let powerdown = r#"{"event": "POWERDOWN"}"#;
        let shutdown = |reason: &str| {
            format!(r#"{{"event": "SHUTDOWN", "data": {{"guest": true, "reason": "{reason}"}}}}"#)
        };
        assert!(wait_power_off(&[powerdown, &shutdown("guest-shutdown")]).is_ok());
        for reason in ["guest-reset", "guest-panic", "host-signal"] {
            let error = wait_power_off(&[&shutdown(reason)]).err();
            assert_eq!(
                error.map(|err| err.to_string()),
                Some(format!("the machine stopped on \"{reason}\""))
            );
        }
        // QEMU crashed.
        assert!(wait_power_off(&[powerdown]).is_err());
    }

    #[test]
    fn a_machine_that_still_runs_is_not_powered_off() -> Result<()> {
        let (client, mut server) = UnixStream::pair()?;
        writeln!(server, r#"{{"QMP": {{}}}}"#)?;
        writeln!(server, r#"{{"return": {{}}}}"#)?;
        let mut qmp = Qmp::handshake(client)?;
        let error = qmp.wait_power_off(Duration::from_millis(1)).err();
        assert_eq!(
            error.map(|err| format!("{err:#}")).as_deref(),
            Some("the machine still runs after 1ms")
        );
        Ok(())
    }
}
