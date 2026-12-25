//! The record of achievements: the lists of the games, the accounts of the profiles, and what
//! each profile unlocked ([ADR 0090](../../../docs/adr/0090-achievements.md)).
//!
//! A list is kept by the digest that the service knows a game by, so that two versions of a
//! game with the same one share it. An unlock belongs to a profile and to the account it was
//! made with: what is read is always that of the account the profile is signed in with, and
//! a profile without one has no achievements. What the service says is bounded and cleaned
//! before it is kept.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use hearth_achievements::talk::{self, SignedIn};
use hearth_achievements::watch::{WatchList, Watched};
use hearth_games::{GameId, ProfileId};
use rusqlite::{Connection, OptionalExtension, Row, Statement, named_params, params};
use tracing::{error, warn};

use crate::database;
use crate::library::{
    Error, Game, IN_LIBRARY, Library, Result, decoded, from_unix_seconds, unix_seconds,
};
use crate::title::{sanitize, sanitize_text};

/// Achievements kept of a list at most.
const ACHIEVEMENT_LIMIT: usize = 2_000;

/// Longest description kept, in characters.
const DESCRIPTION_LIMIT: usize = 500;

/// Longest condition kept, in bytes. A longer one is never cut: its achievement is shown, and
/// not watched.
const CONDITION_LIMIT: usize = 64 * 1024;

/// Longest digest, name of a picture and name of an account, in bytes.
const NAME_LIMIT: usize = 64;

/// Longest token, in bytes.
const TOKEN_LIMIT: usize = 1024;

/// The account of a profile.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AchievementAccount {
    /// The name that tells it from another account.
    pub user: String,
    /// The name to show.
    pub name: String,
    /// What to talk to the service with. None once the service refused it: the player has to
    /// sign in again.
    pub access: Option<talk::Account>,
}

/// An achievement of a game, as a profile has it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Achievement {
    pub id: u32,
    /// Its place in the order of the service, from 0.
    pub position: u32,
    pub title: String,
    pub description: String,
    pub points: u32,
    /// The name of its picture, which is a plain file name.
    pub picture: Option<String>,
    pub state: AchievementState,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AchievementState {
    Locked(Option<AchievementProgress>),
    /// When, by the console's clock; None for one unlocked on another machine.
    Unlocked(Option<SystemTime>),
}

/// How far a player is in an achievement that counts something.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AchievementProgress {
    pub value: u32,
    pub target: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct AchievementCount {
    pub unlocked: u32,
    pub total: u32,
}

impl Library {
    /// The account of a profile, if it has one.
    pub fn achievement_account(&self, profile: &ProfileId) -> Result<Option<AchievementAccount>> {
        account(&self.db(), profile)
    }

    /// Signs a profile in. Every list is to be fetched again; with another account than
    /// before, the profile has none until then. False when the console has no such profile.
    pub fn sign_in_achievements(&self, profile: &ProfileId, account: &SignedIn) -> Result<bool> {
        let SignedIn { user, name, token } = account;
        if !is_line(user, NAME_LIMIT) || !is_line(token, TOKEN_LIMIT) {
            return Err(Error::InvalidAccount);
        }
        let name = match sanitize_text(name, NAME_LIMIT) {
            name if name.is_empty() => user.clone(),
            name => name,
        };
        let mut db = self.db();
        let transaction = db.transaction()?;
        let id = profile.to_string();
        if signed_in_user(&transaction, profile)?.as_ref() == Some(user) {
            transaction.execute(
                "UPDATE achievement_lists SET fetched = NULL WHERE profile = ?1",
                [&id],
            )?;
        } else {
            transaction.execute("DELETE FROM achievement_lists WHERE profile = ?1", [&id])?;
        }
        let written = transaction.execute(
            "INSERT INTO achievement_accounts (profile, user, name, token)
             SELECT id, ?2, ?3, ?4 FROM profiles WHERE id = ?1 AND removed = 0
             ON CONFLICT (profile) DO UPDATE SET user = ?2, name = ?3, token = ?4",
            params![id, user, name, token],
        )?;
        transaction.commit()?;
        Ok(written == 1)
    }

