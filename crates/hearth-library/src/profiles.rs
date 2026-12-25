//! The player profiles of the console, rows of the library database.
//!
//! Once a console has profiles, one of them is current. Removing a profile marks its row
//! removed, which hides it, then moves its saves away, then deletes its rows, then the
//! saves; [`Library::open`](crate::Library::open) completes a removal it finds marked.

use std::time::SystemTime;

use hearth_games::{ProfileId, is_bidi_format};
use rusqlite::types::{Type, ValueRef};
use rusqlite::{Connection, Row, params};
use tracing::{error, info, warn};

use crate::database;
use crate::library::{Error, Library, Result, decoded, from_unix_seconds, lock, unix_seconds};

/// Profiles a console has at most.
pub const MAX_PROFILES: usize = 8;

/// Characters of a profile's name at most.
pub const MAX_PROFILE_NAME: usize = 16;

/// What a profile is called.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ProfileName {
    /// The player chose none: the shell shows "Profile <n>" in its language.
    Default(u32),
    Chosen(String),
}

/// A player of the console.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Profile {
    pub id: ProfileId,
    pub name: ProfileName,
    /// The name of a picture of the set Hearth ships. Empty for a profile recovered from
    /// its saves; a newer version may have stored one this version does not know.
    pub avatar: String,
    /// The name of a theme of Hearth. Empty until the player chooses one; a newer version may
    /// have stored one this version does not know.
    pub theme: String,
    pub created: SystemTime,
}

impl Library {
    /// The profiles, in the order they were created.
    pub fn profiles(&self) -> Result<Vec<Profile>> {
        Ok(listed(&self.db())?)
    }

    /// The current profile; `None` only while the console has no profile.
    pub fn current_profile(&self) -> Result<Option<Profile>> {
        // Damage can leave several marked, or none.
        let profiles = select(&self.db(), "current DESC, profiles.rowid")?;
        Ok(profiles.into_iter().next())
    }

    /// Makes a profile the current one. False when the console has no such profile.
    pub fn set_current_profile(&self, id: &ProfileId) -> Result<bool> {
        let changed = self.db().execute(
            "UPDATE profiles SET current = (id = ?1)
             WHERE EXISTS (SELECT 1 FROM profiles WHERE id = ?1 AND removed = 0)",
            [id.to_string()],
        )?;
        Ok(changed > 0)
    }

