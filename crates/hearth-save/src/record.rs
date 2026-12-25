//! The record of a save: its revision, and what is known of how it was made.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use hearth_id::GameId;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::contents::Digest;
use crate::hexadecimal::{hexadecimal, random};
use crate::revision::{Relation, Revision, RevisionId};

/// The file of a save directory that holds the [`LocalRecord`] of the save.
pub const RECORD_FILE: &str = ".revision";

/// The new record, before it takes the place of the other.
pub(crate) const NEW_RECORD_FILE: &str = ".revision.new";

/// Longest record read, in bytes: room for more than a hundred thousand ancestors.
const RECORD_LIMIT: u64 = 4 << 20;

hexadecimal! {
    /// The random number of one run of a game, from its start to its end.
    SessionId, 16
}

impl SessionId {
    pub fn generate() -> io::Result<Self> {
        Ok(Self::from_bytes(random()?))
    }
}

/// Where and when a save was made, for the player to tell it from another. Nothing here
/// says which of two is the newer.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Made {
    /// The run of the game that wrote it.
    pub session: SessionId,
    /// The console, as its home identifies it.
    pub console: String,
    pub console_name: String,
    /// What the clock on the wall of the console showed, in seconds since 1970-01-01 00:00
    /// there.
    pub written: i64,
    /// How long the player had played the game, in seconds.
    pub play_time: u64,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

impl Made {
    /// The day the clock of the console showed, counted from 1970-01-01.
    pub fn day(&self) -> i64 {
        self.written.div_euclid(86_400)
    }
}

/// What travels with a save. A field that this version does not know is kept and passed on.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Record {
    #[serde(flatten)]
    pub revision: Revision,
    /// The digest of the content; `None` once the player deleted the save everywhere.
    pub content: Option<Digest>,
    /// The name of the format its engine wrote; `None` for the first one of its system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    pub made: Made,
    /// The revisions that the player put aside for this one or one it comes from, by a choice
    /// or a return. They stay named: the choice itself may never reach another device.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub replaced: BTreeSet<RevisionId>,
    /// The saves of other games that were put in place in the same step: without them, this
    /// one is half of a change.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub together: BTreeMap<GameId, RevisionId>,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

impl Record {
    /// The record of a save that comes from no other.
    pub fn first(content: Digest, format: Option<String>, made: Made) -> io::Result<Self> {
        Self::new([], Some(content), format, made)
    }

    /// The record of a save that the game went on to write from this one. What this version
    /// does not know of the save stays said of it.
    pub fn next(&self, content: Digest, format: Option<String>, made: Made) -> io::Result<Self> {
        Ok(Self {
            replaced: self.replaced.clone(),
            unknown: self.unknown.clone(),
            ..Self::new([self], Some(content), format, made)?
        })
    }

    /// The record of this save once the player has chosen it over `others`: the saves that
    /// moved forward beside it, or the current ones when it is an earlier one.
    pub fn chosen_over(&self, others: &[&Self], made: Made) -> io::Result<Self> {
        let parents = others.iter().copied().chain([self]);
        Ok(Self {
            replaced: others.iter().map(|other| other.revision.id).collect(),
            unknown: self.unknown.clone(),
            ..Self::new(parents, self.content, self.format.clone(), made)?
        })
    }

    /// The record that tells every device that the player deleted `current`.
    pub fn deleted(current: &[&Self], made: Made) -> io::Result<Self> {
        Ok(Self {
            replaced: current.iter().map(|save| save.revision.id).collect(),
            ..Self::new(current.iter().copied(), None, None, made)?
        })
    }

