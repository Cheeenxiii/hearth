//! A PlayStation disc: the image of its only track, and the cue sheet that
//! describes it or the single file that holds both.
//!
//! The track holds an ISO 9660 file system with the two files the console's
//! boot needs, `SYSTEM.CNF` and the executable it names. The first 16
//! sectors, where a pressed disc carries Sony's licence text and logo, are
//! left empty: the free BIOS does not look at them.

/// Name of the image in the cue sheet, relative to it.
pub const IMAGE_NAME: &str = "game.bin";

/// Bytes of user data in a sector, and of a whole raw sector.
pub const DATA: usize = 2048;
const RAW: usize = 2352;

/// The sectors of the file system, whose layout is fixed.
const VOLUME_DESCRIPTOR: usize = 16;
const TERMINATOR: usize = 17;
const PATH_TABLE_LITTLE: usize = 18;
const PATH_TABLE_BIG: usize = 19;
const ROOT: usize = 20;
const SYSTEM_CNF: usize = 21;
pub const EXECUTABLE: usize = 22;

/// The least a pressed disc lasts, 4 seconds.
const SECTORS: usize = 300;

/// Where an executable is loaded, 64 KiB into the RAM: the first address
/// the BIOS leaves to games.
pub const LOAD_ADDRESS: u32 = 0x8001_0000;

/// The top of the RAM, less what the BIOS keeps there.
const STACK: u32 = 0x801F_FF00;

/// A disc in the two files that hold it.
pub struct Disc {
    pub cue: Vec<u8>,
    pub image: Vec<u8>,
}

impl Disc {
    /// A disc that starts `code`, a program loaded and entered at
    /// [`LOAD_ADDRESS`], from an executable file called `name`.
    pub fn new(name: &str, code: &[u8]) -> Disc {
        let executable = executable(code);
        let system_cnf =
            format!("BOOT = cdrom:\\{name};1\r\nTCB = 4\r\nEVENT = 10\r\nSTACK = {STACK:X}\r\n");
        let mut sectors = vec![[0; DATA]; SECTORS];
        let mut place = |sector: usize, data: &[u8]| {
            for (sector, chunk) in sectors[sector..].iter_mut().zip(data.chunks(DATA)) {
                sector[..chunk.len()].copy_from_slice(chunk);
            }
        };
        place(VOLUME_DESCRIPTOR, &volume_descriptor());
        place(TERMINATOR, b"\xFFCD001\x01");
        place(PATH_TABLE_LITTLE, &path_table(u32::to_le_bytes, [1, 0]));
        place(PATH_TABLE_BIG, &path_table(u32::to_be_bytes, [0, 1]));
        place(
            ROOT,
            &[
                directory_record(b"\0", ROOT, DATA),
                directory_record(b"\x01", ROOT, DATA),
                directory_record(format!("{name};1").as_bytes(), EXECUTABLE, executable.len()),
                directory_record(b"SYSTEM.CNF;1", SYSTEM_CNF, system_cnf.len()),
            ]
            .concat(),
        );
        place(SYSTEM_CNF, system_cnf.as_bytes());
        place(EXECUTABLE, &executable);
        Disc {
            cue: format!(
                "FILE \"{IMAGE_NAME}\" BINARY\r\n  TRACK 01 MODE2/2352\r\n    INDEX 01 00:00:00\r\n"
            )
            .into_bytes(),
            image: sectors
                .iter()
                .enumerate()
                .flat_map(|(lba, data)| raw_sector(lba, data))
                .collect(),
        }
    }
}

/// Sectors in a hunk of a CHD file, as `chdman` makes them, and the bytes each
/// takes there: the raw sector and its subchannel.
const HUNK_SECTORS: usize = 8;
const CHD_SECTOR: usize = RAW + 96;

impl Disc {
    /// The disc in one file: a CHD of version 5, whose hunks are not
    /// compressed.
    pub fn chd(&self) -> Vec<u8> {
        const HEADER: usize = 124;
        const HUNK: usize = HUNK_SECTORS * CHD_SECTOR;
        let track = format!(
            "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:{SECTORS} PREGAP:0 PGTYPE:MODE1 PGSUB:RW POSTGAP:0\0"
        );
        let hunks = SECTORS.div_ceil(HUNK_SECTORS);
        let map = HEADER + 16 + track.len();

        let mut file = Vec::new();
        file.extend(b"MComprHD");
        file.extend((HEADER as u32).to_be_bytes());
        file.extend(5u32.to_be_bytes());
        file.extend([0; 16]); // no compression
        file.extend(((hunks * HUNK) as u64).to_be_bytes());
        file.extend((map as u64).to_be_bytes());
        file.extend((HEADER as u64).to_be_bytes()); // the metadata
        file.extend((HUNK as u32).to_be_bytes());
        file.extend((CHD_SECTOR as u32).to_be_bytes());
        file.resize(HEADER, 0); // no digest and no parent

        file.extend(b"CHT2");
        file.extend((track.len() as u32).to_be_bytes());
        file.extend([0; 8]); // the last metadata
        file.extend(track.as_bytes());

        // Where each hunk is, in hunks from the start of the file.
        let first = (map + 4 * hunks).div_ceil(HUNK);
        for hunk in first..first + hunks {
            file.extend((hunk as u32).to_be_bytes());
        }
        file.resize(first * HUNK, 0);
        for sector in self.image.chunks(RAW) {
            file.extend(sector);
            file.extend([0; CHD_SECTOR - RAW]);
        }
        file.resize((first + hunks) * HUNK, 0);
        file
    }
}

