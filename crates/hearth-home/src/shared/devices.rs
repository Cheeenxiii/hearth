//! The list of the devices of the home. hearth-peer says what it means and how two are
//! merged; the rows are what it stores.

use hearth_peer::{PublicKey, Statement, Statements};
use rusqlite::{Connection, params};

use crate::database::Result;

/// The console that the service was paired with first.
pub(crate) fn anchor(db: &Connection) -> Result<Option<PublicKey>> {
    let anchor: Option<[u8; 32]> = db.query_row("SELECT anchor FROM home", [], |row| row.get(0))?;
    Ok(anchor.map(PublicKey::from_bytes))
}

pub(crate) fn set_anchor(db: &Connection, console: &PublicKey) -> Result<()> {
    db.execute("UPDATE home SET anchor = ?1", [console.as_bytes()])?;
    Ok(())
}

pub(crate) fn statements(db: &Connection) -> Result<Statements> {
    let mut statements = Statements::default();
    let mut query = db.prepare("SELECT is_removal, statement FROM statements ORDER BY id")?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        let statement: Statement = serde_json::from_str(&row.get::<_, String>(1)?)?;
        if row.get(0)? {
            statements.removals.push(statement);
        } else {
            statements.entries.push(statement);
        }
    }
    Ok(statements)
}

/// Puts `statements` in the place of all those stored, which they hold too.
pub(crate) fn set_statements(db: &Connection, statements: &Statements) -> Result<()> {
    db.execute("DELETE FROM statements", [])?;
    let mut insert =
        db.prepare("INSERT INTO statements (is_removal, statement) VALUES (?1, ?2)")?;
    let entries = statements.entries.iter().map(|entry| (false, entry));
    let removals = statements.removals.iter().map(|removal| (true, removal));
    for (is_removal, statement) in entries.chain(removals) {
        insert.execute(params![is_removal, serde_json::to_string(statement)?])?;
    }
    Ok(())
}
