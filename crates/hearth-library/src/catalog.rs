//! Titles of known games, from the catalog files of the image.
//!
//! The catalog of a system is `<dir>/<system id>.dat`, a clrmamepro DAT as published by
//! libretro-database (`metadat/no-intro`): one `game` block per release, each naming its
//! files with their SHA-1. A game file is identified by the SHA-1 of its whole content.
//! See [ADR 0018](../../../docs/adr/0018-game-library.md).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use hearth_games::SystemId;
use tracing::warn;

use crate::title;

pub(crate) type Sha1 = [u8; 20];

/// The catalogs of a directory, each read on first use.
pub(crate) struct Catalog {
    dir: PathBuf,
    systems: HashMap<SystemId, HashMap<Sha1, String>>,
}

impl Catalog {
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            systems: HashMap::new(),
        }
    }

    /// The title of the game file of `system` whose SHA-1 is `sha1`, cleaned for display.
    pub(crate) fn title(&mut self, system: SystemId, sha1: &Sha1) -> Option<String> {
        let dir = &self.dir;
        let names = self
            .systems
            .entry(system)
            .or_insert_with(|| load(&dir.join(format!("{system}.dat"))));
        names.get(sha1).map(|name| title::clean(name))
    }
}

/// Reads one catalog. A missing catalog is empty; an unreadable one is logged and empty.
fn load(path: &Path) -> HashMap<Sha1, String> {
    match fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => HashMap::new(),
        Err(error) => {
            warn!(path = %path.display(), %error, "cannot read a catalog");
            HashMap::new()
        }
    }
}

/// The game name of every file listed in a DAT, by SHA-1. Blocks other than `game`, and
/// files without a valid SHA-1, are skipped; a malformed DAT yields what was read before
/// the fault.
fn parse(text: &str) -> HashMap<Sha1, String> {
    let mut names = HashMap::new();
    let mut tokens = Tokens(text);
    while let Some(token) = tokens.next() {
        match token {
            Token::Word("game") => {
                if tokens.next() != Some(Token::Open) {
                    break;
                }
                let Some(game) = parse_game(&mut tokens) else {
                    break;
                };
                if game.name.is_empty() {
                    continue;
                }
                for sha1 in game.files {
                    names.insert(sha1, game.name.clone());
                }
            }
            Token::Open if !skip_block(&mut tokens) => break,
            _ => {}
        }
    }
    names
}

struct Game {
    name: String,
    files: Vec<Sha1>,
}

/// Reads a `game` block after its opening parenthesis, through its closing one.
fn parse_game(tokens: &mut Tokens<'_>) -> Option<Game> {
    let mut name = None;
    let mut files = Vec::new();
    loop {
        match tokens.next()? {
            Token::Close => break,
            Token::Word("name") => name = Some(tokens.next()?.text()?.to_owned()),
            Token::Word("rom") => {
                if tokens.next()? != Token::Open {
                    return None;
                }
                files.extend(parse_rom(tokens)?);
            }
            Token::Open if !skip_block(tokens) => return None,
            _ => {}
        }
    }
    Some(Game {
        name: name.unwrap_or_default(),
        files,
    })
}

/// Reads a `rom` block after its opening parenthesis and returns its SHA-1, if valid.
fn parse_rom(tokens: &mut Tokens<'_>) -> Option<Option<Sha1>> {
    let mut sha1 = None;
    loop {
        match tokens.next()? {
            Token::Close => return Some(sha1),
            Token::Word("sha1") => sha1 = parse_sha1(tokens.next()?.text()?),
            Token::Open => return None,
            _ => {}
        }
    }
}

/// Skips a block after its opening parenthesis. False when the text ends inside it.
fn skip_block(tokens: &mut Tokens<'_>) -> bool {
    let mut depth = 1usize;
    while depth > 0 {
        match tokens.next() {
            Some(Token::Open) => depth += 1,
            Some(Token::Close) => depth -= 1,
            Some(_) => {}
            None => return false,
        }
    }
    true
}

