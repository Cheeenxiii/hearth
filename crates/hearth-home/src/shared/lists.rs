//! Which device has which game, as each of them says; the games that a console waits for, and
//! those that a player sends here; and the small covers of the service's own games.

use std::collections::{BTreeMap, HashMap, HashSet};

use hearth_id::GameId;
use hearth_peer::{GameKey, GameList, ListedGame, PublicKey, Wanted};
use hearth_save::Digest;
use rusqlite::types::{FromSql, FromSqlResult, ValueRef};
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use tracing::warn;

use super::{PART_LIMIT, ROW, Room};
use crate::database::Result;

/// Bytes of the list of a device at most: some twenty thousand games.
const LIST_LIMIT: usize = 8 << 20;

/// The devices whose lists are kept, far above those of a home.
const DEVICES: usize = 64;

/// Bytes of the lists of all the devices.
const LISTS_LIMIT: u64 = 128 << 20;

/// The games that can be on their way here at once.
const SENT_LIMIT: i64 = 1000;

/// The key of a device in a column.
struct Key(PublicKey);

impl FromSql for Key {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        FromSql::column_result(value).map(|bytes| Self(PublicKey::from_bytes(bytes)))
    }
}

/// The game of the two columns from `at` on.
fn game_key(row: &Row<'_>, at: usize) -> rusqlite::Result<GameKey> {
    Ok(GameKey {
        game: GameId::from_digest(row.get(at)?),
        version: Digest::from_bytes(row.get(at + 1)?),
    })
}

