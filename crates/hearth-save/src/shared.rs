//! What a player's devices share without ever asking: a favourite, a layout, a name.

use serde::{Deserialize, Serialize};

use crate::revision::{Relation, Revision};

/// A value, and which one of it this is.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Shared<T> {
    pub value: T,
    #[serde(flatten)]
    pub revision: Revision,
}

impl<T: Clone + PartialEq> Shared<T> {
    /// What two devices both end with. When both changed the value, `both_moved` gives the
    /// one kept, whatever the order of the two; without an answer, it is that of the
    /// smaller id: arbitrary, and the same everywhere.
    #[must_use]
    pub fn merged(&self, other: &Self, both_moved: impl FnOnce(&T, &T) -> Option<T>) -> Self {
        let revision = self.revision.joined(&other.revision);
        let latest = match self.revision.relation(&other.revision) {
            Relation::Newer => self.value.clone(),
            Relation::Older => other.value.clone(),
            Relation::Same | Relation::Apart if self.value == other.value => self.value.clone(),
            // One may know only some of the names of a value, and hold the one that lost.
            Relation::Same | Relation::Apart => both_moved(&self.value, &other.value)
                .unwrap_or_else(|| {
                    let leads = self.revision.leads(&other.revision, &revision);
                    let kept = if leads { self } else { other };
                    kept.value.clone()
                }),
        };
        Self {
            value: latest,
            revision,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    fn after(parent: &Revision, value: bool) -> io::Result<Shared<bool>> {
        Ok(Shared {
            value,
            revision: Revision::from_all([parent])?,
        })
    }

    #[test]
    fn the_later_value_wins() -> io::Result<()> {
        let first = after(&Revision::from_all([])?, true)?;
        let second = after(&first.revision, false)?;
        assert_eq!(first.merged(&second, |_, _| None), second);
        assert_eq!(second.merged(&first, |_, _| None), second);
        Ok(())
    }

    #[test]
    fn a_tie_ends_the_same_on_both_sides() -> io::Result<()> {
        let first = Revision::from_all([])?;
        let (yes, no) = (after(&first, true)?, after(&first, false)?);
        let merged = yes.merged(&no, |_, _| None);
        assert_eq!(merged, no.merged(&yes, |_, _| None));
        assert_eq!(merged.value, yes.revision.id < no.revision.id);
        let stays = |one: &bool, other: &bool| Some(*one || *other);
        assert!(yes.merged(&no, stays).value);
        assert_eq!(yes.merged(&no, stays), no.merged(&yes, stays));
        Ok(())
    }

    #[test]
    fn three_devices_end_with_one_value() -> io::Result<()> {
        let first = Revision::from_all([])?;
        let (yes, no) = (after(&first, true)?, after(&first, false)?);
        let merged = yes.merged(&no, |_, _| None);
        for value in [&yes, &no] {
            assert_eq!(merged.merged(value, |_, _| None), merged);
            assert_eq!(value.merged(&merged, |_, _| None), merged);
        }
        Ok(())
    }
}
