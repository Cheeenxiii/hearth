//! What the installers of a game changed in the registry, brought to the
//! registries of the players who have one already
//! ([ADR 0055](../../../../docs/adr/0055-updates-and-add-ons-of-imported-games.md#the-registry)).

mod file;
mod programs;

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;

use anyhow::Context as _;
use hearth_program::layers::Saves;
use serde::{Deserialize, Serialize};

use file::{Registry, read_text, write_whole};
pub use programs::Programs;

/// The list of changes, in what the installers of a game wrote and, for the
/// list that a player's registry is settled with, in the player's directory.
const LIST: &str = "registry.toml";

/// In the player's directory, the list that their registry is being settled
/// with.
const NEXT_LIST: &str = "registry.next.toml";

/// In the player's directory, a file being written.
const PART: &str = "registry.part";

/// The layer of the player's directory that holds their registry.
const ENVIRONMENT: &str = "environment";

/// The keys of the machine that installers write to. The others describe the
/// machine itself.
const MACHINE_KEYS: &str = "Software";

/// A file of the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Part {
    User,
    Machine,
}

impl Part {
    const ALL: [Part; 2] = [Part::User, Part::Machine];

    fn file(self) -> &'static str {
        match self {
            Part::User => "user.reg",
            Part::Machine => "system.reg",
        }
    }

    fn holds(self, key: &str) -> bool {
        let below = key
            .get(..MACHINE_KEYS.len())
            .filter(|start| start.eq_ignore_ascii_case(MACHINE_KEYS));
        let is_software =
            below.is_some() && matches!(key.as_bytes().get(MACHINE_KEYS.len()), None | Some(b'\\'));
        self == Part::User || is_software
    }
}

/// The registry of an environment.
#[derive(Debug)]
pub struct Snapshot {
    user: Registry,
    machine: Registry,
}

impl Snapshot {
    /// Reads the registry of the environment whose prefix is `prefix`, in which
    /// no program runs.
    pub fn read(prefix: &Path) -> anyhow::Result<Snapshot> {
        let read = |part: Part| {
            let path = prefix.join(part.file());
            Registry::read(&path)?.with_context(|| format!("{} is missing", path.display()))
        };
        Ok(Snapshot {
            user: read(Part::User)?,
            machine: read(Part::Machine)?,
        })
    }

    fn part(&self, part: Part) -> &Registry {
        match part {
            Part::User => &self.user,
            Part::Machine => &self.machine,
        }
    }
}

/// A value of the registry, or a key when it has no name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    part: Part,
    /// Both in lowercase.
    key: String,
    name: Option<String>,
}

/// What installers did to a value, or to a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Change {
    part: Part,
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    /// Its data before any installer. Empty for a key that was there.
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<String>,
    /// Its data now.
    #[serde(skip_serializing_if = "Option::is_none")]
    now: Option<String>,
}

/// Every change that the installers of a game made.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes(BTreeMap<Place, Change>);

#[derive(Serialize, Deserialize)]
struct List {
    #[serde(default)]
    changes: Vec<Change>,
}

impl Change {
    fn place(&self) -> Place {
        Place {
            part: self.part,
            key: self.key.to_lowercase(),
            name: self.name.as_ref().map(|name| name.to_lowercase()),
        }
    }
}

impl Changes {
    /// Those that made the game's files in `directory`: none for a game without
    /// an installer.
    pub fn of_game(directory: &Path) -> anyhow::Result<Changes> {
        Changes::read(&directory.join(LIST)).map(Option::unwrap_or_default)
    }

    fn read(path: &Path) -> anyhow::Result<Option<Changes>> {
        let text = match read_text(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            text => text.with_context(|| format!("cannot read {}", path.display()))?,
        };
        let list: List =
            toml::from_str(&text).with_context(|| format!("cannot read {}", path.display()))?;
        let changes = list.changes.into_iter();
        Ok(Some(Changes(
            changes.map(|change| (change.place(), change)).collect(),
        )))
    }

    fn write(&self, path: &Path, part: &Path) -> anyhow::Result<()> {
        let changes = self.0.values().cloned().collect();
        write_whole(&toml::to_string(&List { changes })?, path, part)
    }

    /// Writes them with the game's files, in `directory`.
    pub fn write_with_game(&self, directory: &Path) -> anyhow::Result<()> {
        self.write(&directory.join(LIST), &directory.join(PART))
    }

    /// Adds what an installer changed, between `before` and `after`.
    pub fn add(&mut self, before: &Snapshot, after: &Snapshot) {
        for part in Part::ALL {
            for change in differences(part, before.part(part), after.part(part)) {
                match self.0.entry(change.place()) {
                    Entry::Vacant(place) => {
                        place.insert(change);
                    }
                    Entry::Occupied(mut known) if known.get().before != change.now => {
                        known.get_mut().now = change.now;
                    }
                    Entry::Occupied(known) => {
                        known.remove();
                    }
                }
            }
        }
    }