    /// Creates a profile named by default, with the first number no other default name has.
    /// The console's first profile becomes the current one.
    pub fn create_profile(&self, avatar: &str) -> Result<Profile> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        if listed(&transaction)?.len() >= MAX_PROFILES {
            return Err(Error::TooManyProfiles);
        }
        let profile = insert_profile(&transaction, ProfileId::generate(), avatar)?;
        transaction.commit()?;
        Ok(profile)
    }

    /// Gives a row to each profile that has saves or a history without one, which a lost or
    /// damaged database leaves. One whose row cannot be written waits for the next opening.
    pub(crate) fn recover_profiles(&self) -> Result<()> {
        let mut known = self.profile_ids("SELECT id FROM profiles")?;
        let mut found = self.profiles_with_saves()?;
        found.extend(
            self.profile_ids("SELECT profile FROM plays GROUP BY profile ORDER BY MIN(rowid)")?,
        );
        for id in found {
            if known.contains(&id) {
                continue;
            }
            warn!(profile = %id, "recovering a profile without a record");
            if let Err(error) = insert_profile(&self.db(), id, "") {
                error!(profile = %id, %error, "cannot recover a profile");
            }
            known.push(id);
        }
        Ok(())
    }

    /// The profile ids that `query` selects; one that does not decode is left out.
    fn profile_ids(&self, query: &str) -> Result<Vec<ProfileId>> {
        let db = self.db();
        let mut statement = db.prepare(query)?;
        let ids = statement
            .query_map([], |row| decoded(profile_id(row)))?
            .filter_map(Result::transpose)
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }

    /// Renames a profile to `name`, trimmed. False when the console has no such profile.
    pub fn rename_profile(&self, id: &ProfileId, name: &str) -> Result<bool> {
        let changed = self.db().execute(
            "UPDATE profiles SET name = ?2, number = NULL WHERE id = ?1 AND removed = 0",
            params![id.to_string(), valid_name(name)?],
        )?;
        Ok(changed == 1)
    }

    /// Changes the picture of a profile. False when the console has no such profile.
    pub fn set_avatar(&self, id: &ProfileId, avatar: &str) -> Result<bool> {
        let changed = self.db().execute(
            "UPDATE profiles SET avatar = ?2 WHERE id = ?1 AND removed = 0",
            params![id.to_string(), avatar],
        )?;
        Ok(changed == 1)
    }

    /// Changes the theme of a profile. False when the console has no such profile.
    pub fn set_theme(&self, id: &ProfileId, theme: &str) -> Result<bool> {
        let changed = self.db().execute(
            "INSERT OR REPLACE INTO themes (profile, theme)
             SELECT id, ?2 FROM profiles WHERE id = ?1 AND removed = 0",
            params![id.to_string(), theme],
        )?;
        Ok(changed == 1)
    }

    /// Removes a profile with its saves and history, which the caller makes sure no open
    /// game belongs to. If it was current, the oldest of the others becomes current. False
    /// when the console has no such profile; [`Error::LastProfile`] when it has no other.
    ///
    /// The profile is gone once its row is marked: a failure after that is logged, and the
    /// removal completed when the library next opens.
    pub fn remove_profile(&self, id: &ProfileId) -> Result<bool> {
        let _saves = lock(&self.saves_lock);
        if !self.mark_profile_removed(id)? {
            return Ok(false);
        }
        self.complete_profile_removal(id);
        Ok(true)
    }

    fn mark_profile_removed(&self, id: &ProfileId) -> Result<bool> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let marked = transaction.execute(
            "UPDATE profiles SET removed = 1, current = 0 WHERE id = ?1 AND removed = 0",
            [id.to_string()],
        )?;
        if marked == 0 {
            return Ok(false);
        }
        if listed(&transaction)?.is_empty() {
            return Err(Error::LastProfile);
        }
        transaction.commit()?;
        Ok(true)
    }

    /// Deletes what is left of a profile marked removed, which stays marked, and hidden,
    /// until the next opening if that fails.
    fn complete_profile_removal(&self, id: &ProfileId) {
        if let Err(error) = self.delete_removed_profile(id) {
            error!(profile = %id, %error, "cannot delete a removed profile's saves and history");
        }
    }

    /// Deletes the saves and the rows of a profile marked removed. The rows go once its
    /// saves are out of place, so that no crash brings the profile back.
    fn delete_removed_profile(&self, id: &ProfileId) -> Result<()> {
        let removed = self.set_aside_profile_saves(id)?;
        self.delete_profile_rows(id)?;
        if let Some(removed) = removed {
            removed.delete()?;
        }
        Ok(())
    }

    fn delete_profile_rows(&self, id: &ProfileId) -> Result<()> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        transaction.execute("DELETE FROM plays WHERE profile = ?1", [id.to_string()])?;
        transaction.execute("DELETE FROM themes WHERE profile = ?1", [id.to_string()])?;
        transaction.execute("DELETE FROM profiles WHERE id = ?1", [id.to_string()])?;
        transaction.commit()?;
        Ok(())
    }

    /// Completes the removals a crash or a failure interrupted. One that fails again does not
    /// keep the library from opening.
    /// The marks of a newer version's database, which is not checked for damage, are left to
    /// that version: they only hide the profiles.
    pub(crate) fn complete_profile_removals(&self) -> Result<()> {
        if database::is_of_newer_version(&self.db())? {
            return Ok(());
        }
        for id in self.profile_ids("SELECT id FROM profiles WHERE removed = 1")? {
            info!(profile = %id, "completing the removal of a profile");
            self.complete_profile_removal(&id);
        }
        Ok(())
    }
}

