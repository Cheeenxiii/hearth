//! Reader for the Journal Export Format, the stream systemd-journald forwards to a socket.
//!
//! Entries are separated by an empty line. A text field is `NAME=value\n`; a binary
//! field is `NAME\n`, the value size as a little-endian `u64`, the value and `\n`.
//! See <https://systemd.io/JOURNAL_EXPORT_FORMATS/>.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Read};

/// The fields of one journal entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    fields: BTreeMap<String, Vec<u8>>,
}

impl Entry {
    /// The value of the field `name`.
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.fields.get(name).map(Vec::as_slice)
    }

    /// The value of the field `name`, if it is valid UTF-8.
    pub fn text(&self, name: &str) -> Option<&str> {
        std::str::from_utf8(self.get(name)?).ok()
    }
}

/// An entry together with its serialized form, ready to be appended to an export file.
pub struct Record {
    pub entry: Entry,
    pub raw: Vec<u8>,
}

/// Reads entries from a Journal Export Format stream.
pub struct ExportReader<R> {
    reader: R,
}

impl<R: BufRead> ExportReader<R> {
    pub fn new(reader: R) -> Self {
        Self { reader }
    }

    /// Reads the next entry; `None` when the stream ends between two entries.
    ///
    /// A stream that ends inside an entry fails with [`io::ErrorKind::UnexpectedEof`].
    pub fn read_entry(&mut self) -> io::Result<Option<Record>> {
        let mut raw = Vec::new();
        let mut fields = BTreeMap::new();
        loop {
            let start = raw.len();
            if self.reader.read_until(b'\n', &mut raw)? == 0 {
                return if raw.is_empty() {
                    Ok(None)
                } else {
                    Err(truncated())
                };
            }
            let Some(line) = raw[start..].strip_suffix(b"\n") else {
                return Err(truncated());
            };
            if line.is_empty() {
                if fields.is_empty() {
                    // A separator without a preceding entry carries nothing.
                    raw.clear();
                    continue;
                }
                return Ok(Some(Record {
                    entry: Entry { fields },
                    raw,
                }));
            }
            let (name, value) = match line.iter().position(|&byte| byte == b'=') {
                Some(equals) => (field_name(&line[..equals])?, line[equals + 1..].to_vec()),
                None => {
                    let name = field_name(line)?;
                    (name, self.read_binary_value(&mut raw)?)
                }
            };
            fields.insert(name, value);
        }
    }

    /// Reads the size, value and trailing newline of a binary field, appending them to `raw`.
    fn read_binary_value(&mut self, raw: &mut Vec<u8>) -> io::Result<Vec<u8>> {
        let mut size = [0; 8];
        self.reader.read_exact(&mut size)?;
        raw.extend_from_slice(&size);
        let size = u64::from_le_bytes(size);

        let start = raw.len();
        let read = (&mut self.reader).take(size).read_to_end(raw)?;
        if u64::try_from(read).ok() != Some(size) {
            return Err(truncated());
        }
        let value = raw[start..].to_vec();

        let mut newline = [0];
        self.reader.read_exact(&mut newline)?;
        if newline != *b"\n" {
            return Err(invalid("binary field value is not followed by a newline"));
        }
        raw.push(b'\n');
        Ok(value)
    }
}

fn field_name(bytes: &[u8]) -> io::Result<String> {
    if bytes.is_empty() {
        return Err(invalid("empty field name"));
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| invalid("field name is not valid UTF-8"))
}

fn truncated() -> io::Error {
    io::Error::new(
        io::ErrorKind::UnexpectedEof,
        "journal export stream ends inside an entry",
    )
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("invalid journal export stream: {reason}"),
    )
}

