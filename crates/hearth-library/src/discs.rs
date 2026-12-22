//! Games on discs: one disc, or a set of several
//! ([ADR 0031](../../../docs/adr/0031-games-of-several-files.md)).
//!
//! A disc is a `.cue` sheet with its tracks, or an image in one file, with the `.sbi` file
//! of the same name when there is one. A set is a `.m3u` that lists its discs, or discs of
//! one folder whose names differ only by "(Disc 1)", "(Disc 2)". Either way the import
//! writes the list the engine opens, so that it always reads the same plain one.

use std::collections::{HashMap, HashSet};

use crate::cue;
use crate::files::{self, At, Folder, Found, GameFile};
use crate::format::{self, Layout};
use crate::package::PackageError;

/// Largest list read, in bytes.
const LIST_LIMIT: u64 = 64 * 1024;

/// Most discs a set has.
const DISC_LIMIT: usize = 99;

/// The name on the console of the list of a set that came without one.
const LIST_NAME: &str = "game.m3u";

/// Discs of one folder that make one game.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Set {
    /// The name its discs share, lowercase, with their extension.
    pub name: String,
    /// The names of the discs, in order.
    pub discs: Vec<String>,
}

/// The files of a game that is one disc, whose image or sheet is at `path`: that one
/// first.
pub(crate) fn of_disc(path: &str, folder: &mut dyn Folder) -> Result<Vec<GameFile>, PackageError> {
    let mut files = match format::game_format(path).map(|format| format.layout) {
        Some(Layout::Cue) => cue::files(path, folder)?,
        Some(Layout::Image) => vec![GameFile {
            path: path.to_owned(),
            found: files::locate(folder, path)?,
            data: true,
        }],
        _ => return Err(PackageError::NotRecognised),
    };
    if let Some((name, _)) = path.rsplit_once('.') {
        // The engine looks for the lowercase extension.
        let path = format!("{name}.sbi");
        if let Some(found) = folder.find(&path)? {
            files.push(GameFile {
                path,
                found,
                data: false,
            });
        }
    }
    Ok(files)
}

/// The files of the set that the list `name` gives.
pub(crate) fn of_list(name: &str, folder: &mut dyn Folder) -> Result<Vec<GameFile>, PackageError> {
    let discs = listed(name, folder)?;
    if discs.is_empty() {
        return Err(PackageError::NotRecognised);
    }
    gather(name, &discs, folder).map_err(|(_, error)| error)
}

/// The files of a set that came without a list. An error comes with the name of the disc
/// at fault.
pub(crate) fn of_set(
    set: &Set,
    folder: &mut dyn Folder,
) -> Result<Vec<GameFile>, (String, PackageError)> {
    let files = gather(LIST_NAME, &set.discs, folder)?;
    files::check_paths(&files)
        .map_err(|error| (set.discs.first().cloned().unwrap_or_default(), error))?;
    Ok(files)
}

/// The list of `discs`, to be written as `list`, then the files of each, those they share
/// once.
fn gather(
    list: &str,
    discs: &[String],
    folder: &mut dyn Folder,
) -> Result<Vec<GameFile>, (String, PackageError)> {
    if discs.len() > DISC_LIMIT {
        return Err((list.to_owned(), PackageError::NotRecognised));
    }
    let text: String = discs.iter().map(|disc| format!("{disc}\n")).collect();
    let mut files = vec![GameFile {
        path: list.to_owned(),
        found: Found {
            size: text.len() as u64,
            at: At::Written(text),
            version: 0,
        },
        data: false,
    }];
    let mut paths = HashSet::new();
    for disc in discs {
        let of_disc = of_disc(disc, folder).map_err(|error| (disc.clone(), error))?;
        files.extend(
            of_disc
                .into_iter()
                .filter(|file| paths.insert(file.path.clone())),
        );
    }
    Ok(files)
}

/// Adds the discs that the list `name` gives to `claimed`: they are not games of their
/// own. False when it lists no disc, such as a list of music, which is no game either.
pub(crate) fn claim(name: &str, folder: &mut dyn Folder, claimed: &mut HashSet<At>) -> bool {
    // A list that cannot be read is refused with its reason once examined.
    let Ok(discs) = listed(name, folder) else {
        return true;
    };
    for disc in &discs {
        if let Ok(Some(found)) = folder.find(disc) {
            claimed.insert(found.at);
        }
    }
    !discs.is_empty()
}

