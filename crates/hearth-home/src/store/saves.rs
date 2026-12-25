//! The saves, as other devices ask for them and send them.
//!
//! A save of a player that nobody told the service about is taken: a console tells nothing
//! of a profile before its player lets it, so it is of the home, and the list of the players
//! was only cut, or is still to come. Refused, the save could be lost with its console.

use std::collections::{BTreeSet, HashMap, HashSet};

use hearth_id::{GameId, ProfileId};
use hearth_peer::{SaveHead, SaveKey, SaveOffer, StoreError, StoreResult};
use hearth_save::Record;

use crate::saves::{Kept, KeptGame, Saves};

/// The current saves that are whole. An id of the player goes with each, always the same one
/// while the player has the same profiles.
pub(super) fn heads(saves: &Saves) -> StoreResult<Vec<SaveHead>> {
    let mut heads = Vec::new();
    for of in saves.all_current()? {
        let Some(player) = of.profiles.first() else {
            continue;
        };
        for save in of.saves.iter().filter(|save| !save.is_damaged) {
            heads.push(SaveHead {
                key: SaveKey {
                    player: *player,
                    game: of.game,
                    revision: save.record.revision.id,
                },
                content: save.record.content,
                size: save.size,
            });
        }
    }
    Ok(heads)
}

/// Those of `heads` to ask for, the ones with the fewest bytes to send first: a cut then
/// leaves as many of them safe as it can.
pub(super) fn lacking(saves: &Saves, heads: Vec<SaveHead>) -> StoreResult<Vec<SaveKey>> {
    let kept = saves.all_current()?;
    let mut games: HashMap<(ProfileId, GameId), &KeptGame> = HashMap::new();
    for of in &kept {
        games.extend(of.profiles.iter().map(|profile| ((*profile, of.game), of)));
    }
    let mut seen = HashSet::new();
    let mut lacking = Vec::new();
    for head in heads {
        let here = games
            .get(&(head.key.player, head.key.game))
            .map_or(&[][..], |of| &of.saves);
        if !here.iter().any(|save| settles(save, &head)) && seen.insert(head.key.clone()) {
            // Of a content that is here under another name, only the record is missing.
            let is_here = here
                .iter()
                .any(|save| save.record.content == head.content && !save.is_damaged);
            lacking.push((if is_here { 0 } else { head.size }, head.key));
        }
    }
    lacking.sort_by_key(|(bytes, _)| *bytes);
    Ok(lacking.into_iter().map(|(_, key)| key).collect())
}

/// Whether a save that is here leaves nothing to ask of the one that `head` tells of.
fn settles(save: &Kept, head: &SaveHead) -> bool {
    let is_damaged = save.is_damaged && save.record.content == head.content;
    let revision = &save.record.revision;
    !is_damaged
        && (revision.is_named(&head.key.revision)
            || revision.ancestors.contains(&head.key.revision))
}

/// The save of this revision, current or earlier, if it is whole.
pub(super) fn find(saves: &Saves, key: &SaveKey) -> StoreResult<Option<Kept>> {
    let is_it = |save: &Kept| !save.is_damaged && save.record.revision.is_named(&key.revision);
    let current = saves.current(&key.player, &key.game)?;
    if let Some(save) = current.into_iter().find(is_it) {
        return Ok(Some(save));
    }
    let earlier = saves.earlier(&key.player, &key.game)?;
    Ok(earlier.into_iter().find(is_it))
}

/// What goes to another device of a save; `None` if it left meanwhile.
pub(super) fn offer(saves: &Saves, of: &SaveKey, save: Kept) -> StoreResult<Option<SaveOffer>> {
    let Some(contents) = saves.contents(save.id)? else {
        return Ok(None);
    };
    Ok(Some(SaveOffer {
        player: of.player,
        game: of.game,
        title: saves.title(&of.player, &of.game)?.unwrap_or_default(),
        record: save.record,
        contents,
    }))
}

/// The earlier saves of a player's game that are whole, in the order in which they came.
pub(super) fn earlier(saves: &Saves, of: &SaveKey) -> StoreResult<Vec<SaveOffer>> {
    let mut offers = Vec::new();
    for save in saves.earlier(&of.player, &of.game)? {
        if !save.is_damaged {
            offers.extend(offer(saves, of, save)?);
        }
    }
    Ok(offers)
}

/// Asks the store of the saves about an offer of another device.
pub(super) fn receive(saves: &Saves, offer: &SaveOffer) -> StoreResult<crate::saves::Answer> {
    let bytes = Record::to_bytes(&offer.record)?;
    // A deletion that holds something is refused as any record of another content.
    let is_deletion = offer.record.content.is_none() && offer.contents.is_empty();
    Ok(saves.offer(
        &BTreeSet::from([offer.player]),
        offer.game,
        &offer.title,
        &bytes,
        (!is_deletion).then(|| offer.contents.clone()),
    )?)
}

impl From<crate::saves::Error> for StoreError {
    fn from(error: crate::saves::Error) -> Self {
        use crate::saves::Error;
        match error {
            Error::Io(error) => super::from_io(error),
            Error::Database(error) => super::from_sql(error),
            Error::Shared(error) => error.into(),
            Error::NotItsDigest(_) | Error::TooLong(_) => Self::Damaged,
            Error::NotAwaited(_) | Error::NotKept(_) | Error::DamagedFile(_) => Self::Gone,
            error @ (Error::Record(_) | Error::Gap { .. } | Error::NotWhole(_)) => {
                Self::Other(error.to_string())
            }
        }
    }
}