/// The revision of the list of each device.
pub(crate) fn revisions(db: &Connection) -> Result<BTreeMap<PublicKey, u64>> {
    let mut query = db.prepare_cached("SELECT device, revision FROM lists")?;
    let rows = query.query_map([], |row| {
        let Key(device) = row.get(0)?;
        Ok((device, row.get::<_, i64>(1)?.unsigned_abs()))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn list(db: &Connection, device: &PublicKey) -> Result<Option<GameList>> {
    let revision: Option<i64> = db
        .prepare_cached("SELECT revision FROM lists WHERE device = ?1")?
        .query_row([device.as_bytes()], |row| row.get(0))
        .optional()?;
    let Some(revision) = revision else {
        return Ok(None);
    };
    let mut query = db.prepare_cached("SELECT listed FROM listed WHERE device = ?1 ORDER BY id")?;
    let rows = query.query_map([device.as_bytes()], |row| row.get::<_, String>(0))?;
    Ok(Some(GameList {
        revision: revision.unsigned_abs(),
        games: rows
            .map(|listed| Ok(serde_json::from_str(&listed?)?))
            .collect::<Result<_>>()?,
    }))
}

/// Takes in the list of `device`, unless it is no newer than the one here.
pub(crate) fn learn(db: &Connection, device: &PublicKey, list: &GameList) -> Result<()> {
    let Ok(revision) = i64::try_from(list.revision) else {
        warn!(%device, "a list of games with a revision that nothing can follow");
        return Ok(());
    };
    let held = revisions(db)?;
    match held.get(device) {
        Some(held) if *held >= list.revision => return Ok(()),
        None if held.len() >= DEVICES => {
            warn!(%device, "too many devices have a list of games");
            return Ok(());
        }
        _ => {}
    }
    let texts = list
        .games
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()?;
    let size: usize = texts.iter().map(String::len).sum();
    let others: i64 = db.query_row(
        "SELECT COALESCE(SUM(LENGTH(listed)), 0) FROM listed WHERE device <> ?1",
        [device.as_bytes()],
        |row| row.get(0),
    )?;
    if size > LIST_LIMIT || others.unsigned_abs() + size as u64 > LISTS_LIMIT {
        warn!(%device, games = list.games.len(), "a list of games is too long: it is left out");
        return Ok(());
    }
    db.execute("DELETE FROM lists WHERE device = ?1", [device.as_bytes()])?;
    db.execute(
        "INSERT INTO lists (device, revision) VALUES (?1, ?2)",
        params![device.as_bytes(), revision],
    )?;
    let mut insert = db.prepare_cached(
        "INSERT OR IGNORE INTO listed (device, game, version, cover, listed)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for (game, text) in list.games.iter().zip(texts) {
        insert.execute(params![
            device.as_bytes(),
            game.key.game.as_bytes(),
            game.key.version.as_bytes(),
            game.cover.as_ref().map(Digest::as_bytes),
            text
        ])?;
    }
    drop_delivered(db)
}

/// What a device says of a game.
pub(crate) fn listed(
    db: &Connection,
    device: &PublicKey,
    key: &GameKey,
) -> Result<Option<ListedGame>> {
    let listed: Option<String> = db
        .prepare_cached(
            "SELECT listed FROM listed WHERE device = ?1 AND game = ?2 AND version = ?3",
        )?
        .query_row(
            params![
                device.as_bytes(),
                key.game.as_bytes(),
                key.version.as_bytes()
            ],
            |row| row.get(0),
        )
        .optional()?;
    Ok(listed.map(|text| serde_json::from_str(&text)).transpose()?)
}

/// Forgets what the devices for which `is_gone` holds said, and what they asked for.
pub(crate) fn forget_devices(db: &Connection, is_gone: impl Fn(&PublicKey) -> bool) -> Result<()> {
    let mut query = db.prepare("SELECT device FROM lists UNION SELECT console FROM wanted")?;
    let devices = query
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<Key>>>()?;
    for Key(device) in devices.iter().filter(|Key(device)| is_gone(device)) {
        db.execute("DELETE FROM lists WHERE device = ?1", [device.as_bytes()])?;
        db.execute("DELETE FROM wanted WHERE console = ?1", [device.as_bytes()])?;
    }
    Ok(())
}

/// The revision of the service's own list, whose digest is `list`: a new one each time that it
/// is another than the last one asked about.
pub(crate) fn own_revision(db: &Connection, list: &Digest) -> Result<u64> {
    db.execute(
        "UPDATE home SET list = ?1, revision = revision + 1 WHERE list IS NOT ?1",
        [list.as_bytes()],
    )?;
    let revision: i64 = db.query_row("SELECT revision FROM home", [], |row| row.get(0))?;
    Ok(revision.unsigned_abs())
}

/// Makes the next revision of the service's own list newer than `known`, which another device
/// has of it: this `home.db` is an older copy, or a new one.
pub(crate) fn pass_own_revision(db: &Connection, known: u64) -> Result<()> {
    // A number near the last one would leave none for the changes to come.
    match i64::try_from(known) {
        Ok(known) if known < i64::MAX / 2 => {
            db.execute(
                "UPDATE home SET list = NULL, revision = ?1 WHERE revision < ?1",
                [known],
            )?;
        }
        _ => warn!(
            known,
            "a device has an impossible revision of the list of this one"
        ),
    }
    Ok(())
}

pub(crate) fn wanted(db: &Connection) -> Result<Vec<Wanted>> {
    let mut query =
        db.prepare("SELECT game, version, console FROM wanted ORDER BY game, version, console")?;
    let rows = query.query_map([], |row| {
        let Key(by) = row.get(2)?;
        Ok(Wanted {
            key: game_key(row, 0)?,
            by,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Adds what consoles wait for to what is known of it. A request ends when the list of the
/// games of its console has the game, or when the console leaves the home.
pub(crate) fn learn_wanted<'a>(
    db: &Connection,
    wanted: impl Iterator<Item = &'a Wanted>,
) -> Result<()> {
    let mut room = Room::left(
        db,
        PART_LIMIT,
        &format!("SELECT COUNT(*) * {ROW} FROM wanted"),
    )?;
    let mut insert = db.prepare_cached(
        "INSERT OR IGNORE INTO wanted (game, version, console) VALUES (?1, ?2, ?3)",
    )?;
    for Wanted { key, by } in wanted {
        if room.0 < ROW as u64 {
            warn!("too many games are waited for");
            break;
        }
        let added = insert.execute(params![
            key.game.as_bytes(),
            key.version.as_bytes(),
            by.as_bytes()
        ])?;
        room.take(ROW * added);
    }
    drop_delivered(db)
}

/// Ends the requests of the consoles that have the game by now.
fn drop_delivered(db: &Connection) -> Result<()> {
    db.execute(
        "DELETE FROM wanted WHERE EXISTS (
             SELECT 1 FROM listed WHERE device = console
                 AND listed.game = wanted.game AND listed.version = wanted.version)",
        [],
    )?;
    Ok(())
}

pub(crate) fn is_wanted(db: &Connection, key: &GameKey) -> Result<bool> {
    has_row(
        db,
        "SELECT 1 FROM wanted WHERE game = ?1 AND version = ?2",
        key,
    )
}

/// Notes that a player sends a game here; false when too many are on their way.
pub(crate) fn expect_sent(db: &Connection, key: &GameKey) -> Result<bool> {
    let added = db.execute(
        "INSERT OR IGNORE INTO sent (game, version)
         SELECT ?1, ?2 WHERE (SELECT COUNT(*) FROM sent) < ?3",
        params![key.game.as_bytes(), key.version.as_bytes(), SENT_LIMIT],
    )?;
    Ok(added > 0 || is_sent(db, key)?)
}

pub(crate) fn is_sent(db: &Connection, key: &GameKey) -> Result<bool> {
    has_row(
        db,
        "SELECT 1 FROM sent WHERE game = ?1 AND version = ?2",
        key,
    )
}

pub(crate) fn forget_sent(db: &Connection, key: &GameKey) -> Result<()> {
    db.execute(
        "DELETE FROM sent WHERE game = ?1 AND version = ?2",
        params![key.game.as_bytes(), key.version.as_bytes()],
    )?;
    Ok(())
}

fn has_row(db: &Connection, sql: &str, key: &GameKey) -> Result<bool> {
    Ok(db
        .prepare_cached(sql)?
        .exists(params![key.game.as_bytes(), key.version.as_bytes()])?)
}

/// The small covers that the list of `device` names.
pub(crate) fn covers_of_device(
    db: &Connection,
    device: &PublicKey,
) -> Result<Vec<(GameKey, Digest)>> {
    let mut query = db.prepare_cached(
        "SELECT game, version, cover FROM listed
         WHERE device = ?1 AND cover IS NOT NULL ORDER BY id",
    )?;
    let rows = query.query_map([device.as_bytes()], |row| {
        Ok((game_key(row, 0)?, Digest::from_bytes(row.get(2)?)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The small covers that the lists name for a game, and that of the service's own copy first.
pub(crate) fn covers_of_game(db: &Connection, key: &GameKey) -> Result<Vec<Digest>> {
    let mut query = db.prepare_cached(
        "SELECT cover FROM small_covers
         WHERE game = ?1 AND version = ?2 AND cover IS NOT NULL
         UNION ALL
         SELECT cover FROM listed WHERE game = ?1 AND version = ?2 AND cover IS NOT NULL",
    )?;
    let rows = query.query_map(
        params![key.game.as_bytes(), key.version.as_bytes()],
        |row| row.get(0).map(Digest::from_bytes),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every small cover that something names.
pub(crate) fn named_covers(db: &Connection) -> Result<HashSet<Digest>> {
    let mut query = db.prepare(
        "SELECT cover FROM small_covers WHERE cover IS NOT NULL
         UNION SELECT cover FROM listed WHERE cover IS NOT NULL",
    )?;
    let rows = query.query_map([], |row| row.get(0).map(Digest::from_bytes))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The small covers of the service's own games. One without is known to have none that is
/// small enough.
pub(crate) fn own_covers(db: &Connection) -> Result<HashMap<GameKey, Option<Digest>>> {
    let mut query = db.prepare_cached("SELECT game, version, cover FROM small_covers")?;
    let rows = query.query_map([], |row| {
        let cover: Option<[u8; 32]> = row.get(2)?;
        Ok((game_key(row, 0)?, cover.map(Digest::from_bytes)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn set_own_cover(db: &Connection, key: &GameKey, cover: Option<&Digest>) -> Result<()> {
    db.prepare_cached(
        "INSERT OR REPLACE INTO small_covers (game, version, cover) VALUES (?1, ?2, ?3)",
    )?
    .execute(params![
        key.game.as_bytes(),
        key.version.as_bytes(),
        cover.map(Digest::as_bytes)
    ])?;
    Ok(())
}

pub(crate) fn forget_own_cover(db: &Connection, key: &GameKey) -> Result<()> {
    db.execute(
        "DELETE FROM small_covers WHERE game = ?1 AND version = ?2",
        params![key.game.as_bytes(), key.version.as_bytes()],
    )?;
    Ok(())
}