    /// Makes of the registry in `prefix`, settled with these changes, one
    /// settled with `next`. What the player changed stays. The same again
    /// changes nothing.
    fn settle(&self, next: &Changes, prefix: &Path, written: &Path) -> anyhow::Result<()> {
        for part in Part::ALL {
            let path = prefix.join(part.file());
            // A player without one starts from the game's.
            let Some(mut registry) = Registry::read(&path)? else {
                continue;
            };
            if self.settle_part(next, part, &mut registry) {
                registry.write(&path, written)?;
            }
        }
        Ok(())
    }

    /// Whether `registry` changed.
    fn settle_part(&self, next: &Changes, part: Part, registry: &mut Registry) -> bool {
        let mut removed = Vec::new();
        let mut changed = false;
        let gone = self.0.keys().filter(|place| !next.0.contains_key(place));
        for place in next.0.keys().chain(gone).filter(|place| place.part == part) {
            let (old, new) = (self.0.get(place), next.0.get(place));
            let Some(change) = new.or(old) else {
                continue;
            };
            let old = old.map_or(&change.before, |old| &old.now);
            let new = new.map_or(&change.before, |new| &new.now);
            let key = &change.key;
            let current = match &change.name {
                Some(name) => registry.value(key, name),
                None => registry.has_key(key).then_some(""),
            };
            if old == new || current != old.as_deref() {
                continue;
            }
            changed = true;
            match (&change.name, new) {
                (Some(name), new) => registry.set_value(key, name, new.as_deref()),
                (None, Some(_)) => registry.create_key(key),
                (None, None) => removed.push(key),
            }
        }
        // Once their values are gone, the longest first: those below the others.
        removed.sort_by_key(|key| std::cmp::Reverse(key.len()));
        for key in removed {
            registry.remove_empty_key(key);
        }
        changed
    }
}

/// How `after` differs from `before`.
fn differences<'a>(
    part: Part,
    before: &'a Registry,
    after: &'a Registry,
) -> impl Iterator<Item = Change> {
    let mut places = BTreeMap::new();
    for registry in [before, after] {
        for key in registry.keys().into_iter().filter(|key| part.holds(key)) {
            let values = registry.values(key).map(|(name, _)| Some(name));
            for name in values.chain([None]) {
                let place = (key.to_lowercase(), name.map(str::to_lowercase));
                places.entry(place).or_insert((key, name));
            }
        }
    }
    places.into_values().filter_map(move |(key, name)| {
        let state = |registry: &Registry| match name {
            Some(name) => registry.value(key, name).map(str::to_owned),
            None => registry.has_key(key).then(String::new),
        };
        let (before, now) = (state(before), state(after));
        (before != now).then(|| Change {
            part,
            key: key.to_owned(),
            name: name.map(str::to_owned),
            before,
            now,
        })
    })
}

