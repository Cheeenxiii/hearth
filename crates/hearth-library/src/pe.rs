//! The manifest and the product that a Windows program names among its resources, in the
//! [PE format](https://learn.microsoft.com/windows/win32/debug/pe-format).

use std::io::{self, Read, Seek, SeekFrom};
use std::iter;

use crate::title;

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
const VERSION: u32 = 16;
const MANIFEST: u32 = 24;

/// The optional header of a 32-bit program, and what its number is otherwise.
const PE32: u16 = 0x10b;
const PE32_PLUS: u16 = 0x20b;

/// Most of a resource that is read. Those wanted take one or two kilobytes.
const RESOURCE_LIMIT: u32 = 1 << 16;

/// The manifest of the program in `file`; `None` for a program without one, or a file that is
/// no program.
pub(crate) fn manifest(file: &mut (impl Read + Seek)) -> io::Result<Option<String>> {
    let manifest = resource(file, MANIFEST)?;
    Ok(manifest.map(|manifest| String::from_utf8_lossy(&manifest).into_owned()))
}

/// What a program says it is, or belongs to.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Product {
    pub name: Option<String>,
    pub version: Option<String>,
}

/// The product of the program in `file`.
pub(crate) fn product(file: &mut (impl Read + Seek)) -> io::Result<Product> {
    let version = resource(file, VERSION)?.unwrap_or_default();
    // The texts of the first language.
    let texts = Block::first(&version)
        .and_then(|root| root.children().find(|block| block.key == "StringFileInfo"))
        .and_then(|languages| languages.children().next());
    let text = |key: &str| {
        let text = texts.as_ref()?.children().find(|block| block.key == key)?;
        let text = title::sanitize(&text_of(text.value));
        (!text.is_empty()).then_some(text)
    };
    Ok(Product {
        name: text("ProductName"),
        version: text("ProductVersion"),
    })
}

/// The first resource of a kind: that of the first name, in its first language.
fn resource(file: &mut (impl Read + Seek), kind: u32) -> io::Result<Option<Vec<u8>>> {
    let resource = Program::open(file)
        .and_then(|program| program.map_or(Ok(None), |program| program.resource(kind)));
    match resource {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        resource => resource,
    }
}

/// A part of the resource that names the product, which holds others.
struct Block<'a> {
    key: String,
    value: &'a [u8],
    children: &'a [u8],
}

impl<'a> Block<'a> {
    /// The length of the block, that of its value and whether it is a text, before its key.
    const HEADER: usize = 6;

    fn first(bytes: &'a [u8]) -> Option<Self> {
        Self::split(bytes).map(|(block, _)| block)
    }

    /// The first block of `bytes`, and what follows it.
    fn split(bytes: &'a [u8]) -> Option<(Self, &'a [u8])> {
        let number = |at| Some(usize::from(u16::from_le_bytes(*bytes[at..].first_chunk()?)));
        bytes.get(..Self::HEADER)?;
        let (length, value_length, is_text) = (number(0)?, number(2)?, number(4)? == 1);
        let block = bytes.get(..length)?;
        let name = block.get(Self::HEADER..)?;
        let key_length = 2 * name.as_chunks::<2>().0.iter().position(|c| *c == [0; 2])?;
        let value_start = (Self::HEADER + key_length + 2).next_multiple_of(4);
        let value_length = value_length * if is_text { 2 } else { 1 };
        let value_end = (value_start + value_length).min(length);
        let after = |at: usize, bytes: &'a [u8]| bytes.get(at.next_multiple_of(4)..);
        Some((
            Self {
                key: text_of(&name[..key_length]),
                value: block.get(value_start..value_end).unwrap_or_default(),
                children: after(value_end, block).unwrap_or_default(),
            },
            after(length, bytes).unwrap_or_default(),
        ))
    }

    fn children(&self) -> impl Iterator<Item = Block<'a>> + use<'a> {
        let mut left = self.children;
        iter::from_fn(move || {
            let (block, next) = Block::split(left)?;
            left = next;
            Some(block)
        })
    }
}

/// The text in `bytes`, up to its end mark.
fn text_of(bytes: &[u8]) -> String {
    let units = bytes
        .as_chunks()
        .0
        .iter()
        .map(|unit| u16::from_le_bytes(*unit));
    char::decode_utf16(units.take_while(|unit| *unit != 0))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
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

    fn resource(mut self, kind: u32) -> io::Result<Option<Vec<u8>>> {
        let Some(names) = self.entry(0, |id| id == kind)? else {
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
        let mut resource = Vec::new();
        self.file
            .by_ref()
            .take(size.min(RESOURCE_LIMIT).into())
            .read_to_end(&mut resource)?;
        Ok(Some(resource))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A block of the resource, with a text or with other blocks.
    fn block(key: &str, text: &str, children: &[Vec<u8>]) -> Vec<u8> {
        let wide = |text: &str| -> Vec<u8> {
            let units = text.encode_utf16().chain([0]);
            units.flat_map(u16::to_le_bytes).collect()
        };
        let pad = |bytes: &mut Vec<u8>| bytes.resize(bytes.len().next_multiple_of(4), 0);
        let mut bytes = vec![0; Block::HEADER];
        bytes.extend(wide(key));
        pad(&mut bytes);
        if !text.is_empty() {
            bytes[2] = u8::try_from(text.encode_utf16().count() + 1).unwrap_or(0);
            bytes.extend(wide(text));
        }
        for child in children {
            pad(&mut bytes);
            bytes.extend(child);
        }
        bytes[4] = 1;
        let length = u16::try_from(bytes.len()).unwrap_or(0).to_le_bytes();
        bytes[..2].copy_from_slice(&length);
        bytes
    }

    #[test]
    fn the_texts_of_a_product_are_found_among_the_others() {
        let texts = [
            block("CompanyName", "Us", &[]),
            block("ProductName", "Été ", &[]),
            block("ProductVersion", "1.2", &[]),
        ];
        let language = block("040904b0", "", &texts);
        let info = block("StringFileInfo", "", &[language]);
        let bytes = block(
            "VS_VERSION_INFO",
            "",
            &[block("VarFileInfo", "", &[]), info],
        );
        let root = Block::first(&bytes);
        let found = root.map(|root| {
            let info = root.children().nth(1);
            let language = info.and_then(|info| info.children().next());
            let texts = language
                .into_iter()
                .flat_map(|language| language.children());
            texts
                .map(|text| (text.key.clone(), text_of(text.value)))
                .collect::<Vec<_>>()
        });
        let expected = [
            ("CompanyName", "Us"),
            ("ProductName", "Été "),
            ("ProductVersion", "1.2"),
        ];
        assert_eq!(
            found,
            Some(
                expected
                    .map(|(key, text)| (key.into(), text.into()))
                    .to_vec()
            )
        );
    }

    #[test]
    fn a_damaged_block_ends_the_search() {
        assert!(Block::first(&[]).is_none());
        assert!(Block::first(&[200, 0, 0, 0, 1, 0, 65, 0]).is_none());
        // Its length would lead back to itself.
        let empty = [0; 16];
        assert!(Block::first(&empty).is_none());
    }
}
