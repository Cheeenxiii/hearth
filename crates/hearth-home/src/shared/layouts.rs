//! The buttons that players gave to games.

use hearth_id::GameId;
use hearth_peer::Layout;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::{PART_LIMIT, ROW, Room, merged};
use crate::database::Result;

pub(crate) fn all(db: &Connection) -> Result<Vec<Layout>> {
    let mut query = db.prepare("SELECT game, buttons FROM layouts ORDER BY game")?;
    let rows = query.query_map([], |row| {
        Ok((GameId::from_digest(row.get(0)?), row.get::<_, String>(1)?))
    })?;
    rows.map(|row| {
        let (game, buttons) = row?;
        Ok(Layout {
            game,
            buttons: serde_json::from_str(&buttons)?,
        })
    })
    .collect()
}

pub(crate) fn learn(db: &Connection, layouts: &[Layout]) -> Result<()> {
    let mut room = Room::left(
        db,
        PART_LIMIT,
        &format!("SELECT COALESCE(SUM(LENGTH(buttons) + {ROW}), 0) FROM layouts"),
    )?;
    for layout in layouts {
        let held: Option<String> = db
            .prepare_cached("SELECT buttons FROM layouts WHERE game = ?1")?
            .query_row([layout.game.as_bytes()], |row| row.get(0))
            .optional()?;
        if let Some(buttons) = merged(held.as_deref(), &layout.buttons, |_, _| None)?
            && room.replace(held.as_deref(), &buttons)
        {
            db.prepare_cached("INSERT OR REPLACE INTO layouts (game, buttons) VALUES (?1, ?2)")?
                .execute(params![layout.game.as_bytes(), buttons])?;
        }
    }
    Ok(())
}
