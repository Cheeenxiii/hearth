//! What the devices of the home tell each other beside saves and games, in tables of
//! `home.db`: the devices, the players, what each did with a game, layouts, the lists of the
//! games of each device and those that a console waits for.
//!
//! Each function here reads or changes rows, in the transaction of its caller. The service
//! keeps what it is told and passes it on, so each part has a limit: past it, what is new is
//! left out and what is here stays.

pub(crate) mod devices;
pub(crate) mod layouts;
pub(crate) mod lists;
pub(crate) mod marks;
pub(crate) mod players;

use std::collections::HashMap;

use hearth_id::ProfileId;
use hearth_save::Shared;
use rusqlite::Connection;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::{error, warn};

use crate::database::Result;

/// Bytes of a value at most, as JSON: one that was changed some three thousand times.
const VALUE_LIMIT: usize = 64 << 10;

/// Bytes that all the values of a part may take, so that they fit in one answer to a device.
const PART_LIMIT: u64 = 16 << 20;

/// What one more row costs in an answer, beside its value: the ids and the names of fields.
const ROW: usize = 240;

/// The bytes that a part may still take. Only what makes the part larger takes some: what is
/// here can change in a full one.
struct Room(u64);

impl Room {
    /// What `limit` leaves once the bytes that `sql` counts are taken.
    fn left(db: &Connection, limit: u64, sql: &str) -> Result<Self> {
        let taken: i64 = db.query_row(sql, [], |row| row.get(0))?;
        Ok(Self(limit.saturating_sub(taken.unsigned_abs())))
    }

    /// Takes room for `value` in the place of `held`; false when there is not enough.
    fn replace(&mut self, held: Option<&str>, value: &str) -> bool {
        self.take(match held {
            Some(held) => value.len().saturating_sub(held.len()),
            None => ROW + value.len(),
        })
    }

    /// Takes room for `bytes` more; false when there is not enough.
    fn take(&mut self, bytes: usize) -> bool {
        match self.0.checked_sub(bytes as u64) {
            Some(left) => {
                self.0 = left;
                true
            }
            None => {
                warn!("no room for more of what the devices share");
                false
            }
        }
    }
}

/// What to store once `received` is merged with `held`; `None` when nothing changes, or when
/// the result is too large.
fn merged<T: Clone + PartialEq + Serialize + DeserializeOwned>(
    held: Option<&str>,
    received: &Shared<T>,
    both_moved: impl FnOnce(&T, &T) -> Option<T>,
) -> Result<Option<String>> {
    let merged = match held {
        Some(held) => {
            let held: Shared<T> = serde_json::from_str(held)?;
            let merged = held.merged(received, both_moved);
            if merged == held {
                return Ok(None);
            }
            merged
        }
        None => received.clone(),
    };
    let text = serde_json::to_string(&merged)?;
    if text.len() > VALUE_LIMIT {
        warn!(bytes = text.len(), "a shared value is too long");
        return Ok(None);
    }
    Ok(Some(text))
}

/// Gives to the player `united` what is known of `other`, who turned out to be the same one.
pub(crate) fn unite(db: &Connection, united: i64, other: i64) -> Result<()> {
    players::unite(db, united, other)?;
    marks::unite(db, united, other)
}

/// Those of `profiles` that no player here has.
fn unknown<'a>(
    db: &Connection,
    profiles: impl IntoIterator<Item = &'a ProfileId>,
) -> Result<usize> {
    let mut query = db.prepare_cached("SELECT 1 FROM profiles WHERE id = ?1")?;
    let mut unknown = 0;
    for profile in profiles {
        if !query.exists([profile.to_string()])? {
            unknown += 1;
        }
    }
    Ok(unknown)
}

/// A profile of each player, always the same one while the player has the same profiles.
fn a_profile_of_each(db: &Connection) -> Result<HashMap<i64, ProfileId>> {
    let mut statement = db.prepare("SELECT player, MIN(id) FROM profiles GROUP BY player")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))?;
    let mut profiles = HashMap::new();
    for row in rows {
        let (player, profile) = row?;
        match profile.parse() {
            Ok(profile) => {
                profiles.insert(player, profile);
            }
            Err(error) => error!(%error, "a profile that cannot be read"),
        }
    }
    Ok(profiles)
}
