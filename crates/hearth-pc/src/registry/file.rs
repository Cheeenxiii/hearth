//! The files in which Wine keeps a registry: `server/registry.c` in its source.
//!
//! Names and values are kept as Wine writes them, escapes included. Those of
//! the same key or value are always written the same.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::iter::successors;
use std::path::Path;

use anyhow::{Context as _, ensure};

/// The first line of the format this module knows.
const VERSION: &str = "WINE REGISTRY Version 2";

/// The bytes of a file at most: a game can write what it wants there. The whole
/// registry of an environment takes a few millions.
const LIMIT: u64 = 1 << 28;

/// Between the names of a key's path.
const SEPARATOR: &str = r"\\";

/// The keys of one file, by their paths in lowercase: Windows takes no notice
/// of their case.
#[derive(Debug, PartialEq, Eq)]
pub struct Registry {
    /// What comes before the first key.
    header: String,
    keys: BTreeMap<String, Key>,
}

/// A key that has values or no key below it. The others are only in the paths
/// of those below them.
#[derive(Debug, Default, PartialEq, Eq)]
struct Key {
    /// Its line, in brackets, and those about the key itself.
    heading: String,
    /// By their names in lowercase.
    values: BTreeMap<String, Value>,
}

#[derive(Debug, PartialEq, Eq)]
struct Value {
    /// In quotes, or `@`.
    name: String,
    /// What follows the equals sign, on one line or several.
    data: String,
}

/// Reads a file of text of this module's or of Wine's.
pub fn read_text(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    let mut file = File::open(path)?.take(LIMIT + 1);
    if file.read_to_string(&mut text)? as u64 > LIMIT {
        return Err(ErrorKind::FileTooLarge.into());
    }
    Ok(text)
}

impl Registry {
    /// Reads a file, or returns `None` if there is none.
    pub fn read(path: &Path) -> anyhow::Result<Option<Registry>> {
        let text = match read_text(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            text => text.with_context(|| format!("cannot read {}", path.display()))?,
        };
        Registry::parse(&text)
            .map(Some)
            .with_context(|| format!("{} is not as Wine writes it", path.display()))
    }

    fn parse(text: &str) -> anyhow::Result<Registry> {
        let mut lines = text.lines().peekable();
        ensure!(lines.peek() == Some(&VERSION), "unknown version");
        let mut header = String::new();
        while let Some(line) = lines.next_if(|line| !line.starts_with('[')) {
            header.push_str(line);
            header.push('\n');
        }
        header.truncate(header.trim_end().len());
        header.push('\n');
        let mut keys = BTreeMap::new();
        while let Some(line) = lines.next() {
            let path = key_path(line).with_context(|| format!("not a key: {line}"))?;
            let mut key = Key {
                heading: format!("{line}\n"),
                values: BTreeMap::new(),
            };
            while let Some(line) = lines.next_if(|line| !line.starts_with('[')) {
                if line.is_empty() {
                    continue;
                }
                if line.starts_with('#') {
                    key.heading.push_str(line);
                    key.heading.push('\n');
                    continue;
                }
                let (name, start) =
                    split_value(line).with_context(|| format!("not a value: {line}"))?;
                let mut data = start.to_owned();
                while data.ends_with('\\') {
                    data.push('\n');
                    data.push_str(lines.next().context("the end of a value is missing")?);
                }
                let name = name.to_owned();
                key.values.insert(name.to_lowercase(), Value { name, data });
            }
            keys.insert(path.to_lowercase(), key);
        }
        Ok(Registry { header, keys })
    }

    /// The file, as Wine reads it.
    fn text(&self) -> String {
        let mut text = self.header.clone();
        for key in self.keys.values() {
            text.push('\n');
            text.push_str(&key.heading);
            for value in key.values.values() {
                text.extend([&value.name, "=", &value.data, "\n"]);
            }
        }
        text
    }

    /// Puts the registry in the place of the file `path`, whole or not at all,
    /// by way of `part`, a file of the same file system.
    pub fn write(&self, path: &Path, part: &Path) -> anyhow::Result<()> {
        write_whole(&self.text(), path, part)
    }

    /// The paths of all the keys, as they are written.
    pub fn keys(&self) -> BTreeSet<&str> {
        self.keys
            .values()
            .filter_map(|key| key_path(&key.heading))
            .flat_map(|path| successors(Some(path), |path| parent(path)))
            .collect()
    }

