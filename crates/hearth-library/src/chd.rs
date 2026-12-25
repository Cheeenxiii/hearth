//! The console of the disc in a CHD file, the format of MAME. A damaged file can make the
//! crate that reads it panic or take all memory, so a process of its own reads it, the
//! program `hearth-disc`, whose crash is the answer that the file is damaged
//! ([ADR 0018](../../../docs/adr/0018-game-library.md)).

use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::os::fd::AsFd as _;
use std::path::Path;
use std::process::{Command, ExitCode, Output, Stdio};
use std::rc::Rc;
use std::time::Duration;

use chd::Chd;
use chd::header::Header;
use chd::map::{CompressionTypeLegacy, CompressionTypeV5, MapEntry};
use chd::metadata::{KnownMetadata, Metadata, MetadataTag as _};
use hearth_games::SystemId;
use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};
use tracing::error;

use crate::disc::{HEADED_SECTOR, RAW_SECTOR, SECTOR, data, identify};
use crate::interrupt::Interrupt;
use crate::package::{self, PackageError};

/// The program, where the image installs it.
pub const DISC_READER: &str = "/usr/bin/hearth-disc";

/// The argument it is started with, by which a program that does more than read discs knows
/// what is asked of it.
pub const READ_DISC: &str = "read-disc";

/// The most memory it takes, in bytes. The map of the largest disc has 25 MB.
const MEMORY: u64 = 256 << 20;

/// The most processor time it takes, in seconds. A disc takes a few hundredths of one.
const WORK: u64 = 10;

/// What it exits with when the file is not one it reads, and when the drive failed. Any
/// other end but a success is that of a damaged file.
const NOT_RECOGNISED: u8 = 3;
const UNREADABLE: u8 = 4;

/// How often the end of the program is looked for. A disc takes about as long.
const POLL: Duration = Duration::from_millis(5);

/// The program that reads CHD files, stopped when `interrupt` is set.
#[derive(Clone, Copy)]
pub(crate) struct DiscReader<'a> {
    pub program: &'a Path,
    pub interrupt: &'a Interrupt,
}

impl DiscReader<'_> {
    /// The console of the disc in the file at `path`. A program that cannot run, or that is
    /// stopped, has not read the file.
    pub(crate) fn system(self, path: &Path) -> Result<Option<SystemId>, PackageError> {
        let file = File::open(path).map_err(package::from_io)?;
        let output = self.run(file).map_err(|error| {
            error!(program = %self.program.display(), %error, "cannot run the reader of discs");
            PackageError::Unreadable
        })?;
        if output.status.success() {
            return Ok(str::from_utf8(&output.stdout)
                .ok()
                .and_then(|system| system.parse().ok()));
        }
        Err(match output.status.code().map(u8::try_from) {
            Some(Ok(NOT_RECOGNISED)) => PackageError::NotRecognised,
            Some(Ok(UNREADABLE)) => PackageError::Unreadable,
            _ if self.interrupt.get().is_some() => PackageError::Unreadable,
            _ => PackageError::Damaged,
        })
    }

    fn run(self, file: File) -> io::Result<Output> {
        let mut program = Command::new(self.program)
            .arg(READ_DISC)
            .stdin(file)
            .stdout(Stdio::piped())
            .spawn()?;
        while program.try_wait()?.is_none() {
            if self.interrupt.wait(POLL).is_some() {
                program.kill()?;
                break;
            }
        }
        program.wait_with_output()
    }
}

/// The program `hearth-disc`, or another in its place when it is started with
/// [`READ_DISC`], which calls this first since it limits the whole process: writes the console of the disc in the CHD file that is its
/// standard input, or nothing for a disc of none known.
pub fn read_disc() -> ExitCode {
    match limit().map_err(package::from_io).and_then(|()| tell()) {
        Ok(system) => {
            if let Some(system) = system {
                print!("{system}");
            }
            ExitCode::SUCCESS
        }
        Err(
            PackageError::NotRecognised | PackageError::NeedsNewerHearth | PackageError::Encrypted,
        ) => NOT_RECOGNISED.into(),
        Err(PackageError::Unreadable) => UNREADABLE.into(),
        Err(PackageError::Damaged) => ExitCode::FAILURE,
    }
}

/// Bounds what a file can make the process take. Its end is expected, so no core is
/// dumped.
fn limit() -> io::Result<()> {
    for (resource, limit) in [(Resource::As, MEMORY), (Resource::Cpu, WORK)] {
        let limit = Rlimit {
            current: Some(limit),
            maximum: Some(limit),
        };
        setrlimit(resource, limit)?;
    }
    set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
    Ok(())
}

fn tell() -> Result<Option<SystemId>, PackageError> {
    let file = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map_err(package::from_io)?;
    DiscChd::open(file.into())?.map_or(Ok(None), |mut chd| {
        identify(&mut |number| chd.sector(number))
    })
}

/// A CD or a DVD in a CHD file.
struct DiscChd {
    chd: Chd<Watched>,
    failure: Failure,
    /// The bytes a sector takes in the file, and those of the disc among them.
    unit: usize,
    sector_size: usize,
    /// The sectors stored before the first track's own.
    before: u64,
}

