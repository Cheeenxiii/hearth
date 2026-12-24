//! The manifest that a Windows program holds among its resources, in the
//! [PE format](https://learn.microsoft.com/windows/win32/debug/pe-format).

use std::io::{self, Read, Seek, SeekFrom};

const HEADER_OFFSET: u64 = 0x3c;
/// The file header, its signature before it.
const FILE_HEADER: u64 = 24;
const SECTION_HEADER: u64 = 40;
/// The most sections that Windows loads.
const SECTION_LIMIT: u16 = 96;
const DIRECTORY_HEADER: u32 = 16;
const DIRECTORY_ENTRY: u32 = 8;
/// Set in the offset of an entry that leads to another directory.
const SUBDIRECTORY: u32 = 1 << 31;
const MANIFEST: u32 = 24;

/// The optional header of a 32-bit program, and what its number is otherwise.
const PE32: u16 = 0x10b;
const PE32_PLUS: u16 = 0x20b;

/// Most of a manifest that is read. Those of Windows programs take one or two kilobytes.
const MANIFEST_LIMIT: u32 = 1 << 16;

/// The manifest of the program in `file`; `None` for a program without one, or a file that is
/// no program.
pub(crate) fn manifest(file: &mut (impl Read + Seek)) -> io::Result<Option<String>> {
    match Program::open(file).and_then(|program| program.map_or(Ok(None), Program::manifest)) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        manifest => manifest,
    }
}

struct Program<'a, F> {
    file: &'a mut F,
    sections: Vec<Section>,
    /// Address of the resources.
    resources: u32,
}

/// A part of the file, and the address at which it is loaded.
struct Section {
    address: u32,
    size: u32,
    offset: u32,
}

impl<'a, F: Read + Seek> Program<'a, F> {
    fn open(file: &'a mut F) -> io::Result<Option<Self>> {
        if read_at::<2>(file, 0)? != *b"MZ" {
            return Ok(None);
        }
        let header = u64::from(u32::from_le_bytes(read_at(file, HEADER_OFFSET)?));
        if read_at::<4>(file, header)? != *b"PE\0\0" {
            return Ok(None);
        }
        let section_count = u16::from_le_bytes(read_at(file, header + 6)?);
        if section_count > SECTION_LIMIT {
            return Ok(None);
        }
        let optional_size = u16::from_le_bytes(read_at(file, header + 20)?);
        let optional = header + FILE_HEADER;
        let resources = match u16::from_le_bytes(read_at(file, optional)?) {
            PE32 => 112,
            PE32_PLUS => 128,
            _ => return Ok(None),
        };
        let resources = u32::from_le_bytes(read_at(file, optional + resources)?);
        let first = optional + u64::from(optional_size);
        let mut sections = Vec::new();
        for index in 0..u64::from(section_count) {
            let [_, _, _, address, size, offset] =
                words(&read_at::<24>(file, first + index * SECTION_HEADER)?);
            sections.push(Section {
                address,
                size,
                offset,
            });
        }
        Ok((resources != 0).then_some(Self {
            file,
            sections,
            resources,
        }))
    }

    /// The first manifest: that of the first name, in its first language.
    fn manifest(mut self) -> io::Result<Option<String>> {
        let Some(names) = self.entry(0, |id| id == MANIFEST)? else {
            return Ok(None);
        };
        let Some(languages) = self.entry(names, |_| true)? else {
            return Ok(None);
        };
        let Some(data) = self.entry(languages, |_| true)? else {
            return Ok(None);
        };
        let [address, size] = words(&self.read::<8>(self.resources.saturating_add(data))?);
        let start = self.offset(address)?;
        self.file.seek(SeekFrom::Start(start))?;
        let mut manifest = Vec::new();
        self.file
            .by_ref()
            .take(size.min(MANIFEST_LIMIT).into())
            .read_to_end(&mut manifest)?;
        Ok(Some(String::from_utf8_lossy(&manifest).into_owned()))
    }

    /// Where the first entry that `is_wanted` leads, in the directory at `directory`. All
    /// offsets are from the start of the resources.
    fn entry(
        &mut self,
        directory: u32,
        is_wanted: impl Fn(u32) -> bool,
    ) -> io::Result<Option<u32>> {
        let directory = self.resources.saturating_add(directory);
        let counts = self.read::<4>(directory.saturating_add(12))?;
        let count = u16::from_le_bytes([counts[0], counts[1]])
            .saturating_add(u16::from_le_bytes([counts[2], counts[3]]));
        for index in 0..u32::from(count) {
            let entry = directory.saturating_add(DIRECTORY_HEADER + index * DIRECTORY_ENTRY);
            let [id, offset] = words(&self.read::<8>(entry)?);
            if is_wanted(id) {
                return Ok(Some(offset & !SUBDIRECTORY));
            }
        }
        Ok(None)
    }

    fn read<const N: usize>(&mut self, address: u32) -> io::Result<[u8; N]> {
        let offset = self.offset(address)?;
        read_at(self.file, offset)
    }

    /// Where the file has what is loaded at `address`.
    fn offset(&self, address: u32) -> io::Result<u64> {
        self.sections
            .iter()
            .find_map(|section| {
                let below = address.checked_sub(section.address)?;
                (below < section.size).then(|| u64::from(section.offset) + u64::from(below))
            })
            .ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
    }
}

fn read_at<const N: usize>(file: &mut (impl Read + Seek), offset: u64) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// The little-endian numbers that `bytes` hold.
fn words<const N: usize>(bytes: &[u8]) -> [u32; N] {
    let (chunks, _) = bytes.as_chunks();
    std::array::from_fn(|index| {
        chunks
            .get(index)
            .map_or(0, |&chunk| u32::from_le_bytes(chunk))
    })
}
