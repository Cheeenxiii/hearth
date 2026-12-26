//! Downloading a file in a unit of its own, which has the network of the console, and sees of
//! its files the directory it writes in
//! ([ADR 0041](../../../docs/adr/0041-recipes.md#sources)). A server can send it anywhere over
//! https, also to the console itself: what comes back is only worth something once its SHA-256
//! or its signature was checked.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::pin::pin;

use rustix::fs::{Mode, OFlags};

use crate::Exit;
use crate::games::{Error, Games, Result, absolute_utf8};
use crate::unit::{InstallationPlan, Network, Termination, UnitName};

const CURL: &str = "/usr/bin/curl";

// Statuses of curl.
/// The server answered with an error.
const REFUSED: i32 = 22;
/// The file could not be written.
const NOT_WRITTEN: i32 = 23;
/// The server only gives whole files.
const NO_RANGES: i32 = 33;

// Answers of a server.
const WHOLE_FILE: u16 = 200;
const REST: u16 = 206;
/// The file has nothing past what is there.
const NO_REST: u16 = 416;

/// Digits of the status of an answer.
const ANSWER_LENGTH: u64 = 3;

/// A file to download.
#[derive(Clone, Copy, Debug)]
pub struct Fetch<'a> {
    /// An `https` address.
    pub url: &'a str,
    /// The absolute path where it goes. What an earlier download left there is gone on with,
    /// so one that is found to be wrong has to be deleted. The unit can write in the whole of
    /// its directory, which is the caller's to clear: a download that a crash of the console
    /// cuts short may also leave a file there with `.answer` after the name.
    pub file: &'a Path,
    /// Most bytes that the file may have.
    pub limit: u64,
}

impl Fetch<'_> {
    /// The command line, program first, when `present` bytes are there already. curl leaves
    /// the status of the last answer in `answer`.
    fn command(&self, file: &str, answer: &str, present: u64) -> Vec<String> {
        let mut command: Vec<_> = [
            CURL,
            // No file of settings.
            "--disable",
            "--silent",
            "--show-error",
            "--fail",
            "--globoff",
            "--location",
            "--proto",
            "=https",
            // The server learns nothing of the console but its address.
            "--user-agent",
            "curl",
            "--connect-timeout",
            "30",
            // Less than a byte a second for a minute: the connection is lost.
            "--speed-limit",
            "1",
            "--speed-time",
            "60",
        ]
        .map(str::to_owned)
        .into();
        if present > 0 {
            command.extend(["--continue-at".to_owned(), present.to_string()]);
        }
        let written = format!("%output{{{answer}}}%{{response_code}}");
        command.extend(["--write-out".to_owned(), written]);
        command.extend(["--output", file, "--url", self.url].map(str::to_owned));
        command
    }

    fn answer_file(&self) -> PathBuf {
        let mut path = self.file.as_os_str().to_owned();
        path.push(".answer");
        path.into()
    }

    /// Bytes of the file that are there.
    fn present(&self) -> io::Result<u64> {
        match fs::metadata(self.file) {
            Ok(metadata) => Ok(metadata.len()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(0),
            Err(error) => Err(error),
        }
    }
}

impl Games {
    /// Downloads a file, or the rest of it; how much there is of it tells how far it is.
    /// Whether it is the right file is for the caller to check.
    ///
    /// The download is over once `cancelled` completes, and the unit has ended once this
    /// returns. A failure leaves what came, to be gone on with. That is deleted when the file
    /// proves longer than its limit, and when the server does not give the rest alone, which
    /// has the file asked for anew. An empty file counts as none.
    pub async fn fetch(&self, fetch: Fetch<'_>, cancelled: impl Future<Output = ()>) -> Result<()> {
        if !is_https(fetch.url) {
            return Err(Error::NotGiven);
        }
        let file = absolute_utf8(fetch.file)?;
        let answer_file = fetch.answer_file();
        let directory = fetch
            .file
            .parent()
            .ok_or_else(|| Error::InvalidPath(fetch.file.to_owned()))?;
        let directory = absolute_utf8(directory)?;
        let mut cancelled = pin!(cancelled);
        loop {
            let mut present = fetch.present()?;
            if present > 0 && present == fetch.limit {
                return Ok(());
            }
            if present > fetch.limit {
                fs::remove_file(fetch.file)?;
                present = 0;
            }
            remove(&answer_file)?;
            let ended = self
                .run_installation(
                    InstallationPlan {
                        unit: &UnitName::generate_installation(),
                        program: CURL,
                        command: fetch.command(file, absolute_utf8(&answer_file)?, present),
                        engine: None,
                        files: &[],
                        content_dir: None,
                        staging_dir: directory,
                        network: Network::Console,
                        file_limit: Some(fetch.limit),
                        paths: self.paths(),
                    },
                    |_| {},
                    cancelled.as_mut(),
                )
                .await;
            let answer = read_answer(&answer_file);
            remove(&answer_file)?;
            let termination = ended?;
            let is_asked_anew = matches!(
                (termination, answer),
                // curl ends well if the whole file is as long as what is there.
                (Termination::Status(0 | NO_RANGES), Some(WHOLE_FILE)) | (_, Some(NO_REST))
            );
            if present > 0 && is_asked_anew {
                fs::remove_file(fetch.file)?;
                continue;
            }
            let now = fetch.present()?;
            return match (termination, answer) {
                (Termination::Status(0), Some(WHOLE_FILE | REST)) if now > present => Ok(()),
                // Another answer that is no error, such as a redirection that leads nowhere.
                (Termination::Status(0 | NO_RANGES), _) => {
                    if present == 0 {
                        remove(fetch.file)?;
                    }
                    Err(Error::NotGiven)
                }
                (Termination::Status(NOT_WRITTEN), _) if now == fetch.limit => {
                    fs::remove_file(fetch.file)?;
                    Err(Error::NotGiven)
                }
                _ => Err(failure(termination, answer)),
            };
        }
    }
}

