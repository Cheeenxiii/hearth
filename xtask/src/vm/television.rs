//! Unplugs the machine's television and plugs it in again.
//!
//! QEMU connects an output of its graphics card, or disconnects it, as the size of the window
//! that shows it changes, and a VNC client can set that size (RFC 6143, with the message
//! SetDesktopSize that the RFB protocol was extended with). This one does nothing else: it
//! shows no picture.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use super::output::Mode;

/// Longest wait for an answer of QEMU.
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// The oldest version of the protocol, in which the server alone chooses how a client proves
/// who it is.
const VERSION: &[u8; 12] = b"RFB 003.003\n";
const NO_AUTHENTICATION: u32 = 1;
/// The client leaves other clients connected.
const SHARED: u8 = 1;
/// Length of the server's description of the screen, up to that of the name that ends it.
const SCREEN_LEN: usize = 20;
const SET_DESKTOP_SIZE: u8 = 251;

const UNPLUGGED: Mode = Mode {
    width: 0,
    height: 0,
};

pub struct Television {
    socket: PathBuf,
    mode: Mode,
    /// Kept open: QEMU may drop what a client sent right before it left.
    connection: Option<UnixStream>,
}

impl Television {
    /// The television of `mode` whose VNC server listens at `socket`.
    pub fn new(socket: PathBuf, mode: Mode) -> Self {
        Self {
            socket,
            mode,
            connection: None,
        }
    }

    /// Plugs the television in, or unplugs it.
    pub fn plug(&mut self, plugged: bool) -> Result<()> {
        let mut connection = match self.connection.take() {
            Some(connection) => connection,
            None => connect(&self.socket, self.mode)?,
        };
        let mode = if plugged { self.mode } else { UNPLUGGED };
        connection.write_all(&set_desktop_size(mode)?)?;
        self.connection = Some(connection);
        Ok(())
    }
}

/// Connects to the server at `socket`, whose output is on in `mode`, and says so: the server
/// takes the first size it is told for a change only if it is not 0x0.
fn connect(socket: &Path, mode: Mode) -> Result<UnixStream> {
    let mut stream = UnixStream::connect(socket)
        .with_context(|| format!("failed to connect to VNC at {}", socket.display()))?;
    stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
    handshake(&mut stream).context("the VNC server did not let the harness in")?;
    stream.write_all(&set_desktop_size(mode)?)?;
    Ok(stream)
}

fn handshake(stream: &mut (impl Read + Write)) -> Result<()> {
    let mut version = [0; VERSION.len()];
    stream.read_exact(&mut version)?;
    ensure!(version.starts_with(b"RFB "), "it speaks another protocol");
    stream.write_all(VERSION)?;
    let authentication = read_u32(stream)?;
    ensure!(
        authentication == NO_AUTHENTICATION,
        "it asks for authentication {authentication}"
    );
    stream.write_all(&[SHARED])?;
    stream.read_exact(&mut [0; SCREEN_LEN])?;
    let name = read_u32(stream)?;
    std::io::copy(&mut stream.take(name.into()), &mut std::io::sink())?;
    Ok(())
}

fn read_u32(stream: &mut impl Read) -> Result<u32> {
    let mut bytes = [0; 4];
    stream.read_exact(&mut bytes)?;
    Ok(u32::from_be_bytes(bytes))
}

/// The message that sets the size of the desktop to `mode`, without a layout of screens.
fn set_desktop_size(mode: Mode) -> Result<[u8; 8]> {
    let [width_high, width_low] = u16::try_from(mode.width)?.to_be_bytes();
    let [height_high, height_low] = u16::try_from(mode.height)?.to_be_bytes();
    Ok([
        SET_DESKTOP_SIZE,
        0,
        width_high,
        width_low,
        height_high,
        height_low,
        0,
        0,
    ])
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::thread;

    use super::*;

    #[test]
    fn unplugs_and_plugs_through_one_connection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("television.sock");
        let listener = UnixListener::bind(&socket)?;
        let server = thread::spawn(move || -> Result<Vec<u8>> {
            let (mut client, _) = listener.accept()?;
            client.write_all(b"RFB 003.008\n")?;
            let mut version = [0; 12];
            client.read_exact(&mut version)?;
            assert_eq!(&version, b"RFB 003.003\n");
            client.write_all(&[0, 0, 0, 1])?;
            client.read_exact(&mut [0])?;
            client.write_all(&[0; 20])?;
            client.write_all(&[0, 0, 0, 4])?;
            client.write_all(b"QEMU")?;
            let mut messages = Vec::new();
            client.read_to_end(&mut messages)?;
            Ok(messages)
        });
        let mode = Mode {
            width: 1920,
            height: 1080,
        };
        let mut television = Television::new(socket, mode);
        television.plug(false)?;
        television.plug(true)?;
        drop(television);
        let messages = server.join().map_err(|_| anyhow::anyhow!("server"))??;
        let plugged = [251, 0, 0x07, 0x80, 0x04, 0x38, 0, 0];
        let unplugged = [251, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(messages, [plugged, unplugged, plugged].concat());
        Ok(())
    }
}
