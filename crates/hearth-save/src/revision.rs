//! Revisions: which save comes from which.

use std::collections::BTreeSet;
use std::io;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD_NO_PAD;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::hexadecimal::{hexadecimal, random};

hexadecimal! {
    /// The random number of one state of a save.
    RevisionId, 16
}

/// One state of a save, and all those it comes from.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Revision {
    pub id: RevisionId,
    /// Written as the base64 of all of them: there is one more for each exchange, and none
    /// is ever dropped.
    #[serde(serialize_with = "pack", deserialize_with = "unpack")]
    pub ancestors: BTreeSet<RevisionId>,
    /// The other names of this state: devices that did not meet gave each its own to the
    /// same content.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub same: BTreeSet<RevisionId>,
}

/// What one save is to another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Relation {
    Same,
    /// It comes from the other.
    Newer,
    /// The other comes from it.
    Older,
    /// Both moved forward, or nothing tells: only the player can say which one goes on.
    Apart,
}

impl Revision {
    /// A new revision that comes from all of `parents`; without any, a save that starts.
    pub fn from_all<'a>(parents: impl IntoIterator<Item = &'a Self>) -> io::Result<Self> {
        let mut ancestors = BTreeSet::new();
        for parent in parents {
            ancestors.extend(parent.names());
            ancestors.extend(&parent.ancestors);
        }
        Ok(Self {
            id: RevisionId::from_bytes(random()?),
            ancestors,
            same: BTreeSet::new(),
        })
    }

    /// What this revision is to `other`.
    pub fn relation(&self, other: &Self) -> Relation {
        if self.names().any(|name| other.is_named(name)) {
            Relation::Same
        } else if other.names().any(|name| self.ancestors.contains(name)) {
            Relation::Newer
        } else if self.names().any(|name| other.ancestors.contains(name)) {
            Relation::Older
        } else {
            Relation::Apart
        }
    }

    /// The one revision that two saves with the same content end with, whichever device
    /// joins them: the later one, or else one with the names of both.
    #[must_use]
    pub fn joined(&self, other: &Self) -> Self {
        let ancestors = &self.ancestors | &other.ancestors;
        match self.relation(other) {
            Relation::Newer => Self {
                ancestors,
                ..self.clone()
            },
            Relation::Older => Self {
                ancestors,
                ..other.clone()
            },
            Relation::Same | Relation::Apart => {
                let id = self.id.min(other.id);
                let mut same: BTreeSet<_> = self.names().chain(other.names()).copied().collect();
                same.remove(&id);
                Self {
                    id,
                    ancestors,
                    same,
                }
            }
        }
    }

    /// Whether this is the state that some device calls `name`.
    pub fn is_named(&self, name: &RevisionId) -> bool {
        self.id == *name || self.same.contains(name)
    }

    fn names(&self) -> impl Iterator<Item = &RevisionId> {
        std::iter::once(&self.id).chain(&self.same)
    }
}

fn pack<S: Serializer>(ids: &BTreeSet<RevisionId>, serializer: S) -> Result<S::Ok, S::Error> {
    let bytes: Vec<u8> = ids.iter().flat_map(|id| *id.as_bytes()).collect();
    serializer.serialize_str(&BASE64_STANDARD_NO_PAD.encode(bytes))
}

fn unpack<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeSet<RevisionId>, D::Error> {
    let text = String::deserialize(deserializer)?;
    let bytes = BASE64_STANDARD_NO_PAD
        .decode(text)
        .map_err(de::Error::custom)?;
    let (ids, rest) = bytes.as_chunks();
    if !rest.is_empty() {
        return Err(de::Error::custom("the ancestors are cut short"));
    }
    Ok(ids.iter().copied().map(RevisionId::from_bytes).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_revision_is_newer_than_all_it_comes_from() -> io::Result<()> {
        let first = Revision::from_all([])?;
        let second = Revision::from_all([&first])?;
        let third = Revision::from_all([&second])?;
        assert_eq!(first.relation(&first), Relation::Same);
        assert_eq!(third.relation(&first), Relation::Newer);
        assert_eq!(first.relation(&third), Relation::Older);
        Ok(())
    }

    #[test]
    fn two_that_moved_forward_are_apart_until_a_choice() -> io::Result<()> {
        let first = Revision::from_all([])?;
        let here = Revision::from_all([&first])?;
        let there = Revision::from_all([&first])?;
        assert_eq!(here.relation(&there), Relation::Apart);
        let choice = Revision::from_all([&here, &there])?;
        assert_eq!(choice.relation(&here), Relation::Newer);
        assert_eq!(choice.relation(&there), Relation::Newer);
        Ok(())
    }

    #[test]
    fn saves_that_started_apart_have_nothing_in_common() -> io::Result<()> {
        let (one, other) = (Revision::from_all([])?, Revision::from_all([])?);
        assert_eq!(one.relation(&other), Relation::Apart);
        Ok(())
    }

    #[test]
    fn joining_gives_the_same_on_both_sides() -> io::Result<()> {
        let first = Revision::from_all([])?;
        let (one, other) = (Revision::from_all([&first])?, Revision::from_all([&first])?);
        let joined = one.joined(&other);
        assert_eq!(joined, other.joined(&one));
        assert_eq!(joined.id, one.id.min(other.id));
        assert!(joined.is_named(&one.id) && joined.is_named(&other.id));
        assert_eq!(joined.ancestors, one.ancestors);

        let later = Revision::from_all([&one])?;
        assert_eq!(later.joined(&one), later);
        assert_eq!(one.joined(&later), later);
        Ok(())
    }

    #[test]
    fn a_state_with_two_names_goes_on_from_either() -> io::Result<()> {
        let (one, other) = (Revision::from_all([])?, Revision::from_all([])?);
        let joined = one.joined(&other);
        for name in [&one, &other] {
            assert_eq!(name.relation(&joined), Relation::Same);
            let next = Revision::from_all([name])?;
            assert_eq!(next.relation(&joined), Relation::Newer);
            assert_eq!(joined.relation(&next), Relation::Older);
        }
        let next = Revision::from_all([&joined])?;
        assert_eq!(next.relation(&one), Relation::Newer);
        assert_eq!(next.relation(&other), Relation::Newer);
        Ok(())
    }
}