    /// Signs a profile out. Its unlocks stay, and wait for the same account. False when it
    /// has no account.
    pub fn sign_out_achievements(&self, profile: &ProfileId) -> Result<bool> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let deleted = delete_account(&transaction, profile)?;
        transaction.commit()?;
        Ok(deleted)
    }

    /// Records that the service refused `access`, which the profile then has to replace by
    /// signing in again. False when the profile no longer uses it.
    pub fn refuse_achievement_access(
        &self,
        profile: &ProfileId,
        access: &talk::Account,
    ) -> Result<bool> {
        let talk::Account::Token { user, token } = access else {
            return Ok(false);
        };
        let changed = self.db().execute(
            "UPDATE achievement_accounts SET token = NULL
             WHERE profile = ?1 AND user = ?2 AND token = ?3",
            params![profile.to_string(), user, token],
        )?;
        Ok(changed == 1)
    }

    /// The games whose digest was not computed yet, or whose files changed since, but for
    /// those of a drive that is away.
    pub fn games_without_achievement_digest(&self) -> Result<Vec<Game>> {
        let mut games = self.games_where("id NOT IN (SELECT game FROM achievement_digests)")?;
        games.retain(|game| game.files.is_some());
        Ok(games)
    }

    /// Records the digest by which the service knows a game, None when it can have none.
    /// False when the library never had the game.
    pub fn set_achievement_digest(&self, game: &GameId, digest: Option<&str>) -> Result<bool> {
        if digest.is_some_and(|digest| !is_digest(digest)) {
            return Err(Error::InvalidDigest);
        }
        let written = self.db().execute(
            "INSERT INTO achievement_digests (game, digest)
             SELECT id, ?2 FROM games WHERE id = ?1
             ON CONFLICT (game) DO UPDATE SET digest = excluded.digest",
            params![game.to_string(), digest],
        )?;
        Ok(written == 1)
    }

    /// The digest by which the service knows a game; None when it can have none, or when it
    /// was not computed yet.
    pub fn achievement_digest(&self, game: &GameId) -> Result<Option<String>> {
        Ok(self
            .db()
            .query_row(
                "SELECT digest FROM achievement_digests WHERE game = ?1",
                [game.to_string()],
                |row| decoded(row.get(0)),
            )
            .optional()?
            .flatten()
            .flatten())
    }

    /// The digests of the games of the library whose list a profile has to ask for: those it
    /// never got, then those it got more than `max_age` before `now`, or after it, which a
    /// clock set back leaves. The games last played or added come first in both. Empty for a
    /// profile without an account.
    pub fn achievement_lists_to_fetch(
        &self,
        profile: &ProfileId,
        now: SystemTime,
        max_age: Duration,
    ) -> Result<Vec<String>> {
        let now = unix_seconds(now);
        let max_age = i64::try_from(max_age.as_secs()).unwrap_or(i64::MAX);
        let db = self.db();
        if signed_in_user(&db, profile)?.is_none() {
            return Ok(Vec::new());
        }
        let mut statement = db.prepare(&format!(
            "SELECT known.digest
             FROM achievement_digests AS known
             JOIN games ON games.id = known.game
             LEFT JOIN plays ON plays.profile = :profile AND plays.game = known.game
             LEFT JOIN achievement_lists AS list
                 ON list.profile = :profile AND list.digest = known.digest
             WHERE known.digest IS NOT NULL AND {IN_LIBRARY}
                 AND (fetched IS NULL OR fetched < :before OR fetched > :now)
             GROUP BY known.digest
             ORDER BY fetched IS NOT NULL, {LAST_USED} DESC, known.digest"
        ))?;
        strings(
            &mut statement,
            named_params! {
                ":profile": profile.to_string(),
                ":before": now.saturating_sub(max_age),
                ":now": now,
            },
        )
    }

    /// Keeps what the service answered at `now` for a game, asked for with the account
    /// `user`: its list takes the place of the last one, and what the account unlocked on
    /// other machines joins what the profile did here. An unlock is never taken back, even
    /// that of an achievement that left the list, which shows again if it returns.
    ///
    /// False, and nothing changes, when the profile no longer has that account or no game
    /// has that digest.
    pub fn store_achievements(
        &self,
        profile: &ProfileId,
        user: &str,
        game: &talk::Game,
        now: SystemTime,
    ) -> Result<bool> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let is_known: bool = transaction.query_row(
            "SELECT EXISTS (SELECT 1 FROM achievement_digests WHERE digest = ?1)",
            [&game.digest],
            |row| row.get(0),
        )?;
        if !is_known || signed_in_user(&transaction, profile)?.as_deref() != Some(user) {
            return Ok(false);
        }
        replace_list(&transaction, game)?;
        let id = profile.to_string();
        transaction.execute(
            "INSERT INTO achievement_lists (profile, digest, fetched) VALUES (?1, ?2, ?3)
             ON CONFLICT (profile, digest) DO UPDATE SET fetched = excluded.fetched",
            params![id, game.digest, unix_seconds(now)],
        )?;
        {
            let mut unlock = transaction.prepare(
                "INSERT INTO achievement_unlocks (profile, user, achievement, digest)
                 SELECT ?1, ?2, id, digest FROM achievements WHERE digest = ?3 AND id = ?4
                 ON CONFLICT DO UPDATE SET waiting = 0",
            )?;
            for achievement in game.unlocked.iter().collect::<HashSet<_>>() {
                unlock.execute(params![id, user, game.digest, achievement])?;
            }
        }
        transaction.commit()?;
        Ok(true)
    }

    /// What the engine of a game has to watch for a profile: the achievements it has not
    /// unlocked. None when there is nothing to watch.
    pub fn achievements_to_watch(
        &self,
        profile: &ProfileId,
        game: &GameId,
    ) -> Result<Option<WatchList>> {
        let db = self.db();
        let Some(user) = signed_in_user(&db, profile)? else {
            return Ok(None);
        };
        let mut statement = db.prepare(
            "SELECT condition.achievement, condition
             FROM achievement_digests AS known
             JOIN achievement_lists AS list
                 ON list.profile = :profile AND list.digest = known.digest
             JOIN achievements ON achievements.digest = known.digest
             JOIN achievement_conditions AS condition
                 ON condition.digest = known.digest AND condition.achievement = achievements.id
             WHERE known.game = :game AND NOT EXISTS (
                 SELECT 1 FROM achievement_unlocks AS done
                 WHERE done.profile = :profile AND user = :user
                     AND done.achievement = achievements.id)
             ORDER BY position",
        )?;
        let watched = rows(
            &mut statement,
            named_params! {
                ":profile": profile.to_string(), ":user": user, ":game": game.to_string()
            },
            |row| {
                Ok(Watched {
                    id: row.get(0)?,
                    condition: row.get(1)?,
                })
            },
        )?;
        Ok((!watched.is_empty()).then(|| WatchList::new(watched)))
    }

    /// Records what a profile unlocked in a game that was started with the account `user`:
    /// the ids and the times that `Unlocked` of `org.hearth.Game1` gives. Returns those that
    /// were not recorded yet, to tell the player; none once the profile left the account. An
    /// id that is not in the list of the game is left out.
    pub fn record_unlocks(
        &self,
        profile: &ProfileId,
        user: &str,
        game: &GameId,
        unlocked: &[(u32, u64)],
    ) -> Result<Vec<Achievement>> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        let id = profile.to_string();
        let mut new = HashSet::new();
        {
            let mut unlock = transaction.prepare(
                "INSERT INTO achievement_unlocks
                     (profile, user, achievement, digest, at, waiting)
                 SELECT profiles.id, ?2, achievements.id, achievements.digest, ?5, 1
                 FROM profiles, achievement_digests AS known
                 JOIN achievements ON achievements.digest = known.digest
                 WHERE profiles.id = ?1 AND removed = 0 AND known.game = ?3
                     AND achievements.id = ?4
                 ON CONFLICT DO NOTHING",
            )?;
            for (achievement, at) in unlocked {
                let at = i64::try_from(*at).unwrap_or(i64::MAX);
                let written =
                    unlock.execute(params![id, user, game.to_string(), achievement, at])?;
                if written == 1 {
                    new.insert(*achievement);
                }
            }
        }
        let mut achievements = Vec::new();
        if !new.is_empty() {
            achievements = shown(&transaction, profile, user, game)?;
            achievements.retain(|achievement| new.contains(&achievement.id));
        }
        transaction.commit()?;
        Ok(achievements)
    }

    /// Records how far a profile is in a game that was started with the account `user`: the
    /// ids, counts and targets that `Progress` of `org.hearth.Game1` gives. An achievement
    /// that is not among them keeps its progress: a game that has not loaded its save yet
    /// counts nothing.
    pub fn record_achievement_progress(
        &self,
        profile: &ProfileId,
        user: &str,
        game: &GameId,
        progress: &[(u32, u32, u32)],
    ) -> Result<()> {
        let mut db = self.db();
        let transaction = db.transaction()?;
        {
            let mut write = transaction.prepare(
                "INSERT INTO achievement_progress (profile, user, achievement, value, target)
                 SELECT profiles.id, ?2, achievements.id, ?5, ?6
                 FROM profiles, achievement_digests AS known
                 JOIN achievements ON achievements.digest = known.digest
                 WHERE profiles.id = ?1 AND removed = 0 AND known.game = ?3
                     AND achievements.id = ?4
                 ON CONFLICT DO UPDATE SET value = excluded.value, target = excluded.target",
            )?;
            for (achievement, value, target) in progress {
                write.execute(params![
                    profile.to_string(),
                    user,
                    game.to_string(),
                    achievement,
                    value.min(target),
                    target
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// What a profile unlocked with its account and the service does not have, oldest first
    /// in the order of the play, whatever the clock said.
    pub fn unlocks_to_send(&self, profile: &ProfileId) -> Result<Vec<talk::Unlock>> {
        let db = self.db();
        let Some(user) = signed_in_user(&db, profile)? else {
            return Ok(Vec::new());
        };
        let mut statement = db.prepare(
            "SELECT achievement, digest, at FROM achievement_unlocks
             WHERE profile = ?1 AND user = ?2 AND waiting <> 0 ORDER BY rowid",
        )?;
        rows(&mut statement, params![profile.to_string(), user], |row| {
            Ok(talk::Unlock {
                achievement: row.get(0)?,
                game: row.get(1)?,
                at: row.get::<_, i64>(2)?.try_into().unwrap_or(0),
            })
        })
    }

    /// Records that nothing is left to send of an unlock made with the account `user`: the
    /// service has it, or will never take it. The profile keeps it either way.
    pub fn unlock_sent(&self, profile: &ProfileId, user: &str, achievement: u32) -> Result<()> {
        self.db().execute(
            "UPDATE achievement_unlocks SET waiting = 0
             WHERE profile = ?1 AND user = ?2 AND achievement = ?3",
            params![profile.to_string(), user, achievement],
        )?;
        Ok(())
    }

    /// The names of the pictures that the lists of a profile need for the games of the
    /// library and that `dir` does not hold as `<name>.png`, those of the games last played
    /// or added first.
    pub fn missing_achievement_pictures(
        &self,
        profile: &ProfileId,
        dir: &Path,
    ) -> Result<Vec<String>> {
        let present = names_in(dir)?;
        let db = self.db();
        let mut statement = db.prepare(&format!(
            "SELECT picture
             FROM achievement_accounts AS account
             JOIN achievement_lists AS list ON list.profile = account.profile
             JOIN achievement_digests AS known ON known.digest = list.digest
             JOIN games ON games.id = known.game
             JOIN achievements ON achievements.digest = known.digest
             LEFT JOIN plays ON plays.profile = account.profile AND plays.game = known.game
             WHERE account.profile = ?1 AND picture IS NOT NULL AND {IN_LIBRARY}
             GROUP BY picture
             ORDER BY {LAST_USED} DESC, known.digest, position"
        ))?;
        let mut pictures = strings(&mut statement, [profile.to_string()])?;
        pictures.retain(|name| !present.contains(&format!("{name}.png")));
        Ok(pictures)
    }

    /// The achievements of a game as a profile has them, in the order of the service. Empty
    /// for a profile without an account.
    pub fn achievements(&self, profile: &ProfileId, game: &GameId) -> Result<Vec<Achievement>> {
        let db = self.db();
        match signed_in_user(&db, profile)? {
            Some(user) => shown(&db, profile, &user, game),
            None => Ok(Vec::new()),
        }
    }

    /// How many achievements each game of the library has, and how many of them a profile
    /// unlocked. A game without any is left out.
    pub fn achievement_counts(
        &self,
        profile: &ProfileId,
    ) -> Result<HashMap<GameId, AchievementCount>> {
        let db = self.db();
        let Some(user) = signed_in_user(&db, profile)? else {
            return Ok(HashMap::new());
        };
        let mut statement = db.prepare(&format!(
            "SELECT COUNT(done.achievement), COUNT(*), known.game
             FROM achievement_lists AS list
             JOIN achievement_digests AS known ON known.digest = list.digest
             JOIN games ON games.id = known.game
             JOIN achievements ON achievements.digest = known.digest
             LEFT JOIN achievement_unlocks AS done ON done.profile = list.profile
                 AND user = ?2 AND done.achievement = achievements.id
             WHERE list.profile = ?1 AND {IN_LIBRARY}
             GROUP BY known.game"
        ))?;
        let counts = rows(&mut statement, params![profile.to_string(), user], |row| {
            Ok((row.get::<_, String>(2)?, count_of_row(row)?))
        })?;
        Ok(counts
            .into_iter()
            .filter_map(|(game, count)| Some((game.parse().ok()?, count)))
            .collect())
    }

    /// How many achievements a game has, and how many of them a profile unlocked.
    pub fn achievement_count(
        &self,
        profile: &ProfileId,
        game: &GameId,
    ) -> Result<AchievementCount> {
        let achievements = self.achievements(profile, game)?;
        let unlocked = achievements
            .iter()
            .filter(|achievement| matches!(achievement.state, AchievementState::Unlocked(_)))
            .count();
        Ok(AchievementCount {
            unlocked: u32::try_from(unlocked).unwrap_or(u32::MAX),
            total: u32::try_from(achievements.len()).unwrap_or(u32::MAX),
        })
    }

    /// The same for all the games of a profile: those of the library, and those removed from
    /// it in which the profile unlocked something. An achievement that several games share
    /// counts once.
    pub fn profile_achievement_count(&self, profile: &ProfileId) -> Result<AchievementCount> {
        let db = self.db();
        let Some(user) = signed_in_user(&db, profile)? else {
            return Ok(AchievementCount::default());
        };
        Ok(db.query_row(
            &format!(
                "WITH counted AS (
                     SELECT digest FROM achievement_lists WHERE profile = :profile
                     INTERSECT SELECT * FROM (
                         SELECT digest FROM achievement_digests JOIN games ON id = game
                         WHERE {IN_LIBRARY}
                         UNION SELECT achievements.digest FROM achievement_unlocks
                         JOIN achievements ON id = achievement
                         WHERE profile = :profile AND user = :user))
                 SELECT COUNT(achievement), COUNT(*)
                 FROM (SELECT DISTINCT id FROM achievements
                       WHERE digest IN (SELECT digest FROM counted))
                 LEFT JOIN achievement_unlocks
                     ON profile = :profile AND user = :user AND achievement = id"
            ),
            named_params! { ":profile": profile.to_string(), ":user": user },
            count_of_row,
        )?)
    }

    /// Deletes the accounts and the unlocks of profiles that are not on the console, which an
    /// earlier version leaves when it removes one. Those of a profile that could not be
    /// recovered yet stay. A failure is logged and does not keep the library from opening.
    /// The database of a newer version is left to it.
    pub(crate) fn delete_stray_achievements(&self) -> Result<()> {
        let mut db = self.db();
        if database::is_of_newer_version(&db)? {
            return Ok(());
        }
        let mut delete = || -> Result<()> {
            let transaction = db.transaction()?;
            for table in PROFILE_TABLES {
                transaction.execute(
                    &format!(
                        "DELETE FROM {table} WHERE profile NOT IN
                             (SELECT id FROM profiles UNION SELECT profile FROM plays)"
                    ),
                    [],
                )?;
            }
            delete_unused_conditions(&transaction)?;
            Ok(transaction.commit()?)
        };
        if let Err(error) = delete() {
            error!(%error, "cannot delete the achievements of removed profiles");
        }
        Ok(())
    }
}

/// The tables with rows of a profile.
const PROFILE_TABLES: [&str; 4] = [
    "achievement_accounts",
    "achievement_lists",
    "achievement_unlocks",
    "achievement_progress",
];

/// When the games of a group were last played or added.
const LAST_USED: &str = "MAX(MAX(added, IFNULL(last_played, 0)))";

/// Deletes all that is recorded of a profile.
pub(crate) fn delete_profile(db: &Connection, profile: &ProfileId) -> rusqlite::Result<()> {
    for table in PROFILE_TABLES {
        db.execute(
            &format!("DELETE FROM {table} WHERE profile = ?1"),
            [profile.to_string()],
        )?;
    }
    delete_unused_conditions(db)
}

/// Deletes the account of a profile, and which lists it got. False when it had no account.
fn delete_account(db: &Connection, profile: &ProfileId) -> rusqlite::Result<bool> {
    let id = profile.to_string();
    let deleted = db.execute("DELETE FROM achievement_accounts WHERE profile = ?1", [&id])?;
    db.execute("DELETE FROM achievement_lists WHERE profile = ?1", [&id])?;
    delete_unused_conditions(db)?;
    Ok(deleted == 1)
}

/// Deletes the conditions once no profile has an account: the service gives them to a player
/// who is signed in.
fn delete_unused_conditions(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM achievement_conditions
         WHERE NOT EXISTS (SELECT 1 FROM achievement_accounts)",
        [],
    )?;
    Ok(())
}

fn account(db: &Connection, profile: &ProfileId) -> Result<Option<AchievementAccount>> {
    Ok(db
        .query_row(
            "SELECT user, achievement_accounts.name, token
             FROM achievement_accounts JOIN profiles ON id = profile
             WHERE profile = ?1 AND removed = 0",
            [profile.to_string()],
            |row| {
                decoded(row.get::<_, String>(0).and_then(|user| {
                    let token = decoded(row.get::<_, Option<String>>(2))?.flatten();
                    Ok(AchievementAccount {
                        name: decoded(row.get(1))?.unwrap_or_else(|| user.clone()),
                        access: token.map(|token| talk::Account::Token {
                            user: user.clone(),
                            token,
                        }),
                        user,
                    })
                }))
            },
        )
        .optional()?
        .flatten())
}

/// The account a profile is signed in with, its token refused or not.
fn signed_in_user(db: &Connection, profile: &ProfileId) -> Result<Option<String>> {
    Ok(account(db, profile)?.map(|account| account.user))
}

/// Writes the list of a game in the place of the one it had.
fn replace_list(db: &Connection, game: &talk::Game) -> Result<()> {
    let digest = &game.digest;
    db.execute(
        "DELETE FROM achievement_conditions WHERE digest = ?1",
        [digest],
    )?;
    db.execute("DELETE FROM achievements WHERE digest = ?1", [digest])?;
    if game.achievements.len() > ACHIEVEMENT_LIMIT {
        warn!(
            digest,
            achievements = game.achievements.len(),
            "list of achievements cut"
        );
    }
    let mut insert = db.prepare(
        "INSERT INTO achievements (digest, id, position, title, description, points, picture)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT DO NOTHING",
    )?;
    let mut insert_condition = db.prepare(
        "INSERT INTO achievement_conditions (digest, achievement, condition)
         VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
    )?;
    let listed = game.achievements.iter().take(ACHIEVEMENT_LIMIT);
    for (position, achievement) in (0u32..).zip(listed) {
        let talk::Achievement {
            id,
            title,
            description,
            points,
            condition,
            picture,
        } = achievement;
        let is_new = *id != 0
            && insert.execute(params![
                digest,
                id,
                position,
                sanitize(title),
                sanitize_text(description, DESCRIPTION_LIMIT),
                points,
                is_file_name(picture).then_some(picture),
            ])? == 1;
        if !is_new {
            warn!(digest, id, "achievement without an id of its own left out");
            continue;
        }
        if is_line(condition, CONDITION_LIMIT) {
            insert_condition.execute(params![digest, id, condition])?;
        } else {
            warn!(digest, id, "condition that cannot be watched left out");
        }
    }
    Ok(())
}

/// The achievements of a game as a profile has them with the account `user`, in the order of
/// the service.
fn shown(
    db: &Connection,
    profile: &ProfileId,
    user: &str,
    game: &GameId,
) -> Result<Vec<Achievement>> {
    let mut statement = db.prepare(
        "SELECT achievements.id, position, title, description, points, picture,
             done.achievement IS NOT NULL AS is_unlocked, at, value, target
         FROM achievement_digests AS known
         JOIN achievement_lists AS list
             ON list.profile = :profile AND list.digest = known.digest
         JOIN achievements ON achievements.digest = known.digest
         LEFT JOIN achievement_unlocks AS done
             ON done.profile = :profile AND done.user = :user
                 AND done.achievement = achievements.id
         LEFT JOIN achievement_progress AS progress
             ON progress.profile = :profile AND progress.user = :user
                 AND progress.achievement = achievements.id
         WHERE known.game = :game ORDER BY position",
    )?;
    rows(
        &mut statement,
        named_params! {
            ":profile": profile.to_string(), ":user": user, ":game": game.to_string()
        },
        achievement_of_row,
    )
}

fn achievement_of_row(row: &Row<'_>) -> rusqlite::Result<Achievement> {
    let state = if row.get("is_unlocked")? {
        let at: Option<i64> = decoded(row.get("at"))?.flatten();
        AchievementState::Unlocked(at.map(from_unix_seconds))
    } else {
        let value: Option<u32> = decoded(row.get("value"))?.flatten();
        let target: Option<u32> = decoded(row.get("target"))?.flatten();
        AchievementState::Locked(
            value
                .zip(target)
                .map(|(value, target)| AchievementProgress { value, target }),
        )
    };
    Ok(Achievement {
        id: row.get("id")?,
        position: row.get("position")?,
        title: row.get("title")?,
        description: row.get("description")?,
        points: row.get("points")?,
        picture: row
            .get::<_, Option<String>>("picture")?
            .filter(|name| is_file_name(name)),
        state,
    })
}

/// The counts in the first two columns of a row.
fn count_of_row(row: &Row<'_>) -> rusqlite::Result<AchievementCount> {
    Ok(AchievementCount {
        unlocked: row.get(0)?,
        total: row.get(1)?,
    })
}

/// What `read` makes of each row; one that does not decode is left out.
fn rows<T>(
    statement: &mut Statement<'_>,
    params: impl rusqlite::Params,
    read: impl Fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(statement
        .query_map(params, |row| decoded(read(row)))?
        .filter_map(rusqlite::Result::transpose)
        .collect::<rusqlite::Result<_>>()?)
}

/// The texts in the first column.
fn strings(statement: &mut Statement<'_>, params: impl rusqlite::Params) -> Result<Vec<String>> {
    rows(statement, params, |row| row.get(0))
}

/// The names of the files in `dir`; none when it does not exist.
fn names_in(dir: &Path) -> io::Result<HashSet<String>> {
    let entries = match fs::read_dir(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HashSet::new()),
        entries => entries?,
    };
    entries
        .map(|entry| Ok(entry?.file_name().into_string().ok()))
        .filter_map(io::Result::transpose)
        .collect()
}

fn is_digest(digest: &str) -> bool {
    (1..=NAME_LIMIT).contains(&digest.len())
        && digest.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// Whether `name` can name a file, in a directory or in an address.
fn is_file_name(name: &str) -> bool {
    (1..=NAME_LIMIT).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// Whether `text` is a line of 1 to `limit` bytes.
fn is_line(text: &str, limit: usize) -> bool {
    (1..=limit).contains(&text.len()) && !text.contains(char::is_control)
}