/// Whether curl takes `url` for one address, and D-Bus for a text.
fn is_https(url: &str) -> bool {
    const SCHEME: &str = "https://";
    let scheme = url.get(..SCHEME.len());
    scheme.is_some_and(|scheme| scheme.eq_ignore_ascii_case(SCHEME))
        && !url.contains(|c: char| c.is_control() || c.is_whitespace())
}

/// The status of the last answer. What a server sends may have taken curl over, so the file may
/// be anything.
fn read_answer(file: &Path) -> Option<u16> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = File::from(rustix::fs::open(file, flags, Mode::empty()).ok()?);
    let mut answer = String::new();
    file.take(ANSWER_LENGTH).read_to_string(&mut answer).ok()?;
    answer.parse().ok()
}

fn remove(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Why a download failed, by the status of curl and that of the answer.
fn failure(termination: Termination, answer: Option<u16>) -> Error {
    match (termination, answer) {
        // The server is busy or out of order.
        (Termination::Status(REFUSED), Some(408 | 429 | 500..)) => Error::Unreachable,
        // An address that is not https or not one, an answer that is not http, an error, too
        // many redirections.
        (Termination::Status(1 | 3 | 8 | REFUSED | 47), _) => Error::NotGiven,
        // The server was not found, did not answer, or cut the connection, or it could not be
        // made secure. A clock that is wrong refuses every certificate (60) until the network
        // sets it.
        (Termination::Status(6 | 7 | 16 | 18 | 28 | 35 | 52 | 55 | 56 | 60 | 92 | 95), _) => {
            Error::Unreachable
        }
        _ => Error::InstallationFailed(Exit::Crashed(termination)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_https_address_is_fetched() {
        for url in [
            "https://example.org/a%20b",
            "HTTPS://example.org",
            "https://é.example",
        ] {
            assert!(is_https(url), "{url}");
        }
        for url in [
            "",
            "@/etc/passwd",
            "http://example.org",
            "https:/",
            "éééééé",
            "https://example.org/\0",
            "https://example.org/a b",
            "https://example.org/\n",
        ] {
            assert!(!is_https(url), "{url:?}");
        }
    }

    #[test]
    fn a_server_that_does_not_answer_is_told_from_one_without_the_file() {
        for status in [6, 7, 28, 35, 56, 60] {
            let error = failure(Termination::Status(status), None);
            assert!(matches!(error, Error::Unreachable), "{status}");
        }
        for status in [1, 47] {
            let error = failure(Termination::Status(status), None);
            assert!(matches!(error, Error::NotGiven), "{status}");
        }
        for answer in [408, 429, 500, 503] {
            let error = failure(Termination::Status(REFUSED), Some(answer));
            assert!(matches!(error, Error::Unreachable), "{answer}");
        }
        for answer in [403, 404, 410] {
            let error = failure(Termination::Status(REFUSED), Some(answer));
            assert!(matches!(error, Error::NotGiven), "{answer}");
        }
    }

    #[test]
    fn a_failure_of_the_console_is_not_told_as_one_of_the_server() {
        // No room, and what systemd says of a unit it could not set up.
        let statuses = [2, 23, 27, 203, 226].map(Termination::Status);
        for termination in statuses.into_iter().chain([Termination::Signal(9)]) {
            let error = failure(termination, None);
            assert!(
                matches!(error, Error::InstallationFailed(_)),
                "{termination:?}"
            );
        }
    }
}
