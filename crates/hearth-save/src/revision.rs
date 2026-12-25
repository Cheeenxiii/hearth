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
            ancestors.insert(parent.id);
            ancestors.extend(&parent.ancestors);
        }
        Ok(Self {
            id: RevisionId::from_bytes(random()?),
            ancestors,
        })
    }

    /// What this revision is to `other`.
    pub fn relation(&self, other: &Self) -> Relation {
        if self.id == other.id {
            Relation::Same
        } else if self.ancestors.contains(&other.id) {
            Relation::Newer
        } else if other.ancestors.contains(&self.id) {
            Relation::Older
        } else {
            Relation::Apart
        }
    }

    /// The one revision that two saves with the same content end with, whichever device
    /// joins them: the later one, or else that of the smaller id.
    #[must_use]
    pub fn joined(&self, other: &Self) -> Self {
        let is_self = match self.relation(other) {
            Relation::Same | Relation::Newer => true,
            Relation::Older => false,
            Relation::Apart => self.id < other.id,
        };
        let id = if is_self { self.id } else { other.id };
        let mut ancestors = &self.ancestors | &other.ancestors;
        ancestors.extend([self.id, other.id]);
        ancestors.remove(&id);
        Self { id, ancestors }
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
        assert_eq!(joined.ancestors.len(), 2);

        let later = Revision::from_all([&one])?;
        assert_eq!(later.joined(&one), later);
        assert_eq!(one.joined(&later), later);
        Ok(())
    }
}