    fn new<'a>(
        parents: impl IntoIterator<Item = &'a Self>,
        content: Option<Digest>,
        format: Option<String>,
        made: Made,
    ) -> io::Result<Self> {
        Ok(Self {
            revision: Revision::from_all(parents.into_iter().map(|parent| &parent.revision))?,
            content,
            format,
            made,
            replaced: BTreeSet::new(),
            together: BTreeMap::new(),
            unknown: Map::new(),
        })
    }

    /// What this save is to `other`. The content is compared first: two saves with the same
    /// one are the same save, whatever their revisions.
    pub fn relation(&self, other: &Self) -> Relation {
        if self.content == other.content {
            return Relation::Same;
        }
        match self.revision.relation(&other.revision) {
            // One id for two contents: a record was put beside a save it does not describe.
            Relation::Same => Relation::Apart,
            // Playing on tells more than deleting: the player is not asked to choose nothing.
            Relation::Apart if other.content.is_none() => Relation::Newer,
            Relation::Apart if self.content.is_none() => Relation::Older,
            relation => relation,
        }
    }

    /// Whether the player put `other` aside for this save.
    pub fn puts_aside(&self, other: &Self) -> bool {
        self.replaced
            .iter()
            .any(|name| other.revision.is_named(name))
    }

    /// The record that two saves with the same content both end with.
    #[must_use]
    pub fn joined(&self, other: &Self) -> Self {
        let revision = self.revision.joined(&other.revision);
        let (kept, left) = if self.revision.leads(&other.revision, &revision) {
            (self, other)
        } else {
            (other, self)
        };
        let mut joined = Self {
            revision,
            replaced: &kept.replaced | &left.replaced,
            ..left.clone()
        };
        joined.format.clone_from(&kept.format);
        joined.made.clone_from(&kept.made);
        joined.together.extend(kept.together.clone());
        joined.unknown.extend(kept.unknown.clone());
        joined
    }

    /// This save once it has outlived `deletion`, which deleted another one: it comes from it,
    /// so that nothing the player deleted comes back beside it. `None` when it has nothing to
    /// learn from it.
    pub fn outliving(&self, deletion: &Self) -> Option<Self> {
        let is_beside = self.content.is_some()
            && deletion.content.is_none()
            && self.revision.relation(&deletion.revision) == Relation::Apart;
        is_beside.then(|| Self {
            revision: self.revision.past(&deletion.revision),
            ..self.clone()
        })
    }

    /// The record as it is sent.
    pub fn to_bytes(&self) -> io::Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ReadError> {
        serde_json::from_slice(bytes).map_err(ReadError::Damaged)
    }
}

/// The record of a save of this console, with what is said of this copy alone and never
/// sent.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LocalRecord {
    pub save: Record,
    /// The damaged files that the engine had set aside when the record was written.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub set_aside: BTreeSet<String>,
    /// Whether a game that may be cut while it writes has started and not ended cleanly.
    #[serde(default)]
    pub is_in_use: bool,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

impl LocalRecord {
    /// The record of a save that has just been given or received.
    pub fn new(save: Record, set_aside: BTreeSet<String>) -> Self {
        Self {
            save,
            set_aside,
            is_in_use: false,
            unknown: Map::new(),
        }
    }

    /// The record for the content that the save has now, before it is compared, sent or
    /// kept: `previous` if it still describes it, or else a new revision.
    ///
    /// The new one comes from `previous`, unless the engine set a damaged file aside since:
    /// the game then went on from an older state or from nothing.
    pub fn of_content(
        previous: Option<&Self>,
        content: Digest,
        set_aside: BTreeSet<String>,
        format: Option<String>,
        made: Made,
    ) -> io::Result<Self> {
        let Some(previous) = previous else {
            return Ok(Self::new(Record::first(content, format, made)?, set_aside));
        };
        let save = if previous.save.content == Some(content) {
            previous.save.clone()
        } else if set_aside.is_subset(&previous.set_aside) {
            previous.save.next(content, format, made)?
        } else {
            Record::first(content, format, made)?
        };
        Ok(Self {
            save,
            set_aside,
            ..previous.clone()
        })
    }

