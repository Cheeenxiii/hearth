//! Host side of the guest journal stream: journald forwards every entry over AF_VSOCK.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use vsock::{VMADDR_CID_ANY, VsockListener};

use super::guest::LATE_FRAMES_SERVICE;
use super::journal::{Entry, ExportReader, Record};
use super::scenario::{COMPOSITOR_UNIT, GAME_UNIT_PREFIX, RECOVERY_UNIT, SHELL_UNIT};

/// `VMADDR_PORT_ANY`: binding to it lets the kernel pick a free port.
const VMADDR_PORT_ANY: u32 = u32::MAX;

/// Longest wait for data on a journal connection once [`JournalReceiver::finish`] is
/// called; a connection that stays silent that long is abandoned.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Accepts the guest's journald connections and collects their entries.
///
/// journald connects once from the initrd and again from the booted system, so
/// every connection is read on its own thread until the guest closes it.
pub struct JournalReceiver {
    listener: VsockListener,
    port: u32,
    guest_cid: u32,
    warned_foreign_peer: bool,
    finishing: Arc<AtomicBool>,
    sender: Sender<Record>,
    receiver: Receiver<Record>,
}

impl JournalReceiver {
    /// Listens on a free vsock port of the host for connections from `guest_cid`.
    pub fn listen(guest_cid: u32) -> Result<Self> {
        let listener = VsockListener::bind_with_cid_port(VMADDR_CID_ANY, VMADDR_PORT_ANY)
            .context("failed to listen on AF_VSOCK; is the vhost_vsock module loaded?")?;
        listener
            .set_nonblocking(true)
            .context("failed to configure the vsock listener")?;
        let port = listener
            .local_addr()
            .context("failed to read the vsock listener address")?
            .port();
        let (sender, receiver) = mpsc::channel();
        Ok(Self {
            listener,
            port,
            guest_cid,
            warned_foreign_peer: false,
            finishing: Arc::default(),
            sender,
            receiver,
        })
    }

    /// The port the guest must connect to.
    pub fn port(&self) -> u32 {
        self.port
    }

    /// Accepts pending connections, then waits up to `timeout` for the next entry.
    pub fn next(&mut self, timeout: Duration) -> Result<Option<Record>> {
        self.accept_pending()?;
        match self.receiver.recv_timeout(timeout) {
            Ok(record) => Ok(Some(record)),
            // `self.sender` keeps the channel connected.
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Ok(None),
        }
    }

    /// Waits for every connection to close and returns the entries not yet received.
    ///
    /// Call it once the VM has stopped, so that no connection stays open. A connection
    /// that delivers nothing for [`READ_TIMEOUT`] is abandoned.
    pub fn finish(self) -> Vec<Record> {
        let Self {
            sender,
            receiver,
            finishing,
            ..
        } = self;
        finishing.store(true, Ordering::Relaxed);
        drop(sender);
        receiver.into_iter().collect()
    }

    fn accept_pending(&mut self) -> Result<()> {
        loop {
            match self.listener.accept() {
                Ok((stream, peer)) if peer.cid() != self.guest_cid => {
                    if !self.warned_foreign_peer {
                        eprintln!(
                            "warning: refusing journal connections from vsock CID {}, \
                             expected the guest's CID {}",
                            peer.cid(),
                            self.guest_cid
                        );
                        self.warned_foreign_peer = true;
                    }
                    drop(stream);
                }
                Ok((stream, _)) => {
                    stream
                        .set_read_timeout(Some(READ_TIMEOUT))
                        .context("failed to configure a journal connection")?;
                    let stream = UntilFinished {
                        stream,
                        finishing: Arc::clone(&self.finishing),
                    };
                    let sender = self.sender.clone();
                    thread::spawn(move || forward_entries(stream, &sender));
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(err) => {
                    return Err(err).context("failed to accept a journal connection");
                }
            }
        }
    }
}

/// A journal connection whose reads wait indefinitely until the receiver finishes,
/// then time out after [`READ_TIMEOUT`].
///
/// A timed-out read consumes nothing, so retrying it keeps the stream intact.
struct UntilFinished<R> {
    stream: R,
    finishing: Arc<AtomicBool>,
}

impl<R: Read> Read for UntilFinished<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            match self.stream.read(buf) {
                Err(err) if is_timeout(&err) && !self.finishing.load(Ordering::Relaxed) => {}
                result => return result,
            }
        }
    }
}

