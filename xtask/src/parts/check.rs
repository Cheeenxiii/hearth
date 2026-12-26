//! `cargo xtask parts check`: no part is missing from `parts.toml`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use super::VERSION;
use super::list::{self, CI, List, one_line};

/// Where what a build fetches is pinned, in the pathspecs of Git. The patches of the
/// cores and libraries belong to their recipes, `multitaps.toml` names games by their
/// SHA-1, and `crates.toml` has the licences of crates, which a Cargo.lock lists.
const PINNING: [&str; 9] = [
    CI,
    "image",
    "tools",
    "cores",
    "libraries",
    ":!cores/*/patches/*",
    ":!libraries/*/patches/*",
    ":!cores/*/multitaps.toml",
    ":!*/licenses/crates.toml",
];

/// Reads every part, and looks for what none of them accounts for. Gives how many
/// there are.
pub fn run(root: &Path) -> Result<usize> {
    let list = List::read(root)?;
    let mut patched = BTreeSet::new();
    let mut digests: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    for entry in &list.parts {
        patched.extend(entry.patches.clone());
        for (file, texts) in &entry.digests {
            digests
                .entry(file.clone())
                .or_default()
                .extend(texts.clone());
        }
    }
    let parts = list.parts(root)?;
    let known: BTreeSet<_> = parts
        .iter()
        .flat_map(|part| [Some(&part.version), part.commit.as_ref()])
        .flatten()
        .map(String::as_str)
        .collect();

    let mut problems = Vec::new();
    for file in list::tracked(root, &PINNING)? {
        let path = root.join(&file);
        if file
            .extension()
            .is_some_and(|extension| extension == "patch")
        {
            if !file.parent().is_some_and(|parent| patched.contains(parent)) {
                problems.push(format!("{} is of no part", file.display()));
            }
            continue;
        }
        if path.is_symlink() {
            continue;
        }
        let content = fs::read(&path).with_context(|| path.display().to_string())?;
        let text = String::from_utf8_lossy(&content);
        let mut texts = digests.remove(&file).unwrap_or_default();
        for pin in pins(&text) {
            if known.contains(pin) {
                continue;
            }
            match texts
                .iter()
                .position(|text_of| surrounds(text_of, pin, &text))
            {
                Some(position) => {
                    texts.remove(position);
                }
                None => problems.push(format!("{} pins {pin}", file.display())),
            }
        }
        problems.extend(
            texts
                .iter()
                .map(|text| format!("{} has no {text:?}", file.display())),
        );
    }
    problems.extend(
        digests
            .keys()
            .map(|file| format!("{} is not looked at", file.display())),
    );
    ensure!(
        problems.is_empty(),
        "parts.toml does not account for everything:\n{}",
        problems.join("\n")
    );
    Ok(parts.len())
}

/// Whether `pattern` is in `text` with `pin` in the place of [`VERSION`].
fn surrounds(pattern: &str, pin: &str, text: &str) -> bool {
    pattern.contains(VERSION) && one_line(text).contains(&pattern.replace(VERSION, pin))
}

/// The commits, the SHA-256 and the SHA-512 that a text names, but for those of the actions of CI.
fn pins(text: &str) -> BTreeSet<&str> {
    text.lines()
        .filter(|line| list::used(line).is_none())
        .flat_map(|line| line.split(|character: char| !character.is_ascii_alphanumeric()))
        .filter(|word| {
            matches!(word.len(), 40 | 64 | 128)
                && word
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_or_a_digest_is_a_pin() {
        let commit = "0057852bfaa89a56745cba8c7296529d2fc39830";
        let digest = "0a".repeat(32);
        let text = format!(
            "commit={commit}\nimage@sha256:{digest}\n{commit}\n{}\na sentence",
            "0".repeat(41)
        );
        assert_eq!(pins(&text), BTreeSet::from([commit, &digest]));
        assert!(surrounds("sha256:{} 0057", &digest, &text));
        assert!(!surrounds("commit={}", &digest, &text));
        assert!(pins(&format!("- uses: actions/cache@{commit} # v4.3.0")).is_empty());
    }
}