/// The profiles that are not removed, in the order they were created.
fn listed(db: &Connection) -> rusqlite::Result<Vec<Profile>> {
    // The clock can be set back between two creations; row ids only grow.
    select(db, "profiles.rowid")
}

/// The profiles that are not removed, ordered by `order`. A row whose id does not decode is
/// left out.
fn select(db: &Connection, order: &str) -> rusqlite::Result<Vec<Profile>> {
    db.prepare(&format!(
        "SELECT id, name, number, avatar, theme, created
         FROM profiles LEFT JOIN themes ON profile = id
         WHERE removed = 0 ORDER BY {order}"
    ))?
    .query_map([], |row| decoded(profile_of_row(row)))?
    .filter_map(Result::transpose)
    .collect()
}

/// Adds the row of a new profile named by default.
fn insert_profile(db: &Connection, id: ProfileId, avatar: &str) -> Result<Profile> {
    let taken: Vec<i64> = db
        .prepare("SELECT number FROM profiles WHERE removed = 0 AND number IS NOT NULL")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let number = first_free_number(&taken);
    let created = unix_seconds(SystemTime::now());
    db.execute(
        "INSERT INTO profiles (id, number, avatar, created) VALUES (?1, ?2, ?3, ?4)",
        params![id.to_string(), number, avatar, created],
    )?;
    Ok(Profile {
        id,
        name: ProfileName::Default(number),
        avatar: avatar.to_owned(),
        theme: String::new(),
        created: from_unix_seconds(created),
    })
}

/// The first number from 1 that `taken` does not hold.
fn first_free_number(taken: &[i64]) -> u32 {
    let mut number = 1;
    while taken.contains(&i64::from(number)) {
        number += 1;
    }
    number
}

/// `name` trimmed, if a profile can have it.
fn valid_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if (1..=MAX_PROFILE_NAME).contains(&name.chars().count())
        && !name.contains(|c: char| c.is_control() || is_bidi_format(c))
    {
        Ok(name)
    } else {
        Err(Error::InvalidProfileName)
    }
}

/// A profile from a row whose id decodes. Damage to the rest shows, and the player can
/// change it: a name keeps the characters that decode, a picture becomes unknown.
fn profile_of_row(row: &Row<'_>) -> rusqlite::Result<Profile> {
    let name = match row.get_ref("name")? {
        ValueRef::Text(name) => ProfileName::Chosen(String::from_utf8_lossy(name).into_owned()),
        _ => ProfileName::Default(row.get::<_, i64>("number")?.try_into().unwrap_or(u32::MAX)),
    };
    Ok(Profile {
        id: profile_id(row)?,
        name,
        avatar: decoded(row.get("avatar"))?.unwrap_or_default(),
        theme: decoded(row.get::<_, Option<String>>("theme"))?
            .flatten()
            .unwrap_or_default(),
        created: from_unix_seconds(row.get("created")?),
    })
}

/// The profile id in the first column of a row.
fn profile_id(row: &Row<'_>) -> rusqlite::Result<ProfileId> {
    row.get::<_, String>(0)?
        .parse()
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_trimmed_and_has_one_to_sixteen_characters() {
        for (name, trimmed) in [
            ("Ada", "Ada"),
            ("  Player 1\n", "Player 1"),
            ("éèêëéèêëéèêëéèêë", "éèêëéèêëéèêëéèêë"),
            ("ゼルダ", "ゼルダ"),
        ] {
            assert_eq!(valid_name(name).ok(), Some(trimmed), "{name:?}");
        }
        for name in [
            "",
            " \t\n",
            "seventeen letters",
            "a\nb",
            "a\u{7f}",
            "\u{0}",
            "a\u{202e}b",
        ] {
            assert!(
                matches!(valid_name(name), Err(Error::InvalidProfileName)),
                "{name:?}"
            );
        }
    }
}