/// Whether `err` is the expiry of a socket read timeout.
fn is_timeout(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

/// Sends every entry read from `stream` until the guest closes it.
fn forward_entries(stream: impl Read, sender: &Sender<Record>) {
    let mut reader = ExportReader::new(BufReader::new(stream));
    loop {
        match reader.read_entry() {
            Ok(Some(record)) => {
                if sender.send(record).is_err() {
                    return;
                }
            }
            Ok(None) => return,
            // The host resets the connections that are still open when the VM stops.
            Err(err) if err.kind() == io::ErrorKind::ConnectionReset => return,
            Err(err) if is_timeout(&err) => {
                eprintln!("warning: abandoned a silent guest journal connection");
                return;
            }
            Err(err) => {
                eprintln!("warning: guest journal connection ended early: {err}");
                return;
            }
        }
    }
}

/// The journal files of a run, the raw export stream and a readable rendering, along
/// with the excerpt shown when the scenario fails.
pub struct JournalFiles {
    export: BufWriter<File>,
    text: BufWriter<File>,
    excerpt: Excerpt,
}

impl JournalFiles {
    pub fn create(export: &Path, text: &Path) -> Result<Self> {
        let create = |path: &Path| {
            File::create(path)
                .map(BufWriter::new)
                .with_context(|| format!("failed to create {}", path.display()))
        };
        Ok(Self {
            export: create(export)?,
            text: create(text)?,
            excerpt: Excerpt::default(),
        })
    }

    pub fn append(&mut self, record: &Record) -> Result<()> {
        self.export
            .write_all(&record.raw)
            .context("failed to write the journal export file")?;
        if let Some(line) = text_line(&record.entry) {
            writeln!(self.text, "{line}").context("failed to write the journal text file")?;
        }
        self.excerpt.record(&record.entry);
        Ok(())
    }

    pub fn excerpt(&self) -> &Excerpt {
        &self.excerpt
    }

    pub fn flush(&mut self) -> Result<()> {
        self.export
            .flush()
            .context("failed to write the journal export file")?;
        self.text
            .flush()
            .context("failed to write the journal text file")
    }
}

/// Most entries a failure excerpt keeps.
const EXCERPT_ENTRIES: usize = 100;

/// Highest `PRIORITY` an entry needs to appear in the excerpt: `err` (3) or more severe.
const EXCERPT_PRIORITY: u8 = 3;

/// Prefix of the units the harness adds to the guest, for its system and for its user.
const HARNESS_UNIT_PREFIX: &str = "hearth-vm-";

/// The latest journal entries worth showing when a scenario fails: those of Hearth's
/// session units and of the harness's own, and those of priority `err` or more severe. The report
/// on a late frame is left to the journal: it alone would fill the excerpt.
#[derive(Default)]
pub struct Excerpt {
    lines: VecDeque<String>,
    omitted: usize,
}

impl Excerpt {
    /// Keeps `entry` if it is relevant, dropping the oldest line past [`EXCERPT_ENTRIES`].
    pub fn record(&mut self, entry: &Entry) {
        if !is_relevant(entry) {
            return;
        }
        let Some(line) = text_line(entry) else {
            return;
        };
        if self.lines.len() == EXCERPT_ENTRIES {
            self.lines.pop_front();
            self.omitted += 1;
        }
        self.lines.push_back(line);
    }

    /// Number of earlier relevant entries that were dropped.
    pub fn omitted(&self) -> usize {
        self.omitted
    }

    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().map(String::as_str)
    }
}

