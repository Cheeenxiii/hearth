//! The console a disc image is for, as its own file system tells: other consoles' discs
//! have the same file names ([ADR 0018](../../../docs/adr/0018-game-library.md)).

use flate2::{Decompress, FlushDecompress, Status};
use hearth_games::SystemId;

use crate::cue;
use crate::files::{At, Folder, Found, GameFile};
use crate::package::PackageError;

/// The bytes of a sector that belong to its files.
pub(crate) const SECTOR: usize = 2048;

/// A sector as the drive reads it from a CD: 12 bytes to find its start, the 3 of its
/// address, its mode, and in mode 2 a header of 8 before its data.
pub(crate) const RAW_SECTOR: usize = 2352;
const MODE_AT: usize = 15;

/// The same in mode 2, from the header on.
pub(crate) const HEADED_SECTOR: usize = 2336;

/// The sector of the primary volume descriptor of ISO 9660.
const VOLUME: u32 = 16;

/// Most sectors read of the disc's first folder. It holds a few files.
const FOLDER_LIMIT: u32 = 16;

/// How far into an entry of an archive a disc is read, in bytes: the entry is
/// unpacked about that far, and kept in memory. Discs have what tells their console at
/// their start.
const ENTRY_REACH: u64 = 16 << 20;

/// The largest block of a compressed image. The usual ones are under 32 KB.
const BLOCK_LIMIT: u32 = 1 << 20;

/// How a file holds the disc.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Image {
    /// The data of its sectors, one after the other.
    Iso,
    /// The same, in blocks compressed one by one.
    Cso,
    /// The format of MAME.
    Chd,
    /// Files that a sheet describes.
    Cue,
}

impl Image {
    /// The consoles whose engines play such a file.
    pub(crate) fn systems(self) -> &'static [SystemId] {
        match self {
            Self::Iso | Self::Cso => &[SystemId::Psp],
            Self::Chd => &[SystemId::Ps1, SystemId::Psp],
            Self::Cue => &[SystemId::Ps1],
        }
    }
}

/// The console the disc of `image` is for, or `None` when it is none of those known. Its
/// file is `entry`, of `folder`; `files` are the game's when it is of several.
pub(crate) fn system(
    image: Image,
    entry: &Found,
    files: &[GameFile],
    folder: &mut dyn Folder,
) -> Result<Option<SystemId>, PackageError> {
    match image {
        Image::Iso => {
            let mut read = |number| read_at(folder, entry, at(number, SECTOR), SECTOR);
            identify(&mut read)
        }
        Image::Cso => Cso::open(folder, entry)?.map_or(Ok(None), |mut cso| {
            identify(&mut |number| cso.sector(number))
        }),
        Image::Chd => folder.system_of_chd(entry),
        Image::Cue => {
            let Some(track) = cue::data_track(entry, folder)? else {
                return Ok(None);
            };
            let Some(file) = files.first().and_then(|sheet| {
                let path = cue::beside(&sheet.path, &track.file);
                files.iter().find(|file| file.path == path)
            }) else {
                return Ok(None);
            };
            identify(&mut |number| {
                let sector = track.first_sector + u64::from(number);
                let bytes = read_at(
                    folder,
                    &file.found,
                    sector * track.sector_size as u64,
                    track.sector_size,
                )?;
                Ok(bytes.and_then(|bytes| data(&bytes)))
            })
        }
    }
}

pub(crate) type ReadSector<'a> = dyn FnMut(u32) -> Result<Option<Vec<u8>>, PackageError> + 'a;

/// `sector` gives the data of a sector, or `None` past the end of the disc.
pub(crate) fn identify(sector: &mut ReadSector<'_>) -> Result<Option<SystemId>, PackageError> {
    let Some(volume) = sector(VOLUME)? else {
        return Ok(None);
    };
    if &volume[1..6] != b"CD001" {
        return Ok(None);
    }
    let system = &volume[8..40];
    let end = system
        .iter()
        .rposition(|byte| !matches!(byte, b' ' | 0))
        .map_or(0, |last| last + 1);
    match &system[..end] {
        b"PSP GAME" => Ok(Some(SystemId::Psp)),
        // The discs of the PlayStation 2 say the same.
        b"PLAYSTATION" if !starts_a_playstation_2(&volume, sector)? => Ok(Some(SystemId::Ps1)),
        _ => Ok(None),
    }
}