    /// Reads the record of the save in `directory`; `None` when it has none.
    pub fn read(directory: &Path) -> Result<Option<Self>, ReadError> {
        let file = match File::open(directory.join(RECORD_FILE)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(RECORD_LIMIT).read_to_end(&mut bytes)?;
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(ReadError::Damaged)
    }

    /// Writes the record in `directory`, in place of any other, durably.
    pub fn write(&self, directory: &Path) -> io::Result<()> {
        let new = directory.join(NEW_RECORD_FILE);
        let mut file = File::create(&new)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        fs::rename(&new, directory.join(RECORD_FILE))?;
        File::open(directory)?.sync_all()
    }
}

/// Why a record cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error(transparent)]
    Io(#[from] io::Error),
    /// It says nothing of its save, which then has no known ancestor.
    #[error("not the record of a save: {0}")]
    Damaged(serde_json::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn made() -> io::Result<Made> {
        Ok(Made {
            session: SessionId::generate()?,
            console: "3f".to_owned(),
            console_name: "Salon".to_owned(),
            written: 1_800_000_000,
            play_time: 3_600,
            unknown: Map::new(),
        })
    }

    fn content(byte: u8) -> Digest {
        Digest::from_bytes([byte; 32])
    }

    #[test]
    fn a_record_is_written_and_read_with_what_is_not_known() -> TestResult {
        let directory = tempfile::tempdir()?;
        assert!(LocalRecord::read(directory.path())?.is_none());

        let mut save = Record::first(content(1), None, made()?)?.next(content(2), None, made()?)?;
        save.unknown
            .insert("lent".to_owned(), Value::String("to a friend".to_owned()));
        let mut record = LocalRecord::new(save, BTreeSet::from(["save.0.damaged-0".to_owned()]));
        record.unknown.insert("later".to_owned(), Value::Bool(true));
        record.write(directory.path())?;
        assert_eq!(LocalRecord::read(directory.path())?, Some(record.clone()));
        assert_eq!(Record::from_bytes(&record.save.to_bytes()?)?, record.save);

        fs::write(directory.path().join(RECORD_FILE), b"{\"save\"")?;
        assert!(matches!(
            LocalRecord::read(directory.path()),
            Err(ReadError::Damaged(_))
        ));
        Ok(())
    }

    #[test]
    fn the_same_content_is_the_same_save() -> TestResult {
        let one = Record::first(content(1), None, made()?)?;
        let other = Record::first(content(1), None, made()?)?;
        assert_eq!(one.relation(&other), Relation::Same);
        assert_eq!(one.joined(&other), other.joined(&one));
        let next = one.next(content(2), None, made()?)?;
        assert_eq!(next.relation(&other), Relation::Apart);
        let joined = other.joined(&one).next(content(2), None, made()?)?;
        assert_eq!(joined.relation(&other), Relation::Newer);
        Ok(())
    }

    #[test]
    fn joining_keeps_what_each_says() -> TestResult {
        let mut one = Record::first(content(1), None, made()?)?;
        let mut other = Record::first(content(1), None, made()?)?;
        let aside = Record::first(content(2), None, made()?)?;
        one.replaced.insert(aside.revision.id);
        other.unknown.insert("lent".to_owned(), Value::Bool(true));
        let joined = one.joined(&other);
        assert_eq!(joined, other.joined(&one));
        assert!(joined.puts_aside(&aside) && joined.unknown.contains_key("lent"));
        let next = joined.next(content(3), None, made()?)?;
        assert!(next.puts_aside(&aside));
        Ok(())
    }

    #[test]
    fn a_record_beside_another_save_settles_nothing() -> TestResult {
        let one = Record::first(content(1), None, made()?)?;
        let other = Record {
            content: Some(content(2)),
            ..one.clone()
        };
        assert_eq!(one.relation(&other), Relation::Apart);
        Ok(())
    }

    #[test]
    fn a_choice_and_a_return_come_from_every_save() -> TestResult {
        let first = Record::first(content(1), None, made()?)?;
        let here = first.next(content(2), None, made()?)?;
        let there = first.next(content(3), None, made()?)?;
        let choice = there.chosen_over(&[&here], made()?)?;
        assert_eq!(choice.content, there.content);
        assert!(choice.puts_aside(&here) && !choice.puts_aside(&there));
        assert_eq!(choice.revision.relation(&here.revision), Relation::Newer);
        assert_eq!(choice.revision.relation(&there.revision), Relation::Newer);

        let back = first.chosen_over(&[&choice], made()?)?;
        assert_eq!(back.relation(&choice), Relation::Newer);
        let deleted = Record::deleted(&[&back], made()?)?;
        assert_eq!(deleted.relation(&back), Relation::Newer);
        assert_eq!(deleted.content, None);
        Ok(())
    }

    #[test]
    fn a_deletion_gives_way_to_a_save_beside_it() -> TestResult {
        let first = Record::first(content(1), None, made()?)?;
        let deleted = Record::deleted(&[&first], made()?)?;
        let played_on = first.next(content(2), None, made()?)?;
        let started_again = Record::first(content(3), None, made()?)?;
        for save in [played_on, started_again] {
            assert_eq!(save.relation(&deleted), Relation::Newer);
            assert_eq!(deleted.relation(&save), Relation::Older);
        }
        assert_eq!(first.relation(&deleted), Relation::Older);

        let beside = Record::first(content(3), None, made()?)?;
        let outlived = beside.outliving(&deleted).ok_or("it is beside")?;
        assert_eq!(first.relation(&outlived), Relation::Older);
        assert_eq!(outlived.outliving(&deleted), None);
        assert_eq!(beside.joined(&outlived), outlived);
        Ok(())
    }

    #[test]
    fn a_changed_save_gets_a_revision_once() -> TestResult {
        let none = BTreeSet::new();
        let first = LocalRecord::of_content(None, content(1), none.clone(), None, made()?)?;
        let same = LocalRecord::of_content(Some(&first), content(1), none.clone(), None, made()?)?;
        assert_eq!(same, first);
        let next = LocalRecord::of_content(Some(&first), content(2), none, None, made()?)?;
        assert_eq!(next.save.relation(&first.save), Relation::Newer);
        Ok(())
    }

    #[test]
    fn a_save_that_started_again_after_damage_has_no_ancestor() -> TestResult {
        let damaged = BTreeSet::from(["save.0.damaged-0".to_owned()]);
        let first = LocalRecord::of_content(None, content(1), BTreeSet::new(), None, made()?)?;
        let again =
            LocalRecord::of_content(Some(&first), content(2), damaged.clone(), None, made()?)?;
        assert_eq!(again.save.relation(&first.save), Relation::Apart);
        let next = LocalRecord::of_content(Some(&again), content(3), damaged, None, made()?)?;
        assert_eq!(next.save.relation(&again.save), Relation::Newer);
        Ok(())
    }
}