    /// The values of the key `path`, by name.
    pub fn values(&self, path: &str) -> impl Iterator<Item = (&str, &str)> {
        let key = self.keys.get(&path.to_lowercase());
        key.into_iter()
            .flat_map(|key| key.values.values())
            .map(|value| (value.name.as_str(), value.data.as_str()))
    }

    pub fn value(&self, path: &str, name: &str) -> Option<&str> {
        let key = self.keys.get(&path.to_lowercase())?;
        Some(&key.values.get(&name.to_lowercase())?.data)
    }

    pub fn has_key(&self, path: &str) -> bool {
        self.keys.contains_key(&path.to_lowercase()) || self.has_keys_below(path)
    }

    fn has_keys_below(&self, path: &str) -> bool {
        let start = format!("{}{SEPARATOR}", path.to_lowercase());
        let next = self.keys.range(start.clone()..).next();
        next.is_some_and(|(path, _)| path.starts_with(&start))
    }

    /// Gives a value of the key `path` its data, or removes it.
    pub fn set_value(&mut self, path: &str, name: &str, data: Option<&str>) {
        if let Some(data) = data {
            let value = Value {
                name: name.to_owned(),
                data: data.to_owned(),
            };
            self.key(path).values.insert(name.to_lowercase(), value);
        } else if let Some(key) = self.keys.get_mut(&path.to_lowercase()) {
            key.values.remove(&name.to_lowercase());
        }
    }

    /// Creates the key `path`, unless it is there.
    pub fn create_key(&mut self, path: &str) {
        if !self.has_key(path) {
            self.key(path);
        }
    }

    /// Removes the key `path`, unless something is in it.
    pub fn remove_empty_key(&mut self, path: &str) {
        let lower = path.to_lowercase();
        let is_empty = |key: &Key| key.values.is_empty();
        if self.has_keys_below(path) || !self.keys.get(&lower).is_some_and(is_empty) {
            return;
        }
        self.keys.remove(&lower);
        // It may have been known by this one alone.
        if let Some(parent) = parent(path) {
            self.create_key(parent);
        }
    }

    fn key(&mut self, path: &str) -> &mut Key {
        self.keys.entry(path.to_lowercase()).or_insert_with(|| Key {
            heading: format!("[{path}]\n"),
            values: BTreeMap::new(),
        })
    }
}

/// Writes `text` to the file `path`, whole or not at all, by way of `part`, a
/// file of the same file system.
pub fn write_whole(text: &str, path: &Path, part: &Path) -> anyhow::Result<()> {
    let write = || {
        let mut file = File::create(part)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(part, path)?;
        path.parent()
            .map_or(Ok(()), |parent| File::open(parent)?.sync_all())
    };
    write().with_context(|| format!("cannot write {}", path.display()))
}

/// The path in the line of a key, `[path] time`.
fn key_path(line: &str) -> Option<&str> {
    let path = line.strip_prefix('[')?;
    Some(&path[..end_of_text(path, ']')?])
}

/// The name of a value and what follows its equals sign.
fn split_value(line: &str) -> Option<(&str, &str)> {
    let end = match line.strip_prefix('"') {
        Some(name) => end_of_text(name, '"')? + 2,
        None => line.starts_with('@').then_some(1)?,
    };
    let (name, data) = line.split_at(end);
    Some((name, data.strip_prefix('=')?))
}

/// Where the first `end` is that no backslash escapes.
fn end_of_text(text: &str, end: char) -> Option<usize> {
    let mut is_escaped = false;
    text.char_indices().find_map(|(at, c)| {
        let found = c == end && !is_escaped;
        is_escaped = c == '\\' && !is_escaped;
        found.then_some(at)
    })
}

/// The path of the key that holds the key `path`.
fn parent(path: &str) -> Option<&str> {
    let mut rest = path;
    let mut last = None;
    while let Some(at) = rest.find('\\') {
        let escape = &rest[at..];
        if escape.starts_with(SEPARATOR) {
            last = Some(path.len() - escape.len());
        }
        // What a backslash escapes is one character, or starts with one.
        let mut after = escape.chars();
        after.by_ref().take(2).for_each(drop);
        rest = after.as_str();
    }
    last.map(|at| &path[..at])
}