/// The files that the list `name` gives, in its order; none unless a disc is among them.
fn listed(name: &str, folder: &mut dyn Folder) -> Result<Vec<String>, PackageError> {
    let list = files::locate(folder, name)?;
    if list.size > LIST_LIMIT {
        return Ok(Vec::new());
    }
    let text = folder.read(&list, LIST_LIMIT)?;
    let text = String::from_utf8_lossy(&text);
    let files: Vec<String> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect();
    let is_disc =
        |file: &String| format::game_format(file).is_some_and(|format| format.layout.is_disc());
    Ok(if files.iter().any(is_disc) {
        files
    } else {
        Vec::new()
    })
}

/// The games among the files `names`, whose folders are written with `/`: the index of
/// each, or that of the first disc of a set, with the set.
pub(crate) fn join(names: &[&str]) -> Vec<(usize, Option<Set>)> {
    let mut sets: HashMap<String, Vec<(u32, usize)>> = HashMap::new();
    for (index, name) in names.iter().enumerate() {
        if let Some((shared, number)) = numbered(name) {
            sets.entry(shared).or_default().push((number, index));
        }
    }
    let mut first = HashMap::new();
    let mut others = HashSet::new();
    for (name, mut discs) in sets {
        discs.sort_unstable();
        // Two discs of one number leave the order unknown.
        if discs.len() < 2 || discs.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            continue;
        }
        let set = Set {
            name,
            discs: discs
                .iter()
                .map(|&(_, index)| format::base_name(names[index]).to_owned())
                .collect(),
        };
        others.extend(discs[1..].iter().map(|&(_, index)| index));
        first.insert(discs[0].1, set);
    }
    (0..names.len())
        .filter(|index| !others.contains(index))
        .map(|index| (index, first.remove(&index)))
        .collect()
}

/// The name of a disc of a set, lowercase and without its "(Disc 1)", and its number.
fn numbered(name: &str) -> Option<(String, u32)> {
    let base = format::base_name(name);
    // Such a name would not be read back from the list.
    let listable = !base.starts_with(|c: char| c == '#' || c.is_whitespace());
    if !listable || !format::game_format(base)?.layout.is_disc() {
        return None;
    }
    let folder = &name[..name.len() - base.len()];
    let base = base.to_lowercase();
    let (before, rest) = base.rsplit_once("(disc ")?;
    let (number, after) = rest.split_once(')')?;
    if !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let shared = format!("{folder}{}{after}", before.trim_end());
    Some((shared, number.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(name: &str, discs: &[&str]) -> Set {
        Set {
            name: name.into(),
            discs: discs.iter().map(|&disc| disc.into()).collect(),
        }
    }

    #[test]
    fn numbered_discs_of_a_folder_are_one_game() {
        let names = [
            "a/Game (USA) (Disc 2).cue",
            "a/Other (Disc 1).chd",
            "a/game (usa) (disc 1).CUE",
            "b/Game (USA) (Disc 3).cue",
            "a/Game (USA) (Disc 10).cue",
            "a/Game (USA) (Disc 1).chd",
        ];
        let joined = set(
            "a/game (usa).cue",
            &[
                "game (usa) (disc 1).CUE",
                "Game (USA) (Disc 2).cue",
                "Game (USA) (Disc 10).cue",
            ],
        );
        assert_eq!(
            join(&names),
            [(1, None), (2, Some(joined)), (3, None), (5, None)]
        );
    }

    #[test]
    fn discs_that_cannot_be_ordered_stay_apart() {
        for names in [
            ["G (Disc 1).cue", "G (Disc 01).cue"],
            ["G (Disc A).cue", "G (Disc B).cue"],
            ["G (Disc +1).cue", "G (Disc 2).cue"],
            ["G (Disc 1).cue", "G (Disc 2) (Rev 1).cue"],
            ["#G (Disc 1).cue", "#G (Disc 2).cue"],
            ["G (Disc 1).sfc", "G (Disc 2).sfc"],
        ] {
            assert_eq!(join(&names), [(0, None), (1, None)], "{names:?}");
        }
    }
}
