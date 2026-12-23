//! Disc images that the tests write.

use std::io::Write as _;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

pub const SECTOR: usize = 2048;
pub const RAW_SECTOR: usize = 2352;

/// The sectors of a test disc: those of ISO 9660, then its root folder and the file that
/// names its program.
pub const VOLUME: usize = 16;
const ROOT: usize = 17;
const START: usize = 18;
pub const SECTORS: usize = 19;

/// The image of a disc whose volume descriptor names `system`, and whose program is named
/// by `start`, if it has such a file.
pub fn iso(system: &str, start: Option<&str>) -> Vec<u8> {
    let mut image = vec![0; SECTORS * SECTOR];
    let mut put = |at: usize, bytes: &[u8]| image[at..][..bytes.len()].copy_from_slice(bytes);
    let volume = VOLUME * SECTOR;
    put(volume, b"\x01CD001\x01");
    put(volume + 8, format!("{system:32}").as_bytes());
    put(volume + 156, &record(b"\0", ROOT, SECTOR));
    let mut folder = [record(b"\0", ROOT, SECTOR), record(b"\x01", ROOT, SECTOR)].concat();
    if let Some(start) = start {
        folder.extend(record(b"SYSTEM.CNF;1", START, start.len()));
        put(START * SECTOR, start.as_bytes());
    }
    put(ROOT * SECTOR, &folder);
    image
}

fn record(name: &[u8], sector: usize, size: usize) -> Vec<u8> {
    let mut record = vec![0; 33];
    record[2..6].copy_from_slice(&(sector as u32).to_le_bytes());
    record[10..14].copy_from_slice(&(size as u32).to_le_bytes());
    record[32] = name.len() as u8;
    record.extend(name);
    record.resize(record.len().next_multiple_of(2), 0);
    record[0] = record.len() as u8;
    record
}

const PROGRAM: &str = "BOOT = cdrom:\\SLUS_000.01;1\r\n";

pub fn playstation() -> Vec<u8> {
    iso("PLAYSTATION", Some(PROGRAM))
}

/// The sectors of an image as a drive reads them from a CD in `mode`.
pub fn raw(image: &[u8], mode: u8) -> Vec<u8> {
    let sectors = image.chunks_exact(SECTOR).map(|data| {
        let mut sector = vec![0; 15];
        sector.push(mode);
        sector.resize(if mode == 2 { 24 } else { 16 }, 0);
        sector.extend(data);
        sector.resize(RAW_SECTOR, 0);
        sector
    });
    sectors.flatten().collect()
}

/// A CHD file whose sectors, stored as they are, take `unit` bytes each.
pub fn chd(sectors: &[u8], unit: usize, tag: &[u8; 4], description: &str) -> Vec<u8> {
    const HEADER: usize = 124;
    const UNITS: usize = 4;
    let hunk = UNITS * unit;
    let mut sectors = sectors.to_vec();
    sectors.resize(sectors.len().next_multiple_of(hunk), 0);
    let hunks = sectors.len() / hunk;
    let map = HEADER;
    let metadata = map + 4 * hunks;
    // The offsets of hunks are in hunks.
    let data = (metadata + 16 + description.len() + 1).next_multiple_of(hunk);

    let mut file = b"MComprHD".to_vec();
    file.extend((HEADER as u32).to_be_bytes());
    file.extend(5_u32.to_be_bytes());
    file.extend([0; 16]); // not compressed
    for size in [sectors.len(), map, metadata] {
        file.extend((size as u64).to_be_bytes());
    }
    for size in [hunk, unit] {
        file.extend((size as u32).to_be_bytes());
    }
    file.resize(HEADER, 0);
    for index in 0..hunks {
        file.extend(((data / hunk + index) as u32).to_be_bytes());
    }
    file.extend(tag);
    file.extend((description.len() as u32 + 1).to_be_bytes());
    file.extend([0; 8]); // the last of its kind
    file.extend(description.as_bytes());
    file.resize(data, 0);
    file.extend(sectors);
    file
}

/// The sectors of a CD as CHD files have them, each with the 96 bytes of its subchannels.
fn with_subchannels(sectors: &[u8], size: usize) -> Vec<u8> {
    let padded = sectors.chunks_exact(size).map(|sector| {
        let mut unit = sector.to_vec();
        unit.resize(RAW_SECTOR + 96, 0);
        unit
    });
    padded.flatten().collect()
}

pub fn cd_chd(sectors: &[u8], size: usize, description: &str) -> Vec<u8> {
    chd(
        &with_subchannels(sectors, size),
        RAW_SECTOR + 96,
        b"CHT2",
        description,
    )
}

pub const TRACK: &str = "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:19 PREGAP:0 PGTYPE:MODE1 PGSUB:RW \
                     POSTGAP:0";

pub fn zip(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        zip.start_file(*name, SimpleFileOptions::default())?;
        zip.write_all(bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}