fn parse_sha1(hex: &str) -> Option<Sha1> {
    if hex.len() != 40 {
        return None;
    }
    let mut sha1 = [0; 20];
    for (byte, pair) in sha1.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
        let digit = |c: u8| (c as char).to_digit(16);
        *byte = u8::try_from(digit(pair[0])? << 4 | digit(pair[1])?).ok()?;
    }
    Some(sha1)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Token<'a> {
    Open,
    Close,
    Word(&'a str),
    Quoted(&'a str),
}

impl<'a> Token<'a> {
    /// The value of a word or a quoted string.
    fn text(self) -> Option<&'a str> {
        match self {
            Self::Word(text) | Self::Quoted(text) => Some(text),
            Self::Open | Self::Close => None,
        }
    }
}

/// Tokens of a clrmamepro DAT: parentheses, quoted strings (no escapes) and words
/// separated by white space.
struct Tokens<'a>(&'a str);

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        let text = self.0.trim_start();
        let mut chars = text.chars();
        let token = match chars.next()? {
            '(' => {
                self.0 = &text[1..];
                Token::Open
            }
            ')' => {
                self.0 = &text[1..];
                Token::Close
            }
            '"' => {
                let rest = &text[1..];
                let end = rest.find('"').unwrap_or(rest.len());
                self.0 = rest.get(end + 1..).unwrap_or("");
                Token::Quoted(&rest[..end])
            }
            _ => {
                let end = text
                    .find(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == '"')
                    .unwrap_or(text.len());
                self.0 = &text[end..];
                Token::Word(&text[..end])
            }
        };
        Some(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAT: &str = r#"clrmamepro (
	name "Nintendo - Super Nintendo Entertainment System"
	version "2026.11.14"
)

game (
	name "Legend of Zelda, The - A Link to the Past (USA)"
	region "USA"
	rom ( name "Legend of Zelda, The - A Link to the Past (USA).sfc" size 1048576 crc 777AAC2F sha1 6D4F8B7E4A8C1D2E3F405162738495A6B7C8D9E0 )
)
game (
	name "Two Files (Europe)"
	rom ( name "a.sfc" size 1 sha1 0000000000000000000000000000000000000001 )
	rom ( name "b.sfc" size 1 sha1 0000000000000000000000000000000000000002 )
)
game (
	name "Bad Hash"
	rom ( name "c.sfc" size 1 sha1 XYZ )
)
"#;

    fn sha1(hex: &str) -> Sha1 {
        parse_sha1(hex).unwrap_or_default()
    }

    #[test]
    fn parses_every_file_of_every_game() {
        let names = parse(DAT);
        assert_eq!(names.len(), 3);
        assert_eq!(
            names
                .get(&sha1("6d4f8b7e4a8c1d2e3f405162738495a6b7c8d9e0"))
                .map(String::as_str),
            Some("Legend of Zelda, The - A Link to the Past (USA)")
        );
        assert_eq!(
            names
                .get(&sha1("0000000000000000000000000000000000000002"))
                .map(String::as_str),
            Some("Two Files (Europe)")
        );
    }

    #[test]
    fn stops_at_a_fault_and_keeps_what_was_read() {
        let truncated = &DAT[..DAT.find("Bad Hash").unwrap_or(DAT.len()) + 4];
        assert_eq!(parse(truncated).len(), 3);
        assert!(parse("game ( name \"x\" rom ( sha1").is_empty());
        assert!(parse(")))(((").is_empty());
        assert!(parse("").is_empty());
    }

    #[test]
    fn survives_every_truncation() {
        for end in (0..DAT.len()).filter(|&end| DAT.is_char_boundary(end)) {
            let names = parse(&DAT[..end]);
            assert!(names.len() <= 3);
        }
    }

    #[test]
    fn title_reads_the_system_catalog_once_and_cleans_the_name() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("snes.dat"), DAT)?;
        let mut catalog = Catalog::new(dir.path());
        let zelda = sha1("6D4F8B7E4A8C1D2E3F405162738495A6B7C8D9E0");
        assert_eq!(
            catalog.title(SystemId::Snes, &zelda).as_deref(),
            Some("The Legend of Zelda - A Link to the Past")
        );
        fs::remove_file(dir.path().join("snes.dat"))?;
        assert!(catalog.title(SystemId::Snes, &zelda).is_some());
        assert_eq!(catalog.title(SystemId::Nes, &zelda), None);
        Ok(())
    }
}
