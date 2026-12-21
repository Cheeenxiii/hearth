//! Minimal QMP client over a Unix socket.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

pub struct Qmp {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Qmp {
    /// Connects to the QMP socket at `path` and negotiates capabilities.
    pub fn connect(path: &Path) -> Result<Self> {
        let stream = UnixStream::connect(path)
            .with_context(|| format!("failed to connect to QMP at {}", path.display()))?;
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        Self::handshake(stream)
    }

    fn handshake(stream: UnixStream) -> Result<Self> {
        let mut qmp = Self {
            reader: BufReader::new(stream.try_clone()?),
            writer: stream,
        };
        let greeting = qmp.read_message()?;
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
            let mut message = self.read_message()?;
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

    fn read_message(&mut self) -> Result<Value> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            bail!("QMP connection closed");
        }
        serde_json::from_str(&line).with_context(|| format!("invalid QMP message: {line}"))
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
        Ok(())
    }
}
