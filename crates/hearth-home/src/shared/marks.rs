//! What each player did with a game: favourites, and the time played on each console.

use std::collections::{BTreeMap, BTreeSet};

use hearth_id::GameId;
use hearth_peer::{Marks, PlayTime, PublicKey};
use hearth_save::Shared;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::{PART_LIMIT, ROW, Room, a_profile_of_each, merged, unknown};
use crate::database::Result;
use crate::saves;

pub(crate) fn all(db: &Connection) -> Result<Vec<Marks>> {
    let profiles = a_profile_of_each(db)?;
    let mut marks: BTreeMap<(i64, GameId), Marks> = BTreeMap::new();
    let mut of = |player: i64, game: GameId, set: &mut dyn FnMut(&mut Marks)| {
        if let Some(profile) = profiles.get(&player) {
            set(marks.entry((player, game)).or_insert_with(|| Marks {
                player: *profile,
                game,
                favourite: None,
                plays: BTreeMap::new(),
            }));
        }
    };
    let mut query = db.prepare("SELECT player, game, favourite FROM favourites")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let favourite: Shared<bool> = serde_json::from_str(&row.get::<_, String>(2)?)?;
        of(
            row.get(0)?,
            GameId::from_digest(row.get(1)?),
            &mut |marks| {
                marks.favourite = Some(favourite.clone());
            },
        );
    }
    let mut query = db.prepare("SELECT player, game, console, seconds, last_played FROM plays")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let console = PublicKey::from_bytes(row.get(2)?);
        let time = PlayTime {
            seconds: row.get::<_, i64>(3)?.unsigned_abs(),
            last_played: row.get(4)?,
        };
        of(
            row.get(0)?,
            GameId::from_digest(row.get(1)?),
            &mut |marks| {
                marks.plays.insert(console, time);
            },
        );
    }
    Ok(marks.into_values().collect())
}

/// Takes in what another device knows. When a favourite was changed on both sides, it stays
/// one.
pub(crate) fn learn(db: &Connection, marks: &[Marks]) -> saves::Result<()> {
    let mut room = Room::left(
        db,
        PART_LIMIT,
        &format!(
            "SELECT (SELECT COALESCE(SUM(LENGTH(favourite) + {ROW}), 0) FROM favourites)
                 + (SELECT COUNT(*) * {ROW} FROM plays)
                 + (SELECT COUNT(*) * {ROW} FROM profiles)"
        ),
    )?;
    for marks in marks {
        if marks.favourite.is_none() && marks.plays.is_empty() {
            continue;
        }
        if !room.take(ROW * unknown(db, [&marks.player])?) {
            continue;
        }
        let player = saves::unite(db, &BTreeSet::from([marks.player]))?;
        if let Some(favourite) = &marks.favourite {
            learn_favourite(db, player, &marks.game, favourite, &mut room)?;
        }
        for (console, time) in &marks.plays {
            learn_time(db, player, &marks.game, console, time, &mut room)?;
        }
    }
    Ok(())
}

pub(super) fn unite(db: &Connection, united: i64, other: i64) -> Result<()> {
    let mut query = db.prepare("SELECT game, favourite FROM favourites WHERE player = ?1")?;
    let theirs = query
        .query_map([other], |row| {
            Ok((GameId::from_digest(row.get(0)?), row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut moved = Room(u64::MAX);
    for (game, favourite) in theirs {
        let favourite = serde_json::from_str(&favourite)?;
        learn_favourite(db, united, &game, &favourite, &mut moved)?;
    }
    db.execute(
        &format!(
            "INSERT INTO plays (player, game, console, seconds, last_played)
             SELECT ?1, game, console, seconds, last_played FROM plays WHERE player = ?2
             {LONGER_WINS}"
        ),
        [united, other],
    )?;
    db.execute("DELETE FROM favourites WHERE player = ?1", [other])?;
    db.execute("DELETE FROM plays WHERE player = ?1", [other])?;
    Ok(())
}

fn learn_favourite(
    db: &Connection,
    player: i64,
    game: &GameId,
    received: &Shared<bool>,
    room: &mut Room,
) -> Result<()> {
    let held: Option<String> = db
        .prepare_cached("SELECT favourite FROM favourites WHERE player = ?1 AND game = ?2")?
        .query_row(params![player, game.as_bytes()], |row| row.get(0))
        .optional()?;
    let stays = |one: &bool, other: &bool| Some(*one || *other);
    if let Some(favourite) = merged(held.as_deref(), received, stays)?
        && room.replace(held.as_deref(), &favourite)
    {
        db.prepare_cached(
            "INSERT OR REPLACE INTO favourites (player, game, favourite) VALUES (?1, ?2, ?3)",
        )?
        .execute(params![player, game.as_bytes(), favourite])?;
    }
    Ok(())
}

/// Only the console itself counts the time played on it, and it never goes back: of two
/// numbers, the larger one is the later.
const LONGER_WINS: &str = "ON CONFLICT DO UPDATE
     SET seconds = excluded.seconds, last_played = excluded.last_played
     WHERE excluded.seconds > seconds
         OR (excluded.seconds = seconds
             AND excluded.last_played IS NOT NULL
             AND (last_played IS NULL OR excluded.last_played > last_played))";

fn learn_time(
    db: &Connection,
    player: i64,
    game: &GameId,
    console: &PublicKey,
    time: &PlayTime,
    room: &mut Room,
) -> Result<()> {
    let is_here = db
        .prepare_cached("SELECT 1 FROM plays WHERE player = ?1 AND game = ?2 AND console = ?3")?
        .exists(params![player, game.as_bytes(), console.as_bytes()])?;
    if !is_here && !room.take(ROW) {
        return Ok(());
    }
    db.prepare_cached(&format!(
        "INSERT INTO plays (player, game, console, seconds, last_played)
         VALUES (?1, ?2, ?3, ?4, ?5) {LONGER_WINS}"
    ))?
    .execute(params![
        player,
        game.as_bytes(),
        console.as_bytes(),
        i64::try_from(time.seconds).unwrap_or(i64::MAX),
        time.last_played
    ])?;
    Ok(())
}
