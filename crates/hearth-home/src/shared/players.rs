//! The players of the home: the profiles of each, which the saves have too, and what they
//! show.

use std::collections::{BTreeMap, BTreeSet};

use hearth_peer::{Player, PlayerLook};
use rusqlite::{Connection, OptionalExtension as _, params};
use tracing::warn;

use super::{PART_LIMIT, ROW, Room, merged, unknown};
use crate::database::Result;
use crate::saves;

/// The profiles that one player can have, far above the consoles of a home.
const PROFILES: usize = 64;

/// The players whose look is known. One who is only known by a save or a mark is not told
/// of: the device that sent it knows more.
pub(crate) fn all(db: &Connection) -> Result<Vec<Player>> {
    let mut players = BTreeMap::new();
    let mut query = db.prepare("SELECT player, look FROM looks")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let player = Player {
            ids: BTreeSet::new(),
            look: serde_json::from_str(&row.get::<_, String>(1)?)?,
        };
        players.insert(row.get::<_, i64>(0)?, player);
    }
    let mut query = db.prepare("SELECT player, id FROM profiles")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        if let Some(player) = players.get_mut(&row.get(0)?)
            && let Ok(id) = row.get::<_, String>(1)?.parse()
        {
            player.ids.insert(id);
        }
    }
    Ok(players.into_values().collect())
}

/// Takes in the players that another device knows. Those that share an id with one of them
/// become one.
pub(crate) fn learn(db: &Connection, players: &[Player]) -> saves::Result<()> {
    let mut room = Room::left(
        db,
        PART_LIMIT,
        &format!(
            "SELECT (SELECT COALESCE(SUM(LENGTH(look) + {ROW}), 0) FROM looks)
                 + (SELECT COUNT(*) * {ROW} FROM profiles)"
        ),
    )?;
    for player in players {
        if player.ids.is_empty() || player.ids.len() > PROFILES {
            warn!(profiles = player.ids.len(), "not a player");
            continue;
        }
        if !room.take(ROW * unknown(db, &player.ids)?) {
            continue;
        }
        let united = saves::unite(db, &player.ids)?;
        let held = look(db, united)?;
        if let Some(look) = merged(held.as_deref(), &player.look, |_, _| None)?
            && room.replace(held.as_deref(), &look)
        {
            set_look(db, united, &look)?;
        }
    }
    Ok(())
}

pub(super) fn unite(db: &Connection, united: i64, other: i64) -> Result<()> {
    let Some(theirs) = look(db, other)? else {
        return Ok(());
    };
    let held = look(db, united)?;
    let theirs = serde_json::from_str(&theirs)?;
    if let Some(look) = merged::<PlayerLook>(held.as_deref(), &theirs, |_, _| None)? {
        set_look(db, united, &look)?;
    }
    db.execute("DELETE FROM looks WHERE player = ?1", [other])?;
    Ok(())
}

fn look(db: &Connection, player: i64) -> Result<Option<String>> {
    Ok(db
        .prepare_cached("SELECT look FROM looks WHERE player = ?1")?
        .query_row([player], |row| row.get(0))
        .optional()?)
}

fn set_look(db: &Connection, player: i64, look: &str) -> Result<()> {
    db.prepare_cached("INSERT OR REPLACE INTO looks (player, look) VALUES (?1, ?2)")?
        .execute(params![player, look])?;
    Ok(())
}