/// Builds journal entries for tests.
#[cfg(test)]
pub(crate) fn entry(fields: &[(&str, &str)]) -> Entry {
    Entry {
        fields: fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.as_bytes().to_vec()))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_all(stream: &[u8]) -> io::Result<Vec<Record>> {
        let mut reader = ExportReader::new(stream);
        let mut records = Vec::new();
        while let Some(record) = reader.read_entry()? {
            records.push(record);
        }
        Ok(records)
    }

    fn binary_field(name: &str, value: &[u8]) -> Vec<u8> {
        let size = u64::try_from(value.len()).unwrap_or_default();
        [name.as_bytes(), b"\n", &size.to_le_bytes(), value, b"\n"].concat()
    }

    #[test]
    fn reads_text_fields() -> io::Result<()> {
        let stream = b"__CURSOR=s=1\nMESSAGE=hello world\nPRIORITY=6\nEMPTY=\nURL=a=b\n\n";
        let records = read_all(stream)?;
        let [record] = records.as_slice() else {
            panic!("expected one entry, got {}", records.len());
        };
        assert_eq!(record.entry.text("MESSAGE"), Some("hello world"));
        assert_eq!(record.entry.text("PRIORITY"), Some("6"));
        assert_eq!(record.entry.text("EMPTY"), Some(""));
        assert_eq!(record.entry.text("URL"), Some("a=b"));
        assert_eq!(record.entry.get("MISSING"), None);
        assert_eq!(record.raw, stream);
        Ok(())
    }

    #[test]
    fn reads_binary_fields() -> io::Result<()> {
        let stream = [
            b"SYSLOG_IDENTIFIER=app\n".as_slice(),
            &binary_field("MESSAGE", b"two\nlines"),
            &binary_field("DATA", &[0xff, 0x00, b'\n']),
            b"\n",
        ]
        .concat();
        let records = read_all(&stream)?;
        let [record] = records.as_slice() else {
            panic!("expected one entry, got {}", records.len());
        };
        assert_eq!(record.entry.text("SYSLOG_IDENTIFIER"), Some("app"));
        assert_eq!(record.entry.text("MESSAGE"), Some("two\nlines"));
        assert_eq!(
            record.entry.get("DATA"),
            Some([0xff, 0x00, b'\n'].as_slice())
        );
        assert_eq!(record.entry.text("DATA"), None);
        assert_eq!(record.raw, stream);
        Ok(())
    }

    #[test]
    fn reads_consecutive_entries() -> io::Result<()> {
        let first = b"MESSAGE=one\n\n".as_slice();
        let second = [b"A=1\n".as_slice(), &binary_field("MESSAGE", b"two"), b"\n"].concat();
        let records = read_all(&[first, b"\n", &second].concat())?;
        let messages: Vec<_> = records
            .iter()
            .map(|record| record.entry.text("MESSAGE"))
            .collect();
        assert_eq!(messages, [Some("one"), Some("two")]);
        assert_eq!(records[0].raw, first);
        assert_eq!(records[1].raw, second);
        Ok(())
    }

    #[test]
    fn empty_stream_has_no_entries() -> io::Result<()> {
        assert!(read_all(b"")?.is_empty());
        Ok(())
    }

    #[test]
    fn rejects_truncated_entries() {
        let binary = binary_field("MESSAGE", b"abcdef");
        let truncated: [&[u8]; 6] = [
            b"MESSAGE=one\n",
            b"MESSAGE=on",
            b"MESSAGE\n\x06\x00",
            &binary[..binary.len() - 3],
            &binary[..binary.len() - 1],
            &binary,
        ];
        for stream in truncated {
            let error = read_all(stream).err().map(|err| err.kind());
            assert_eq!(error, Some(io::ErrorKind::UnexpectedEof), "{stream:?}");
        }
    }

    #[test]
    fn rejects_malformed_fields() {
        for stream in [
            b"=value\n\n".as_slice(),
            b"MESSAGE\n\x01\x00\x00\x00\x00\x00\x00\x00ab\n",
        ] {
            let error = read_all(stream).err().map(|err| err.kind());
            assert_eq!(error, Some(io::ErrorKind::InvalidData), "{stream:?}");
        }
    }
}
