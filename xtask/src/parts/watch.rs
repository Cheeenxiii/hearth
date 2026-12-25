//! `cargo xtask parts watch`: which parts have a newer version, and which patches
//! that version leaves without use. Nothing is updated.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};

use super::{Follow, Part, VERSION};

/// What the watch says of a part.
enum State {
    Current,
    Late(String),
    /// For this reason, no newer version is looked for.
    Unwatched(String),
}

/// The report on `parts`, in Markdown. A part that cannot be compared is in it too,
/// with the reason, unless none can: the network is then what fails.
pub fn report(parts: &[Part]) -> Result<String> {
    let (mut late, mut failed, mut unwatched, mut current) = (vec![], vec![], vec![], vec![]);
    for part in parts {
        match state(part) {
            Ok(State::Late(why)) => late.push(format!(
                "**{}**: {why}\n  - Shown to work by: {}",
                part.name, part.test
            )),
            Ok(State::Unwatched(why)) => unwatched.push(format!("{}: {why}", part.name)),
            Ok(State::Current) => current.push(part.name.clone()),
            Err(error) => failed.push(format!("{}: {error:#}", part.name)),
        }
    }
    ensure!(
        failed.is_empty() || !(late.is_empty() && current.is_empty()),
        "no part could be compared:\n{}",
        failed.join("\n")
    );
    let mut report = String::new();
    for (title, lines) in [
        ("A newer version exists", late),
        ("Could not be compared", failed),
        ("Not compared, on purpose", unwatched),
        ("Up to date", vec![current.join(", ")]),
    ] {
        if lines.iter().any(|line| !line.is_empty()) {
            let _ = writeln!(report, "## {title}\n");
            for line in lines {
                let _ = writeln!(report, "- {line}");
            }
            report.push('\n');
        }
    }
    Ok(report)
}

fn state(part: &Part) -> Result<State> {
    let source = || part.source.as_deref().context("no source");
    let (newest, commit, pinned) = match &part.follow {
        Follow::Nothing(why) => return Ok(State::Unwatched(why.clone())),
        Follow::Days(limit) => {
            return Ok(if age(&part.version)? > *limit {
                State::Late(format!(
                    "the one of {} is more than {limit} days old",
                    part.version
                ))
            } else {
                State::Current
            });
        }
        Follow::Branch(branch) => {
            let refs = remote_refs(source()?, &format!("refs/heads/{branch}"))?;
            let commit = refs.lines().next().and_then(|line| line.split_once('\t'));
            let (commit, _) = commit.with_context(|| format!("no branch {branch}"))?;
            // Its last commit is left out: the report changes only when a part's state does.
            (
                format!("newer commits of {branch}"),
                commit.to_owned(),
                part.version.clone(),
            )
        }
        Follow::Releases(tag) => {
            let releases = releases(&remote_refs(source()?, "refs/tags/*")?, tag);
            let newest = releases
                .last()
                .with_context(|| format!("no tag like {tag:?}"))?;
            let pinned = releases
                .iter()
                .rfind(|release| Some(&release.commit) == part.commit.as_ref())
                .map_or(&part.version, |release| &release.version);
            (
                newest.version.clone(),
                newest.commit.clone(),
                pinned.clone(),
            )
        }
    };
    // A tag can be moved, so the commit decides where there is one.
    if part
        .commit
        .as_ref()
        .map_or(pinned == newest, |pinned| *pinned == commit)
    {
        return Ok(State::Current);
    }
    let mut why = if pinned == newest {
        format!("{newest}, whose commit is not the pinned one")
    } else {
        format!("{newest}, pinned at {pinned}")
    };
    match try_patches(source()?, &commit, &part.patches) {
        Ok(fates) => {
            for (patch, fate) in fates {
                let _ = write!(why, "\n  - `{}` {fate}", patch.display());
            }
        }
        Err(error) => {
            let _ = write!(why, "\n  - Its patches could not be tried: {error:#}");
        }
    }
    Ok(State::Late(why))
}

/// The lines of `git ls-remote`: a commit, a tab and a reference.
fn remote_refs(source: &str, pattern: &str) -> Result<String> {
    text(git(Path::new("."), &["ls-remote", source, pattern])?)
}

/// A tag of a source.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Release {
    numbers: Vec<u64>,
    /// An annotated tag is an object of its own, and its commit follows it.
    is_commit: bool,
    version: String,
    commit: String,
}

/// The tags like `pattern`, from the lowest numbers to the highest.
fn releases(refs: &str, pattern: &str) -> Vec<Release> {
    let (before, after) = pattern.split_once(VERSION).unwrap_or((pattern, ""));
    let mut releases: Vec<_> = refs
        .lines()
        .filter_map(|line| {
            let (commit, tag) = line.split_once("\trefs/tags/")?;
            let (tag, is_commit) = match tag.strip_suffix("^{}") {
                Some(tag) => (tag, true),
                None => (tag, false),
            };
            let version = tag.strip_prefix(before)?.strip_suffix(after)?;
            Some(Release {
                numbers: numbers(version)?,
                is_commit,
                version: version.to_owned(),
                commit: commit.to_owned(),
            })
        })
        .collect();
    releases.sort();
    releases
}

/// The numbers of a version, or nothing for one with words, such as a release candidate.
fn numbers(version: &str) -> Option<Vec<u64>> {
    version
        .split(['.', '-'])
        .map(|number| number.parse().ok())
        .collect()
}

