//! The disc of the PSP test game: the program, as an ELF file, and the game's
//! description, in an ISO 9660 image, or in the files that hold one.

const SECTOR: usize = 2048;

/// The sectors of the image, from the one of its volume descriptor. The program
/// takes the last ones.
const VOLUME: u32 = 16;
const END: u32 = 17;
const ROOT: u32 = 18;
const GAME: u32 = 19;
const SYSTEM: u32 = 20;
const DESCRIPTION: u32 = 21;
const PROGRAM: u32 = 22;

/// A `.cso` file of the disc whose program is `program`.
pub fn cso(program: &[u8]) -> Vec<u8> {
    compress(&iso(program))
}

/// The image in blocks of a sector, each stored as it is.
fn compress(image: &[u8]) -> Vec<u8> {
    const HEADER: usize = 0x18;
    const NOT_COMPRESSED: u32 = 1 << 31;

    let blocks = image.len() / SECTOR;
    let mut file = b"CISO".to_vec();
    file.extend((HEADER as u32).to_le_bytes());
    file.extend((image.len() as u64).to_le_bytes());
    file.extend((SECTOR as u32).to_le_bytes());
    file.extend([1, 0, 0, 0]); // the version, and offsets in bytes
    let start = HEADER + 4 * (blocks + 1);
    for block in 0..=blocks {
        let offset = (start + block * SECTOR) as u32;
        file.extend((offset | NOT_COMPRESSED).to_le_bytes());
    }
    file.extend(image);
    file
}

/// A CHD file of version 5 of the image, a DVD whose hunks are not compressed.
pub fn chd(image: &[u8]) -> Vec<u8> {
    const HEADER: usize = 124;
    const HUNK: usize = 2 * SECTOR;

    let hunks = image.len().div_ceil(HUNK);
    let map = HEADER + 17;
    let mut file = b"MComprHD".to_vec();
    file.extend((HEADER as u32).to_be_bytes());
    file.extend(5u32.to_be_bytes());
    file.extend([0; 16]); // no compression
    file.extend((image.len() as u64).to_be_bytes());
    file.extend((map as u64).to_be_bytes());
    file.extend((HEADER as u64).to_be_bytes()); // the metadata
    file.extend((HUNK as u32).to_be_bytes());
    file.extend((SECTOR as u32).to_be_bytes());
    file.resize(HEADER, 0); // no digest and no parent
    file.extend(b"DVD ");
    file.extend(1u32.to_be_bytes()); // its size
    file.resize(map, 0); // the last metadata

    // Where each hunk is, in hunks from the start of the file.
    let first = (map + 4 * hunks).div_ceil(HUNK);
    for hunk in first..first + hunks {
        file.extend((hunk as u32).to_be_bytes());
    }
    file.resize(first * HUNK, 0);
    file.extend(image);
    file.resize((first + hunks) * HUNK, 0);
    file
}

/// The image of the disc whose program is `program`.
pub fn iso(program: &[u8]) -> Vec<u8> {
    let description = description();
    let sectors = PROGRAM + program.len().div_ceil(SECTOR) as u32;
    let mut image = vec![0; sectors as usize * SECTOR];
    let mut put = |sector: u32, bytes: &[u8]| {
        image[sector as usize * SECTOR..][..bytes.len()].copy_from_slice(bytes);
    };

    let mut volume = vec![0; SECTOR];
    volume[..7].copy_from_slice(b"\x01CD001\x01");
    volume[8..40].copy_from_slice(format!("{:32}", "PSP GAME").as_bytes());
    volume[80..88].copy_from_slice(&both_endian(sectors));
    volume[128..132].copy_from_slice(&[0, 8, 8, 0]); // the size of a sector
    let root = folder(b"\0", ROOT);
    volume[156..][..root.len()].copy_from_slice(&root);
    put(VOLUME, &volume);
    put(END, b"\xFFCD001\x01");

    put(ROOT, &listing(ROOT, ROOT, &[folder(b"PSP_GAME", GAME)]));
    let game = [
        file(b"PARAM.SFO", DESCRIPTION, description.len()),
        folder(b"SYSDIR", SYSTEM),
    ];
    put(GAME, &listing(GAME, ROOT, &game));
    let system = [file(b"EBOOT.BIN", PROGRAM, program.len())];
    put(SYSTEM, &listing(SYSTEM, GAME, &system));
    put(DESCRIPTION, &description);
    put(PROGRAM, program);
    image
}

/// The entries of the folder at `sector`: itself, its parent and `entries`.
fn listing(sector: u32, parent: u32, entries: &[Vec<u8>]) -> Vec<u8> {
    [
        folder(b"\0", sector),
        folder(b"\x01", parent),
        entries.concat(),
    ]
    .concat()
}

fn folder(name: &[u8], sector: u32) -> Vec<u8> {
    entry(name, sector, SECTOR, 2)
}

fn file(name: &[u8], sector: u32, size: usize) -> Vec<u8> {
    entry(name, sector, size, 0)
}

fn entry(name: &[u8], sector: u32, size: usize, flags: u8) -> Vec<u8> {
    let mut entry = vec![0; 33];
    entry[2..10].copy_from_slice(&both_endian(sector));
    entry[10..18].copy_from_slice(&both_endian(size as u32));
    entry[25] = flags;
    entry[28..32].copy_from_slice(&[1, 0, 0, 1]); // the first disc of its set
    entry[32] = name.len() as u8;
    entry.extend(name);
    entry.resize(entry.len().next_multiple_of(2), 0);
    entry[0] = entry.len() as u8;
    entry
}

fn both_endian(value: u32) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&value.to_le_bytes());
    bytes[4..].copy_from_slice(&value.to_be_bytes());
    bytes
}

/// `PARAM.SFO`: the kind of game, its serial number and its title.
fn description() -> Vec<u8> {
    const VALUES: [(&[u8], &[u8]); 3] = [
        (b"CATEGORY\0", b"UG\0\0"),
        (b"DISC_ID\0", b"HRTH00001\0\0\0"),
        (b"TITLE\0", b"Hearth\0\0"),
    ];
    const TEXT: u16 = 0x0204;

    let (mut table, mut keys, mut data) = (Vec::new(), Vec::new(), Vec::new());
    for (key, value) in VALUES {
        table.extend((keys.len() as u16).to_le_bytes());
        table.extend(TEXT.to_le_bytes());
        let size = (value.len() as u32).to_le_bytes();
        table.extend([size, size].concat());
        table.extend((data.len() as u32).to_le_bytes());
        keys.extend(key);
        data.extend(value);
    }
    keys.resize(keys.len().next_multiple_of(4), 0);
    let keys_at = 0x14 + table.len();
    let mut file = b"\0PSF\x01\x01\0\0".to_vec();
    for number in [keys_at, keys_at + keys.len(), VALUES.len()] {
        file.extend((number as u32).to_le_bytes());
    }
    file.extend([table, keys, data].concat());
    file
}