/// A `PS-X EXE` file: a header of one sector, then the program in whole
/// sectors.
fn executable(code: &[u8]) -> Vec<u8> {
    let size = code.len().next_multiple_of(DATA);
    let mut file = vec![0; DATA + size];
    file[..8].copy_from_slice(b"PS-X EXE");
    let mut field = |at: usize, value: u32| {
        file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    field(0x10, LOAD_ADDRESS); // entry point
    field(0x18, LOAD_ADDRESS);
    field(0x1C, size as u32);
    field(0x30, STACK);
    file[DATA..DATA + code.len()].copy_from_slice(code);
    file
}

/// A sector as the disc carries it: Mode 2 Form 1. Its error correction code
/// is left empty: it only serves a sector whose detection code is wrong.
fn raw_sector(lba: usize, data: &[u8; DATA]) -> [u8; RAW] {
    let bcd = |value: usize| (value / 10 * 16 + value % 10) as u8;
    // The program area starts 2 seconds into the disc; 75 sectors a second.
    let frame = lba + 150;
    let mut raw = [0; RAW];
    raw[1..11].fill(0xFF);
    raw[12] = bcd(frame / 75 / 60);
    raw[13] = bcd(frame / 75 % 60);
    raw[14] = bcd(frame % 75);
    raw[15] = 2;
    // The subheader, twice: file 0, channel 0, data.
    raw[18] = 0x08;
    raw[22] = 0x08;
    raw[24..24 + DATA].copy_from_slice(data);
    let code = error_detection_code(&raw[16..24 + DATA]);
    raw[24 + DATA..28 + DATA].copy_from_slice(&code.to_le_bytes());
    raw
}

/// The CRC of a sector: polynomial (x^16 + x^15 + x^2 + 1)(x^16 + x^2 + x + 1),
/// least significant bit first.
fn error_detection_code(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |code, &byte| {
        (0..8).fold(code ^ u32::from(byte), |code, _| {
            code >> 1 ^ if code & 1 == 1 { 0xD801_8001 } else { 0 }
        })
    })
}

/// A number the file system stores in both byte orders.
fn both(value: u32) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&value.to_le_bytes());
    bytes[4..].copy_from_slice(&value.to_be_bytes());
    bytes
}

fn both_16(value: u16) -> [u8; 4] {
    let [low, high] = value.to_le_bytes();
    [low, high, high, low]
}

fn directory_record(name: &[u8], sector: usize, size: usize) -> Vec<u8> {
    let directory = sector == ROOT;
    let length = (33 + name.len()).next_multiple_of(2);
    let mut record = vec![0; length];
    record[0] = length as u8;
    record[2..10].copy_from_slice(&both(sector as u32));
    record[10..18].copy_from_slice(&both(size as u32));
    record[18..25].copy_from_slice(&[100, 1, 1, 0, 0, 0, 0]); // 1 January 2000
    record[25] = if directory { 2 } else { 0 };
    record[28..32].copy_from_slice(&both_16(1));
    record[32] = name.len() as u8;
    record[33..33 + name.len()].copy_from_slice(name);
    record
}

/// The table of directories, which are the root alone, in one byte order.
fn path_table(number: fn(u32) -> [u8; 4], parent: [u8; 2]) -> Vec<u8> {
    [&[1, 0][..], &number(ROOT as u32), &parent, &[0, 0]].concat()
}

fn volume_descriptor() -> Vec<u8> {
    let mut volume = vec![0; DATA];
    let mut place = |at: usize, data: &[u8]| {
        volume[at..at + data.len()].copy_from_slice(data);
    };
    place(0, b"\x01CD001\x01");
    place(8, &[b' '; 64]);
    place(8, b"PLAYSTATION");
    place(40, b"HEARTH");
    place(80, &both(SECTORS as u32));
    place(120, &both_16(1));
    place(124, &both_16(1));
    place(128, &both_16(DATA as u16));
    place(132, &both(10));
    place(140, &(PATH_TABLE_LITTLE as u32).to_le_bytes());
    place(148, &(PATH_TABLE_BIG as u32).to_be_bytes());
    place(156, &directory_record(b"\0", ROOT, DATA));
    place(190, &[b' '; 623]);
    place(813, &[b'0'; 16]);
    place(830, &[b'0'; 16]);
    place(881, &[1]);
    volume
}