/// What happens to `patches`, applied in order to `commit` of `source`: those that
/// no longer apply, and those whose change is there already. A patch made on top of
/// one of the first is among them too.
fn try_patches(
    source: &str,
    commit: &str,
    patches: &[PathBuf],
) -> Result<Vec<(PathBuf, &'static str)>> {
    if patches.is_empty() {
        return Ok(Vec::new());
    }
    // An index is enough to apply a patch: Git then fetches only the files it changes.
    let directory = tempfile::tempdir()?;
    let git = |args: &[&str]| git(directory.path(), args);
    text(git(&["init", "--quiet"])?)?;
    text(git(&["remote", "add", "origin", source])?)?;
    text(git(&[
        "fetch",
        "--quiet",
        "--depth=1",
        "--filter=blob:none",
        "origin",
        commit,
    ])?)?;
    text(git(&["read-tree", "FETCH_HEAD"])?)?;
    let submodules: Vec<_> = text(git(&["ls-files", "--stage"])?)?
        .lines()
        .filter(|line| line.starts_with("160000 "))
        .filter_map(|line| Some(line.split_once('\t')?.1.to_owned()))
        .collect();

    // Git ends with 1 for a patch that does not apply, and with another code for the rest.
    let applies = |args: &[&str]| -> Result<bool> {
        let output = git(args)?;
        if output.status.code() == Some(1) {
            return Ok(false);
        }
        text(output).map(|_| true)
    };

    let mut fates = Vec::new();
    for patch in patches {
        let name = PathBuf::from(patch.file_name().context("a patch has no name")?);
        let path = patch.to_str().context("a patch's path is not UTF-8")?;
        let touched = text(git(&["apply", "--numstat", path])?)?;
        let fate = if touched
            .lines()
            .filter_map(|line| line.rsplit('\t').next())
            .any(|file| {
                submodules
                    .iter()
                    .any(|module| Path::new(file).starts_with(module))
            }) {
            "changes a submodule, and was not tried"
        } else if applies(&["apply", "--cached", path])? {
            continue;
        } else if applies(&["apply", "--cached", "--check", "--reverse", path])? {
            "is there already"
        } else {
            "no longer applies"
        };
        fates.push((name, fate));
    }
    Ok(fates)
}

/// The days since a date written `2026-12-20` or `2026/12/20`.
fn age(date: &str) -> Result<u64> {
    let seconds = Command::new("date")
        .args(["--utc", "--date", date, "+%s"])
        .output()
        .map_err(|error| crate::spawn_error("date", error))?;
    let date = Duration::from_secs(text(seconds)?.trim().parse()?);
    let age = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .saturating_sub(date);
    Ok(age.as_secs() / (24 * 60 * 60))
}

fn git(directory: &Path, args: &[&str]) -> Result<Output> {
    Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .map_err(|error| crate::spawn_error("git", error))
}

/// What a command printed, if it succeeded.
fn text(output: Output) -> Result<String> {
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8(output.stdout)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_release_has_the_highest_numbers() {
        let refs = "\
aa\trefs/tags/v1.9.0
bb\trefs/tags/v1.10.0
cc\trefs/tags/v1.10.0^{}
dd\trefs/tags/v2.0-rc1
ee\trefs/tags/w3.0";
        let newest = |pattern| {
            let newest = releases(refs, pattern).pop()?;
            Some((newest.version, newest.commit))
        };
        assert_eq!(newest("v{}"), Some(("1.10.0".into(), "cc".into())));
        assert_eq!(newest("w{}"), Some(("3.0".into(), "ee".into())));
        assert_eq!(newest("{}"), None);
    }

    #[test]
    fn patches_are_tried_in_order() -> Result<()> {
        let source = tempfile::tempdir()?;
        let git = |args: &[&str]| git(source.path(), args).and_then(text);
        git(&["init", "--quiet"])?;
        git(&["config", "uploadpack.allowFilter", "true"])?;
        std::fs::write(source.path().join("file"), "one\ntwo\n")?;
        git(&["add", "file"])?;
        let name = ["-c", "user.name=a", "-c", "user.email=a@example.org"];
        git(&[&name[..], &["commit", "--quiet", "--message=a"]].concat())?;
        let commit = git(&["rev-parse", "HEAD"])?;

        let patches = tempfile::tempdir()?;
        let write = |name: &str, from: &str, to: &str| -> Result<PathBuf> {
            let path = patches.path().join(name);
            let text = format!("--- a/file\n+++ b/file\n@@ -1,2 +1,2 @@\n one\n-{from}\n+{to}\n");
            std::fs::write(&path, text)?;
            Ok(path)
        };
        let patches = [
            write("1", "two", "three")?,
            write("2", "three", "four")?,
            write("3", "two", "four")?,
            write("4", "five", "six")?,
        ];
        let url = format!("file://{}", source.path().display());
        assert_eq!(
            try_patches(&url, commit.trim(), &patches)?,
            [
                ("3".into(), "is there already"),
                ("4".into(), "no longer applies")
            ]
        );
        Ok(())
    }

    #[test]
    fn an_age_is_in_days() -> Result<()> {
        assert_eq!(age("2026/12/20")?, age("2026-12-20")?);
        assert_eq!(age("2026-12-20")? + 1, age("2026-12-19")?);
        assert!(age("yesterday's").is_err());
        Ok(())
    }
}