impl DiscChd {
    fn open(file: File) -> Result<Option<Self>, PackageError> {
        let failure = Failure::default();
        let mut file = Watched {
            file: BufReader::new(file),
            failure: failure.clone(),
        };
        let header = Header::try_read_header(&mut file).map_err(|error| failure.reason(&error))?;
        if header.has_parent() {
            return Ok(None);
        }
        let mut chd = Chd::open(file, None).map_err(|error| failure.reason(&error))?;
        let entries: Vec<Metadata> = chd
            .metadata_refs()
            .try_into()
            .map_err(|error| failure.reason(&error))?;
        let first_track = entries.iter().find(|entry| {
            [KnownMetadata::CdRomTrack, KnownMetadata::CdRomTrack2]
                .iter()
                .any(|tag| tag.metatag() == entry.metatag)
        });
        let (sector_size, before) = match first_track {
            Some(track) => match cd_track(&String::from_utf8_lossy(&track.value)) {
                Some(track) => track,
                None => return Ok(None),
            },
            None if entries
                .iter()
                .any(|entry| entry.metatag.to_be_bytes() == *b"DVD ") =>
            {
                (SECTOR, 0)
            }
            None => return Ok(None),
        };
        let unit = header.unit_bytes() as usize;
        Ok((unit >= sector_size).then_some(Self {
            chd,
            failure,
            unit,
            sector_size,
            before,
        }))
    }

    fn sector(&mut self, number: u32) -> Result<Option<Vec<u8>>, PackageError> {
        let hunk_size = u64::from(self.chd.header().hunk_size());
        let offset = (self.before + u64::from(number)) * self.unit as u64;
        let hunk = u32::try_from(offset / hunk_size).unwrap_or(u32::MAX);
        if hunk >= self.chd.header().hunk_count() {
            return Ok(None);
        }
        let hunk = self.stored(hunk)?;
        let mut bytes = self.chd.get_hunksized_buffer();
        let size = self
            .chd
            .hunk(hunk)
            .and_then(|mut hunk| hunk.read_hunk_in(&mut Vec::new(), &mut bytes))
            .map_err(|error| self.failure.reason(&error))?;
        if size < bytes.len() {
            return Err(PackageError::Damaged);
        }
        let start = (offset % hunk_size) as usize;
        Ok(bytes.get(start..start + self.sector_size).and_then(data))
    }

    /// The hunk that holds the bytes of `hunk`, which may be the same as an earlier one's.
    fn stored(&self, mut hunk: u32) -> Result<u32, PackageError> {
        loop {
            let same = match self.chd.map().get_entry(hunk as usize) {
                Some(MapEntry::V5Compressed(entry)) => {
                    let same = matches!(entry.hunk_type(), Ok(CompressionTypeV5::CompressionSelf));
                    same.then(|| entry.block_offset())
                }
                Some(MapEntry::LegacyEntry(entry)) => {
                    let same = matches!(entry.hunk_type(), Ok(CompressionTypeLegacy::SelfHunk));
                    same.then(|| entry.block_offset())
                }
                _ => None,
            };
            let Some(same) = same else {
                return Ok(hunk);
            };
            hunk = u32::try_from(same)
                .ok()
                .filter(|&same| same < hunk)
                .ok_or(PackageError::Damaged)?;
        }
    }
}

/// What the description of a track of data says of it: the size of its sectors, and how
/// many the file has before its own. A gap is in the file when its type starts with `V`.
fn cd_track(description: &str) -> Option<(usize, u64)> {
    let field = |name: &str| {
        description
            .trim_end_matches('\0')
            .split_whitespace()
            .find_map(|field| field.strip_prefix(name)?.strip_prefix(':'))
    };
    let sector_size = match field("TYPE")? {
        "MODE1" | "MODE2_FORM1" => SECTOR,
        "MODE1_RAW" | "MODE2_RAW" => RAW_SECTOR,
        "MODE2" | "MODE2_FORM_MIX" => HEADED_SECTOR,
        _ => return None,
    };
    let before = match field("PGTYPE") {
        Some(kind) if kind.starts_with('V') => field("PREGAP")?.parse().ok()?,
        _ => 0,
    };
    Some((sector_size, before))
}

/// Whether the drive failed, which the errors of the decoder do not tell from a damaged
/// file.
#[derive(Clone, Default)]
struct Failure(Rc<Cell<bool>>);

impl Failure {
    fn reason(&self, error: &chd::Error) -> PackageError {
        match error {
            _ if self.0.get() => PackageError::Unreadable,
            chd::Error::UnsupportedVersion => PackageError::NotRecognised,
            _ => PackageError::Damaged,
        }
    }
}

/// Fills what it is given to read into as far as the file goes, since the decoder takes a
/// short read for the end of the file.
struct Watched {
    file: BufReader<File>,
    failure: Failure,
}

impl Read for Watched {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut read = 0;
        while read < buffer.len() {
            match self.file.read(&mut buffer[read..]) {
                Ok(0) => break,
                Ok(more) => read += more,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => {
                    self.failure.0.set(true);
                    return Err(error);
                }
            }
        }
        Ok(read)
    }
}

impl Seek for Watched {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    #[test]
    fn a_program_that_cannot_run_has_not_read_the_file() -> io::Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        let reader = DiscReader {
            program: Path::new("/nowhere"),
            interrupt: &Interrupt::new(),
        };
        assert_eq!(reader.system(file.path()), Err(PackageError::Unreadable));
        Ok(())
    }

    #[test]
    fn an_interrupt_stops_the_program() -> io::Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        let interrupt = Interrupt::new();
        let reader = DiscReader {
            program: Path::new("yes"), // never ends
            interrupt: &interrupt,
        };
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(10 * POLL);
                interrupt.stop();
            });
            assert_eq!(reader.system(file.path()), Err(PackageError::Unreadable));
        });
        Ok(())
    }
}
