//! What tells a crash from a normal end: Wine starts the environment's
//! postmortem debugger for an unhandled exception and nothing else, and the
//! engine registers itself as that debugger.

use std::io;
use std::os::unix::net::UnixDatagram;
use std::path::Path;
use std::time::Duration;

use anyhow::Context as _;
use hearth_engine::unit::runtime_directory;

/// The messages of Wine that must stay on: it starts the debugger only while
/// it would log the exception.
pub const WINE_DEBUG: &str = "-all,err+seh";

/// Name of the socket that takes the reports, in the unit's runtime directory.
const SOCKET: &str = "crash.sock";

/// How long the game may go on after the crash that ended it, pauses excluded.
/// A program that crashed longer ago was a helper the game went on without.
const LAST_WORDS: Duration = Duration::from_secs(10);

/// Tells the engine, from the process Wine started.
pub fn report() -> anyhow::Result<()> {
    let path = runtime_directory()?.join(SOCKET);
    UnixDatagram::unbound()?
        .send_to(b"crashed", &path)
        .with_context(|| format!("cannot reach the engine at {}", path.display()))?;
    Ok(())
}

/// The reports of the running game.
#[derive(Debug)]
pub struct Reports {
    socket: UnixDatagram,
    /// Play time at the last crash.
    last: Option<Duration>,
}

impl Reports {
    pub fn listen() -> anyhow::Result<Reports> {
        let path = runtime_directory()?.join(SOCKET);
        let socket = UnixDatagram::bind(&path)
            .with_context(|| format!("cannot listen on {}", path.display()))?;
        socket.set_nonblocking(true)?;
        Ok(Reports { socket, last: None })
    }

    /// The socket, readable when a report has come.
    pub fn socket(&self) -> io::Result<UnixDatagram> {
        self.socket.try_clone()
    }

    /// Takes the reports that have come, at `play_time`.
    pub fn collect(&mut self, play_time: Duration) {
        let mut report = [0; 16];
        while self.socket.recv(&mut report).is_ok() {
            tracing::warn!("a Windows program crashed");
            self.last = Some(play_time);
        }
    }

    /// Whether a crash ended the game, which has just ended at `play_time`.
    pub fn ended_the_game(&self, play_time: Duration) -> bool {
        self.last
            .is_some_and(|crash| play_time.saturating_sub(crash) < LAST_WORDS)
    }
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
    fn a_crash_ends_the_game_only_if_the_game_ends_soon_after() -> anyhow::Result<()> {
        let at = Duration::from_secs;
        let mut reports = Reports {
            socket: UnixDatagram::unbound()?,
            last: None,
        };
        assert!(!reports.ended_the_game(at(60)));
        reports.last = Some(at(60));
        assert!(reports.ended_the_game(at(60)));
        assert!(reports.ended_the_game(at(69)));
        assert!(!reports.ended_the_game(at(70)));
        Ok(())
    }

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
