//! The notices that C, C++, GLSL and NASM sources carry in their comments: copyright
//! lines, licence texts and dedications to the public domain.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// The notices of `files`, which are relative to `root`, as one text that gives
/// each notice once, under the files that carry it.
pub fn collect(root: &Path, files: &[PathBuf]) -> Result<String> {
    let mut carriers: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in files {
        let path = root.join(file);
        let source =
            fs::read(&path).with_context(|| format!("failed to read {}", path.display()))?;
        let source = String::from_utf8_lossy(&source).replace("\r\n", "\n");
        let comments = if file.extension().is_some_and(|extension| extension == "asm") {
            nasm_comments(&source)
        } else {
            comments(&source)
        };
        let notices: Vec<_> = comments.into_iter().filter(is_notice).collect();
        if !notices.is_empty() {
            carriers
                .entry(notices.join("\n\n"))
                .or_default()
                .push(file.display().to_string());
        }
    }
    let mut sections: Vec<_> = carriers
        .into_iter()
        .map(|(notice, files)| format!("{}\n\n{notice}\n", files.join("\n")))
        .collect();
    sections.sort();
    Ok(sections.join(&format!("\n{}\n\n", "-".repeat(80))))
}

/// Whether a comment speaks of copyright or of a licence. One that only mentions
/// a licensed product may pass too: a line too many does no harm.
fn is_notice(comment: &&str) -> bool {
    let words = comment
        .split(|character: char| character.is_whitespace() || character == '*' || character == '/')
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        // Of games and of their publishers.
        .replace("unlicensed", "")
        .replace("licensee", "");
    [
        "copyright",
        "(c) 1",
        "(c) 2",
        "©",
        "licens",
        "licenc",
        "gpl",
        "public domain",
        "permission is hereby granted",
        "redistribution and use",
        "implied warranty",
    ]
    .iter()
    .any(|phrase| words.contains(phrase))
}

/// The comments of a source, `//` lines that follow each other as one.
fn comments(source: &str) -> Vec<&str> {
    let mut comments: Vec<&str> = Vec::new();
    // Where the last comment starts and ends, if it is made of `//` lines.
    let mut lines: Option<(usize, usize)> = None;
    let mut at = 0;
    while let Some(next) = source[at..].find(['/', '"', '\'']) {
        at += next;
        let rest = &source[at..];
        if rest.starts_with("/*") {
            let end = rest.find("*/").map_or(rest.len(), |end| end + 2);
            comments.push(&rest[..end]);
            lines = None;
            at += end;
        } else if rest.starts_with("//") {
            let end = at + rest.find('\n').unwrap_or(rest.len());
            let start = match lines {
                Some((start, last)) if is_line_break(&source[last..at]) => {
                    comments.pop();
                    start
                }
                _ => at,
            };
            comments.push(&source[start..end]);
            lines = Some((start, end));
            at = end;
        } else if rest.starts_with('/') || is_digit_separator(source, at) {
            at += 1;
        } else {
            at += literal(rest);
        }
    }
    comments
}

/// The comments of a source for NASM that have lines of their own, those that follow each
/// other as one.
fn nasm_comments(source: &str) -> Vec<&str> {
    let mut comments = Vec::new();
    // Where the comment that is being read starts.
    let mut start = None;
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        if line.trim_start().starts_with(';') {
            start.get_or_insert(at);
        } else if let Some(start) = start.take() {
            comments.push(source[start..at].trim());
        }
        at += line.len();
    }
    comments.extend(start.map(|start| source[start..].trim()));
    comments
}

/// Whether the character at `at` separates digits, as in `1'000`, rather than
/// starts a character literal, as in `u8'0'`.
fn is_digit_separator(source: &str, at: usize) -> bool {
    source[at..].starts_with('\'') && {
        let before = &source[..at];
        let token = before.trim_end_matches(|part: char| part.is_alphanumeric() || part == '\'');
        before[token.len()..].starts_with(|first: char| first.is_ascii_digit())
    }
}

/// Whether `between` only goes to the next line.
fn is_line_break(between: &str) -> bool {
    between.trim().is_empty() && between.matches('\n').count() == 1
}

/// The length of the string or character literal that `source` starts with. An
/// unclosed one, such as an apostrophe in an `#error` line, ends with its line.
fn literal(source: &str) -> usize {
    let quote = source.as_bytes()[0];
    let mut escaped = false;
    for (index, byte) in source.bytes().enumerate().skip(1) {
        if escaped {
            escaped = false;
        } else if byte == b'\\' {
            escaped = true;
        } else if byte == b'\n' {
            return index;
        } else if byte == quote {
            return index + 1;
        }
    }
    source.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_are_found_outside_of_literals() {
        let source = "/* a */ int x = 4 / 2; // b\n// c\n\n  // d\nchar *s = \"// no \\\" /* no\"; \
                      char q = '\"'; /* e\n f */";
        assert_eq!(
            comments(source),
            ["/* a */", "// b\n// c", "// d", "/* e\n f */"]
        );
    }

    #[test]
    fn comments_for_nasm_are_whole_lines() {
        let source = ";* a\n;* b\n\nmov eax, ';' ; c\n  ; d";
        assert_eq!(nasm_comments(source), [";* a\n;* b", "; d"]);
    }

    #[test]
    fn an_unclosed_comment_or_literal_does_not_hide_the_rest() {
        assert_eq!(comments("#error don't\n// a"), ["// a"]);
        assert_eq!(comments("// a\n/* b"), ["// a", "/* b"]);
        assert_eq!(comments("int x = 0xf'000'0; /* a */"), ["/* a */"]);
        assert_eq!(comments("int x = u8'\"'; /* a */"), ["/* a */"]);
    }

    #[test]
    fn a_notice_is_told_from_a_comment_on_the_code() {
        for notice in [
            "// Copyright (C) 2004 Someone",
            "/* Licensed under the MIT terms. */",
            "// zlib license",
            "// unecm.c by Someone (c) 2002, GPL licensed",
            "// Permission is hereby granted, free of charge,",
            "/* dedicated to the public\n * domain */",
            "/* 2016-05-16 : Igor Pavlov : Public domain */",
            "/* See the \"unlicense\" statement at the end. */",
        ] {
            assert!(is_notice(&notice), "{notice}");
        }
        for comment in ["// some unlicensed games do this", "// the licensee code"] {
            assert!(!is_notice(&comment), "{comment}");
        }
    }

    #[test]
    fn a_notice_shared_by_files_is_given_once() -> Result<()> {
        let root = tempfile::tempdir()?;
        let write = |name: &str, text: &str| fs::write(root.path().join(name), text);
        write("a.c", "// Copyright A\r\n// MIT\r\nint a;")?;
        write("b.c", "// Copyright A\n// MIT\nint b;")?;
        write("c.c", "int c; // nothing to say")?;
        write("d.h", "/* Copyright D */")?;
        let files = ["a.c", "b.c", "c.c", "d.h"].map(PathBuf::from);
        let text = collect(root.path(), &files)?;
        let rule = "-".repeat(80);
        assert_eq!(
            text,
            format!("a.c\nb.c\n\n// Copyright A\n// MIT\n\n{rule}\n\nd.h\n\n/* Copyright D */\n")
        );
        Ok(())
    }
}