/// Brings the player's registry to what the installers of the game made of it
/// since they last played. Cut short, it is finished by the next start, before
/// anything else.
pub fn settle_player(saves: &Saves, game: &Changes) -> anyhow::Result<()> {
    let file = |name| saves.path().join(name);
    let (list, next_list, part) = (file(LIST), file(NEXT_LIST), file(PART));
    let prefix = file(ENVIRONMENT);
    let replace_list = || {
        fs::rename(&next_list, &list)
            .and_then(|()| File::open(saves.path())?.sync_all())
            .with_context(|| format!("cannot write {}", list.display()))
    };
    let mut settled = Changes::read(&list)?.unwrap_or_default();
    if let Some(next) = Changes::read(&next_list)? {
        settled.settle(&next, &prefix, &part)?;
        replace_list()?;
        settled = next;
    }
    if settled != *game {
        game.write(&next_list, &part)?;
        settled.settle(game, &prefix, &part)?;
        replace_list()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "WINE REGISTRY Version 2\n";

    fn snapshot(user: &str, machine: &str) -> anyhow::Result<Snapshot> {
        let dir = tempfile::tempdir()?;
        for (name, text) in [("user.reg", user), ("system.reg", machine)] {
            fs::write(dir.path().join(name), format!("{HEADER}\n{text}"))?;
        }
        Snapshot::read(dir.path())
    }

    fn changes(steps: &[&str]) -> anyhow::Result<Changes> {
        let mut changes = Changes::default();
        for step in steps.windows(2) {
            changes.add(&snapshot(step[0], "")?, &snapshot(step[1], "")?);
        }
        Ok(changes)
    }

    const FIRST: &str = r#"[Software\\Quest]
"Version"="1"
"Voice"="low"
"#;
    const PATCHED: &str = r#"[Software\\Quest]
"Version"="2"

[Software\\Quest\\Extra]
"On"="yes"
"#;
    const EXTENDED: &str = r#"[Software\\Quest]
"Version"="3"
"Voice"="low"

[Software\\Quest\\Extra]
"On"="yes"

[Software\\Quest\\Island]
"#;

    #[test]
    fn a_registry_settled_with_a_list_is_that_of_the_game() -> anyhow::Result<()> {
        let states = [
            (FIRST, changes(&[FIRST])?),
            (PATCHED, changes(&[FIRST, PATCHED])?),
            (EXTENDED, changes(&[FIRST, PATCHED, EXTENDED])?),
        ];
        for (from, old) in &states {
            for (to, new) in &states {
                let mut user = snapshot(from, "")?.user;
                old.settle_part(new, Part::User, &mut user);
                assert_eq!(
                    differences(Part::User, &user, &snapshot(to, "")?.user).count(),
                    0,
                    "{from} to {to}"
                );
                // Cut short, it is done again.
                assert!(!old.settle_part(new, Part::User, &mut user));
            }
        }
        Ok(())
    }

    #[test]
    fn a_game_imported_again_at_another_version_settles_who_played_either() -> anyhow::Result<()> {
        let again = changes(&["", PATCHED])?;
        let settled = [
            (FIRST, changes(&["", FIRST])?),
            (PATCHED, changes(&["", FIRST, PATCHED])?),
        ];
        for (played, old) in settled {
            let mut user = snapshot(played, "")?.user;
            old.settle_part(&again, Part::User, &mut user);
            let left = differences(Part::User, &user, &snapshot(PATCHED, "")?.user).count();
            assert_eq!(left, 0, "{played}");
        }
        Ok(())
    }

    #[test]
    fn what_the_player_chose_stays() -> anyhow::Result<()> {
        let mut user = snapshot(
            r#"[Software\\Quest]
"Version"="mine"
"Voice"="low"

[Software\\Quest\\Extra]
"Own"="1"
"#,
            "",
        )?
        .user;
        let patched = changes(&[FIRST, PATCHED])?;
        Changes::default().settle_part(&patched, Part::User, &mut user);
        let key = r"Software\\Quest";
        assert_eq!(user.value(key, "\"Version\""), Some("\"mine\""));
        assert_eq!(user.value(key, "\"Voice\""), None);
        patched.settle_part(&Changes::default(), Part::User, &mut user);
        assert_eq!(user.value(key, "\"Voice\""), Some("\"low\""));
        let extra = r"Software\\Quest\\Extra";
        assert_eq!(user.value(extra, "\"On\""), None);
        assert_eq!(user.value(extra, "\"Own\""), Some("\"1\""));
        Ok(())
    }

    #[test]
    fn a_change_undone_by_a_later_installer_is_none() -> anyhow::Result<()> {
        assert_eq!(changes(&[FIRST, PATCHED, FIRST])?, Changes::default());
        Ok(())
    }

    #[test]
    fn of_the_machine_only_what_programs_write_is_a_change() -> anyhow::Result<()> {
        let mut changes = Changes::default();
        let after = snapshot(
            "",
            "[Software\\\\Quest]\n\"a\"=\"1\"\n\n[System\\\\Quest]\n\n[SoftwareB]\n",
        )?;
        changes.add(&snapshot("", "")?, &after);
        let keys: Vec<_> = changes.0.keys().map(|place| place.key.as_str()).collect();
        assert_eq!(keys, ["software", r"software\\quest", r"software\\quest"]);
        Ok(())
    }

    #[test]
    fn a_list_is_read_as_it_was_written() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let written = changes(&[FIRST, "[Software\\\\Quest]\n\"Bytes\"=hex:00,\\\n  01\n"])?;
        written.write_with_game(dir.path())?;
        assert_eq!(Changes::of_game(dir.path())?, written);
        Ok(())
    }

    #[test]
    fn a_settling_cut_short_is_finished_with_its_own_list_first() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let saves = Saves::open(dir.path(), &[ENVIRONMENT])?;
        let user = dir.path().join(ENVIRONMENT).join("user.reg");
        fs::create_dir(dir.path().join(ENVIRONMENT))?;
        // The registry was replaced, and not yet the list.
        fs::write(&user, format!("{HEADER}\n{PATCHED}"))?;
        let patched = changes(&[FIRST, PATCHED])?;
        patched.write(&dir.path().join(NEXT_LIST), &dir.path().join(PART))?;
        // The player goes back before the game starts again.
        settle_player(&saves, &Changes::default())?;
        let user = Registry::read(&user)?.context("no registry")?;
        assert_eq!(
            differences(Part::User, &user, &snapshot(FIRST, "")?.user).count(),
            0
        );
        assert!(!dir.path().join(NEXT_LIST).exists());
        assert_eq!(
            Changes::read(&dir.path().join(LIST))?,
            Some(Changes::default())
        );
        Ok(())
    }
}