/// The text in a value, or `None` if it holds something else.
pub fn text_of(data: &str) -> Option<String> {
    let start = data.find('"')?;
    if !["", "str(2):"].contains(&&data[..start]) {
        return None;
    }
    let text = data[start + 1..].strip_suffix('"')?;
    let mut units: Vec<u16> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let escaped = if c == '\\' { chars.next()? } else { c };
        let (radix, digits, mut unit) = match escaped {
            'x' if c == '\\' => (16, 4, 0),
            '0'..='7' if c == '\\' => (8, 2, escaped.to_digit(8)?),
            'n' if c == '\\' => (8, 0, '\n'.into()),
            _ => {
                units.extend_from_slice(escaped.encode_utf16(&mut [0; 2]));
                continue;
            }
        };
        for _ in 0..digits {
            let Some(digit) = chars.peek().and_then(|c| c.to_digit(radix)) else {
                break;
            };
            chars.next();
            unit = unit * radix + digit;
        }
        units.push(u16::try_from(unit).ok()?);
    }
    String::from_utf16(&units).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = anyhow::Result<()>;

    const WRITTEN: &str = r#"WINE REGISTRY Version 2
;; All keys relative to REGISTRY\\User\\S-1-5-21-0-0-0-1000

#arch=win64

[Control Panel\\Desktop] 1797544394
#time=1dc7551a2b3c4d5
"LogPixels"=dword:00000060

[Software\\A \[b\]\\\xe9t\xe9] 1797544394
#time=1dc7551a2b3c4d6
#class="Class"
"bytes"=hex:00,01,02,\
  03
"Say \"hi\"=1"=str(2):"%HOME%"
@="C:\\Games\\\"Quest\""

[Software\\Empty] 1797544394
#time=1dc7551a2b3c4d7
"#;

    #[test]
    fn a_file_of_wine_is_written_back_as_it_was() -> TestResult {
        let registry = Registry::parse(WRITTEN)?;
        assert_eq!(registry.text(), WRITTEN);
        let below = r"software\\a \[B\]\\\xe9t\xe9";
        assert_eq!(
            registry.value(below, "\"BYTES\""),
            Some("hex:00,01,02,\\\n  03")
        );
        assert!(registry.has_key("Software") && !registry.has_key("Soft"));
        Ok(())
    }

    #[test]
    fn what_wine_does_not_write_is_refused() {
        for text in [
            "",
            "WINE REGISTRY Version 3\n",
            "REGEDIT4\n\n[Software]\n",
            "WINE REGISTRY Version 2\n\n[Software\n",
            "WINE REGISTRY Version 2\n\n[Software]\nvalue\n",
            "WINE REGISTRY Version 2\n\n[Software]\n\"a\"=hex:00,\\\n",
        ] {
            assert!(Registry::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_parent_of_a_key_ends_at_its_last_separator() {
        assert_eq!(parent(r"Software\\A"), Some("Software"));
        assert_eq!(parent(r"Software\\A\\\xe9"), Some(r"Software\\A"));
        assert_eq!(parent(r"A \[b\]"), None);
    }

    #[test]
    fn a_key_goes_only_once_it_is_empty_and_leaves_the_one_above() -> TestResult {
        let mut registry = Registry::parse(WRITTEN)?;
        registry.remove_empty_key(r"Control Panel\\Desktop");
        assert!(registry.has_key(r"Control Panel\\Desktop"));
        registry.set_value(r"control panel\\desktop", "\"logpixels\"", None);
        registry.remove_empty_key("Control Panel");
        assert!(registry.has_key(r"Control Panel\\Desktop"));
        registry.remove_empty_key(r"control panel\\desktop");
        assert!(!registry.has_key(r"Control Panel\\Desktop"));
        assert!(registry.has_key("Control Panel"));
        Ok(())
    }

    #[test]
    fn text_is_read_without_its_escapes() {
        for (data, text) in [
            (r#""C:\\Games\\\"Quest\"""#, Some(r#"C:\Games\"Quest""#)),
            (r#""\xe9t\x00e9 \n""#, Some("été \n")),
            (r#"str(2):"%HOME%""#, Some("%HOME%")),
            ("dword:00000001", None),
            (r#"str(7):"a\0""#, None),
        ] {
            assert_eq!(text_of(data).as_deref(), text, "{data}");
        }
    }
}