/// Whether `entry` concerns the compositor, the shell, the recovery client, a game unit or a unit of the
/// harness, as `journalctl` matches units, or has priority `err` or more severe.
fn is_relevant(entry: &Entry) -> bool {
    let units = |fields: &[&str], matches: fn(&str) -> bool| {
        fields
            .iter()
            .filter_map(|field| entry.text(field))
            .any(matches)
    };
    let user = units(
        &["_SYSTEMD_USER_UNIT", "USER_UNIT", "COREDUMP_USER_UNIT"],
        |unit| {
            unit == COMPOSITOR_UNIT
                || unit == SHELL_UNIT
                || unit == RECOVERY_UNIT
                || unit.starts_with(GAME_UNIT_PREFIX)
                || unit.starts_with(HARNESS_UNIT_PREFIX)
        },
    );
    let system = units(&["_SYSTEMD_UNIT", "UNIT"], |unit| {
        unit.starts_with(HARNESS_UNIT_PREFIX) && unit != LATE_FRAMES_SERVICE
    });
    let severe = entry
        .text("PRIORITY")
        .and_then(|priority| priority.parse::<u8>().ok())
        .is_some_and(|priority| priority <= EXCERPT_PRIORITY);
    user || system || severe
}

/// `<identifier>[<pid>]: <message>`, as journalctl prints it, for entries with a message.
fn text_line(entry: &Entry) -> Option<String> {
    let message = String::from_utf8_lossy(entry.get("MESSAGE")?);
    let identifier = entry
        .text("SYSLOG_IDENTIFIER")
        .or_else(|| entry.text("_COMM"))
        .unwrap_or("unknown");
    Some(match entry.text("_PID") {
        Some(pid) => format!("{identifier}[{pid}]: {message}"),
        None => format!("{identifier}: {message}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::journal::entry;
    use crate::vm::scenario::{DATA_UNIT, GAMEPAD_UNIT, SERVICES_UNIT, VERSION_UNIT};

    #[test]
    fn renders_entries_like_journalctl() {
        let line = |fields: &[(&str, &str)]| text_line(&entry(fields));
        assert_eq!(
            line(&[
                ("SYSLOG_IDENTIFIER", "hearth-compositor"),
                ("_PID", "812"),
                ("_COMM", "hearth-composit"),
                ("MESSAGE", "first-frame output=Virtual-1 1280x800"),
            ])
            .as_deref(),
            Some("hearth-compositor[812]: first-frame output=Virtual-1 1280x800")
        );
        assert_eq!(
            line(&[
                ("SYSLOG_IDENTIFIER", "kernel"),
                ("MESSAGE", "Linux version")
            ])
            .as_deref(),
            Some("kernel: Linux version")
        );
        assert_eq!(
            line(&[("_COMM", "app"), ("_PID", "7"), ("MESSAGE", "hi")]).as_deref(),
            Some("app[7]: hi")
        );
        assert_eq!(line(&[("SYSLOG_IDENTIFIER", "app"), ("_PID", "7")]), None);
    }

    #[test]
    fn excerpt_keeps_session_harness_and_error_entries() {
        let mut excerpt = Excerpt::default();
        for fields in [
            [("_SYSTEMD_USER_UNIT", COMPOSITOR_UNIT), ("PRIORITY", "6")],
            [("USER_UNIT", COMPOSITOR_UNIT), ("PRIORITY", "5")],
            [("COREDUMP_USER_UNIT", COMPOSITOR_UNIT), ("PRIORITY", "2")],
            [("_SYSTEMD_USER_UNIT", SHELL_UNIT), ("PRIORITY", "6")],
            [("_SYSTEMD_USER_UNIT", RECOVERY_UNIT), ("PRIORITY", "6")],
            [
                ("_SYSTEMD_USER_UNIT", "hearth-game-0123.service"),
                ("PRIORITY", "6"),
            ],
            [("_SYSTEMD_UNIT", GAMEPAD_UNIT), ("PRIORITY", "6")],
            [("UNIT", VERSION_UNIT), ("PRIORITY", "6")],
            [("_SYSTEMD_UNIT", LATE_FRAMES_SERVICE), ("PRIORITY", "6")],
            [("_SYSTEMD_USER_UNIT", DATA_UNIT), ("PRIORITY", "6")],
            [("USER_UNIT", SERVICES_UNIT), ("PRIORITY", "6")],
            [("_SYSTEMD_UNIT", "pipewire.service"), ("PRIORITY", "3")],
            [("_SYSTEMD_UNIT", "pipewire.service"), ("PRIORITY", "4")],
            [
                ("_SYSTEMD_UNIT", "systemd-logind.service"),
                ("PRIORITY", "x"),
            ],
        ] {
            let mut fields = fields.to_vec();
            fields.extend([("SYSLOG_IDENTIFIER", "app"), ("MESSAGE", fields[0].0)]);
            excerpt.record(&entry(&fields));
        }
        let lines: Vec<&str> = excerpt.lines().collect();
        assert_eq!(
            lines,
            [
                "app: _SYSTEMD_USER_UNIT",
                "app: USER_UNIT",
                "app: COREDUMP_USER_UNIT",
                "app: _SYSTEMD_USER_UNIT",
                "app: _SYSTEMD_USER_UNIT",
                "app: _SYSTEMD_USER_UNIT",
                "app: _SYSTEMD_UNIT",
                "app: UNIT",
                "app: _SYSTEMD_USER_UNIT",
                "app: USER_UNIT",
                "app: _SYSTEMD_UNIT",
            ]
        );
        assert_eq!(excerpt.omitted(), 0);
    }

    #[test]
    fn excerpt_keeps_the_latest_entries() {
        let mut excerpt = Excerpt::default();
        for index in 0..EXCERPT_ENTRIES + 5 {
            let message = index.to_string();
            excerpt.record(&entry(&[
                ("SYSLOG_IDENTIFIER", "app"),
                ("PRIORITY", "3"),
                ("MESSAGE", &message),
            ]));
        }
        assert_eq!(excerpt.omitted(), 5);
        assert_eq!(excerpt.lines().count(), EXCERPT_ENTRIES);
        assert_eq!(excerpt.lines().next(), Some("app: 5"));
    }

    /// A reader that replays scripted results and raises `finishing` once exhausted.
    struct Scripted {
        reads: VecDeque<io::Result<&'static [u8]>>,
        finishing: Arc<AtomicBool>,
    }

    impl Read for Scripted {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let Some(read) = self.reads.pop_front() else {
                self.finishing.store(true, Ordering::Relaxed);
                return Err(io::ErrorKind::WouldBlock.into());
            };
            let data = read?;
            buf[..data.len()].copy_from_slice(data);
            Ok(data.len())
        }
    }

    #[test]
    fn timeouts_end_reads_only_once_finishing() {
        let finishing = Arc::new(AtomicBool::new(false));
        let stream = UntilFinished {
            stream: Scripted {
                reads: VecDeque::from([
                    Ok(b"MESSAGE=a\nPRI".as_slice()),
                    Err(io::ErrorKind::WouldBlock.into()),
                    Err(io::ErrorKind::TimedOut.into()),
                    Ok(b"ORITY=3\n\n".as_slice()),
                ]),
                finishing: Arc::clone(&finishing),
            },
            finishing,
        };
        let (sender, receiver) = mpsc::channel();
        forward_entries(stream, &sender);
        drop(sender);
        let records: Vec<Record> = receiver.into_iter().collect();
        let [record] = records.as_slice() else {
            panic!("expected one entry, got {}", records.len());
        };
        assert_eq!(record.entry.text("PRIORITY"), Some("3"));
    }
}