/// Whether the file that names the disc's program does it as the PlayStation 2 reads it.
/// Early discs of the first PlayStation have no such file.
fn starts_a_playstation_2(
    volume: &[u8],
    sector: &mut ReadSector<'_>,
) -> Result<bool, PackageError> {
    const ROOT: usize = 156;
    let (first, size) = extent(&volume[ROOT..]);
    let sectors = size.div_ceil(SECTOR as u32).min(FOLDER_LIMIT);
    for number in 0..sectors {
        let Some(folder) = sector(first.saturating_add(number))? else {
            break;
        };
        let mut records = &folder[..];
        while let Some(&length) = records.first()
            && let Some((record, rest)) = records.split_at_checked(length.into())
            && record.len() > 33
        {
            let name = &record[33..];
            if name.len() >= 10 && name[..10].eq_ignore_ascii_case(b"SYSTEM.CNF") {
                let text = sector(extent(record).0)?.unwrap_or_default();
                return Ok(text.windows(5).any(|word| word == b"BOOT2"));
            }
            records = rest;
        }
    }
    Ok(false)
}

/// The first sector and the size of what a folder's record describes.
fn extent(record: &[u8]) -> (u32, u32) {
    (little_endian(record, 2), little_endian(record, 10))
}

fn little_endian(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(std::array::from_fn(|index| bytes[at + index]))
}

/// Where the sector `number` is in an image whose sectors take `size` bytes.
fn at(number: u32, size: usize) -> u64 {
    u64::from(number) * size as u64
}

/// `size` bytes of a file, or `None` when it ends before, or is not read that far.
fn read_at(
    folder: &mut dyn Folder,
    file: &Found,
    offset: u64,
    size: usize,
) -> Result<Option<Vec<u8>>, PackageError> {
    if !is_in_reach(file, offset) {
        return Ok(None);
    }
    let bytes = folder.read_at(file, offset, size as u64)?;
    Ok((bytes.len() == size).then_some(bytes))
}

/// The data of a sector of a CD, stored with or without what surrounds it.
pub(crate) fn data(sector: &[u8]) -> Option<Vec<u8>> {
    const HEADER_OF_MODE_2: usize = 8;
    let start = match sector.len() {
        SECTOR => 0,
        RAW_SECTOR => match sector[MODE_AT] & 3 {
            2 => MODE_AT + 1 + HEADER_OF_MODE_2,
            _ => MODE_AT + 1,
        },
        _ => HEADER_OF_MODE_2,
    };
    sector.get(start..start + SECTOR).map(<[u8]>::to_vec)
}

fn is_in_reach(file: &Found, offset: u64) -> bool {
    let end = match file.at {
        At::File(_) | At::Written(_) => file.size,
        At::Entry(_) => file.size.min(ENTRY_REACH),
    };
    offset < end
}

struct Cso<'a> {
    folder: &'a mut dyn Folder,
    file: &'a Found,
    block_size: u32,
    /// Offsets are in units of two to this power.
    shift: u32,
}

impl<'a> Cso<'a> {
    fn open(folder: &'a mut dyn Folder, file: &'a Found) -> Result<Option<Self>, PackageError> {
        let Some(header) = read_at(folder, file, 0, Self::HEADER)? else {
            return Ok(None);
        };
        let block_size = little_endian(&header, 16);
        let shift = header[21].into();
        let known = header.starts_with(b"CISO")
            && header[20] <= 1
            && (SECTOR as u32..=BLOCK_LIMIT).contains(&block_size)
            && block_size.is_multiple_of(SECTOR as u32)
            && shift < 32;
        Ok(known.then_some(Self {
            folder,
            file,
            block_size,
            shift,
        }))
    }

    const HEADER: usize = 24;

    fn sector(&mut self, number: u32) -> Result<Option<Vec<u8>>, PackageError> {
        const NOT_COMPRESSED: u32 = 1 << 31;
        let offset = at(number, SECTOR);
        let block = offset / u64::from(self.block_size);
        let index = Self::HEADER as u64 + 4 * block;
        let Some(index) = read_at(self.folder, self.file, index, 8)? else {
            return Ok(None);
        };
        let [start, end] =
            [0, 4].map(|at| u64::from(little_endian(&index, at) & !NOT_COMPRESSED) << self.shift);
        // Offsets are rounded up, so a block may end with a few bytes that are not its own.
        let stored = end
            .saturating_sub(start)
            .min(2 * u64::from(self.block_size));
        if !is_in_reach(self.file, start) {
            return Ok(None);
        }
        let stored = self.folder.read_at(self.file, start, stored)?;
        let bytes = if little_endian(&index, 0) & NOT_COMPRESSED == 0 {
            inflate(&stored, self.block_size as usize)?
        } else {
            stored
        };
        let start = (offset % u64::from(self.block_size)) as usize;
        Ok(bytes.get(start..start + SECTOR).map(<[u8]>::to_vec))
    }
}

fn inflate(stored: &[u8], size: usize) -> Result<Vec<u8>, PackageError> {
    let mut bytes = Vec::with_capacity(size);
    let status = Decompress::new(false)
        .decompress_vec(stored, &mut bytes, FlushDecompress::Finish)
        .map_err(|_| PackageError::Damaged)?;
    match status {
        Status::StreamEnd => Ok(bytes),
        _ => Err(PackageError::Damaged),
    }
}
