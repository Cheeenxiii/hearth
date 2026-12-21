//! Control socket of the headless backend: plugs, unplugs and captures
//! virtual displays.
//!
//! One command per line, one reply per command:
//!
//! ```text
//! connect NAME:WIDTHxHEIGHT[:PANEL-ORIENTATION] [MAKE/MODEL/SERIAL]
//! replace NAME:WIDTHxHEIGHT[:PANEL-ORIENTATION] [MAKE/MODEL/SERIAL]
//! disconnect NAME
//! capture NAME PATH
//! ```
//!
//! The reply is `ok` or `error MESSAGE`. A display connected without make,
//! model and serial has no EDID. `replace` swaps the display of a connector
//! for another in one change.
//!
//! `capture` writes the output's last frame as a PNG; the frame is the one
//! that was scanned out, panel orientation included. Arguments are separated
//! by whitespace, so paths and identities cannot contain any.

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

use anyhow::Context;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{Interest, LoopHandle, Mode, PostAction};

use crate::backend::Backend;
use crate::backend::headless::VirtualOutputSpec;
use crate::displays::Identity;
use crate::state::State;

/// Longest accepted command line, in bytes.
const MAX_LINE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Connect(VirtualOutputSpec, Option<Identity>),
    Replace(VirtualOutputSpec, Option<Identity>),
    Disconnect(String),
    Capture { output: String, path: PathBuf },
}

impl Command {
    pub fn parse(line: &str) -> anyhow::Result<Command> {
        let mut words = line.split_whitespace();
        let command = match (words.next(), words.next(), words.next()) {
            (Some("connect"), Some(spec), identity) => {
                Command::Connect(spec.parse()?, identity.map(parse_identity).transpose()?)
            }
            (Some("replace"), Some(spec), identity) => {
                Command::Replace(spec.parse()?, identity.map(parse_identity).transpose()?)
            }
            (Some("disconnect"), Some(name), None) => Command::Disconnect(name.to_owned()),
            (Some("capture"), Some(name), Some(path)) => Command::Capture {
                output: name.to_owned(),
                path: PathBuf::from(path),
            },
            _ => anyhow::bail!("unknown command `{line}`"),
        };
        anyhow::ensure!(words.next().is_none(), "unexpected arguments in `{line}`");
        Ok(command)
    }
}

fn parse_identity(identity: &str) -> anyhow::Result<Identity> {
    let mut parts = identity.split('/').map(str::to_owned);
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(make), Some(model), Some(serial), None) => Ok(Identity {
            make,
            model,
            serial,
        }),
        _ => anyhow::bail!("expected MAKE/MODEL/SERIAL, got `{identity}`"),
    }
}

/// The bound control socket; its file is removed when dropped.
#[derive(Debug)]
pub struct ControlSocket {
    path: PathBuf,
}

impl Drop for ControlSocket {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.path) {
            tracing::warn!(path = %self.path.display(), %error, "cannot remove the control socket");
        }
    }
}

/// Listens on `path` for control connections. The path must not exist.
pub fn listen(
    loop_handle: &LoopHandle<'static, State>,
    path: PathBuf,
) -> anyhow::Result<ControlSocket> {
    let listener =
        UnixListener::bind(&path).with_context(|| format!("cannot bind {}", path.display()))?;
    let socket = ControlSocket { path };
    listener.set_nonblocking(true)?;
    loop_handle
        .insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            |_, listener, state| {
                loop {
                    match listener.accept() {
                        Ok((stream, _)) => accept(state, stream),
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(error) => {
                            tracing::warn!(%error, "cannot accept a control connection");
                            break;
                        }
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| e.error)?;
    tracing::info!(path = %socket.path.display(), "control socket listening");
    Ok(socket)
}

fn accept(state: &mut State, stream: UnixStream) {
    if let Err(error) = stream.set_nonblocking(true) {
        tracing::warn!(%error, "cannot configure a control connection");
        return;
    }
    let mut pending = Vec::new();
    let source = state.hearth.loop_handle.insert_source(
        Generic::new(stream, Interest::READ, Mode::Level),
        move |_, stream, state| serve(state, stream, &mut pending),
    );
    if let Err(error) = source {
        tracing::warn!(error = %error.error, "cannot watch a control connection");
    }
}

/// Reads what the client sent and answers every complete line.
fn serve(
    state: &mut State,
    mut stream: &UnixStream,
    pending: &mut Vec<u8>,
) -> io::Result<PostAction> {
    let mut buffer = [0u8; 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return Ok(PostAction::Remove),
            Ok(n) => {
                pending.extend_from_slice(&buffer[..n]);
                if pending.len() > MAX_LINE && !pending.contains(&b'\n') {
                    return Ok(PostAction::Remove);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(PostAction::Remove),
        }
    }
    while let Some(end) = pending.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = pending.drain(..=end).collect();
        let result = match std::str::from_utf8(&line) {
            Ok(line) => execute(state, line.trim()),
            Err(_) => Err(anyhow::anyhow!("command is not UTF-8")),
        };
        let reply = match result {
            Ok(()) => "ok\n".to_owned(),
            Err(error) => format!("error {error:#}\n"),
        };
        // A reply is a few bytes and the client reads one per command; a
        // client that lets its socket buffer fill is dropped.
        if stream.write_all(reply.as_bytes()).is_err() {
            return Ok(PostAction::Remove);
        }
    }
    Ok(PostAction::Continue)
}

fn execute(state: &mut State, line: &str) -> anyhow::Result<()> {
    let command = Command::parse(line)?;
    let Backend::Headless(headless) = &mut state.backend else {
        anyhow::bail!("the control socket only drives the headless backend");
    };
    match command {
        Command::Connect(spec, identity) => headless.connect(&mut state.hearth, spec, identity),
        Command::Replace(spec, identity) => headless.replace(&mut state.hearth, spec, identity),
        Command::Disconnect(name) => headless.disconnect(&mut state.hearth, &name),
        Command::Capture { output, path } => headless.capture(&output, &path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() -> anyhow::Result<()> {
        assert!(matches!(
            Command::parse("connect HDMI-A-1:1920x1080")?,
            Command::Connect(spec, None) if spec.name == "HDMI-A-1"
        ));
        assert!(matches!(
            Command::parse("connect HDMI-A-1:1920x1080 Acme/TV/42")?,
            Command::Connect(_, Some(identity)) if identity.model == "TV"
        ));
        assert!(matches!(
            Command::parse("replace HDMI-A-1:1280x720 Acme/TV/43")?,
            Command::Replace(spec, Some(_)) if spec.mode.w == 1280
        ));
        assert_eq!(
            Command::parse("disconnect HDMI-A-1")?,
            Command::Disconnect("HDMI-A-1".into())
        );
        assert_eq!(
            Command::parse("capture eDP-1 /tmp/frame.png")?,
            Command::Capture {
                output: "eDP-1".into(),
                path: "/tmp/frame.png".into()
            }
        );
        Ok(())
    }

    #[test]
    fn rejects_unknown_or_incomplete_commands() {
        for line in [
            "",
            "reboot",
            "connect",
            "connect HDMI-A-1",
            "connect HDMI-A-1:1920x1080 Acme",
            "connect HDMI-A-1:1920x1080 Acme/TV/42 extra",
            "disconnect",
            "disconnect a b",
            "capture eDP-1",
            "capture eDP-1 /tmp/a.png extra",
        ] {
            assert!(Command::parse(line).is_err(), "{line}");
        }
    }
}
