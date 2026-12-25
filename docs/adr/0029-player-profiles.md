# 0029: Player profiles: saves in a directory per profile, play history in the library database

Status: accepted (2026-12-22), amended by [0041](0041-recipes.md) (data that several games share), [0046](0046-saves-and-profiles-across-consoles.md) (the same player on several consoles) and [0087](0087-a-theme-for-each-profile.md) (a theme for each profile)

## Context
Several people share a console. Each expects their own saves, and a home that shows what they play. On the Switch a console holds up to eight users, most games keep one save per user, and starting a game asks who plays ([Nintendo Support](https://www.nintendo.com/sg/support/switch/user/index.html)).

Until now a save was keyed by game alone (`/var/lib/hearth/saves/<game id>/`), and the library's row of a game held its favourite, play time and last play date ([0018](0018-game-library.md)). Import, the storage page and removed games' saves depend on both. No version of Hearth has been released, so the formats can still change without a migration; after the first release they change by additions only.

## Decision
- **A console always has at least one profile, and one of them is current.** The current profile is the player in front of the console: home, the library and the game pages show their history. Choosing a profile or starting a game as one makes it current. No ninth profile can be added.
- **The library owns profiles.** They are rows of `library.sqlite`, the console's one database, in `hearth-library`:

  | Table | Columns |
  |---|---|
  | `profiles` | `id`, `name` or `number`, `avatar`, `created`, `current`, `removed` |
  | `plays` | `profile`, `game`, `favourite`, `play_seconds`, `last_played`; one row per profile and game |

  The current profile is the one marked `current`, or the oldest when none is, so that no damage leaves a console without one. `plays` declares no reference to the other tables: a history outlives a damaged row of its profile or game. `games` loses its favourite and play columns; a game without a row in `plays` was never played by that profile. The recent order is never stored: it is the later of `last_played` and the date the game was added, which stays the console's, so a game just imported comes first for everyone.
- **A profile id is a random UUID.** It names directories, so it is never reused and says nothing about the player. `ProfileId` is a type of `hearth-games`, beside `GameId`.
- **A name is one to sixteen characters**, without control or bidirectional formatting characters. Two profiles may share one. The first profile is created when the shell starts on a console without one. Every new profile starts with a default name, so that no step requires typing: the library keeps its number, the first free one, and the shell shows "Profile <n>" in its language ([0030](0030-interface-translations.md)).
- **An avatar is the name of a picture that Hearth ships**, with its collection (`cubes/fox`), chosen among openly licensed ones ([assets.md](../design/assets.md)). A name this version does not know shows a neutral icon. The first profile starts with the first picture, `cubes/fox`; whoever adds another one chooses its picture.
- **Saves live under `/var/lib/hearth/saves/<profile id>/<game id>/`.** Hearth has one owner for the two upper levels, the library, which creates them durably before a game starts, each level synced in its parent, measures them and deletes them. What is inside still belongs to the engine: where [0013](0013-game-saves.md) says that the shell never reads it, the library now reads sizes and dates, never contents.
- **Engines know nothing of profiles.** `{save_dir}` is the profile's directory for the game, and it holds everything a game keeps for a player. An engine with state of its own, such as a Windows environment, keeps the player's part there and what can be rebuilt in its cache. A game sees no other profile's `{save_dir}`: its sandbox holds only the parts of `/var/lib/hearth` that the [engine manifest](../../protocols/engine-manifest.md#sandbox) binds back. What a player's own engine keeps in its `{engine_data}` is common to all profiles ([0020](0020-offline-first-and-player-engines.md)).
- **An open game always belongs to the current profile.** Changing profile while a game is open closes it first, with the confirmation of any close, as the Switch closes the game of the user it leaves. So a suspended game, its tile and its play time never belong to someone else than the player whose home shows them. The game's unit carries `HEARTH_PROFILE` beside `HEARTH_GAME`, since the unit is the only record of a running game after a shell restart; the profile is made current before its game starts, and a game found with another profile is stopped, like any game the shell cannot show.
- **Removing a game keeps every profile's save and history of it**, as before. A save whose game is gone is listed on the storage page with its profile.
- **Removing a profile deletes its saves and history**, after a confirmation. One transaction marks the row removed and, if it was current, leaves the oldest remaining profile current. Then its directory is moved to `saves/.removed/`, both parents are synced, the rows are deleted, and the directory is deleted; `Library::open` completes a removal it finds marked. A removed profile is in no list and gets no save directory. The last profile cannot be removed, nor can the profile of a game that is starting, open or closing.
- **Deleting one save**, never of a game that is starting, open or closing, moves its directory there the same way, so that a crash never leaves half a save in place. `Library::open` empties `.removed/`. The history is kept.
- **Saves or a history without a profile row** (a lost or damaged database, [0018](0018-game-library.md)) get one: `Library::open` creates a profile named by default for each such profile id, even past eight, before the shell creates a first profile. Save directories come first, in the order they were created: with the whole database lost, that is the only trace of who was "Profile 1", and it is a guess when the second player saved first. An interrupted recovery goes on at the next opening. Any other entry among the saves is left in place and logged.
- **Damage to the database deletes no save.** An index of the removed profiles lets SQLite's integrity check notice a mark that damage made up, and the new database marks none removed: a removal that damage undoes can be asked for again. A profile whose own row is lost comes back under a default name if it has saves or a history. A damaged id in a history can give that history to a profile nobody created, which the player can remove.
- **Settings stay the console's.** Picture, sound, language and controllers do not depend on the profile; the theme alone does ([0087](0087-a-theme-for-each-profile.md)). Profiles carry no password: they separate histories, they do not protect them.

## Alternatives rejected
- **`saves/<game id>/<profile id>/`**: removing or, later, copying a profile would touch every game's directory.
- **A database or a settings file per profile**: a second writer of play history, and no transaction across a change of profile and its history.
- **The profile's name or a counter as directory name**: names change, and a counter restarts with a lost database and hands one player's saves to another.
- **The current profile in `settings.toml`**: it would refer to a row of another file, and removing a profile could not update both at once.
- **No current profile, asking at every launch only**, as on the Switch: its home appears to show the same row to every user (unverified), whereas each player's own order, favourites and play time need to know whose home it is.
- **Keeping a game suspended across a change of profile**: its tile on another player's home would either resume someone else's save or need a dialog to say whose it is.
- **A system account per profile**: games are already isolated from each other's saves by their sandbox, and accounts need privileged code ([0008](0008-no-in-house-privileged-code.md)).
- **Saves shared by all profiles for some games**: no engine tells Hearth which games would want it, and a setting per game would have to explain it.

## Consequences
- The functions of `hearth-library` that read or write a game's history take a profile. A `Game` says nothing of who played it, so an import and the list of games know no profile. The shell keeps the games and, beside them, the current profile's history by game id, which it reads again when the profile changes.
- The first launch of a game by a second profile starts it from nothing.
- The storage page gets its numbers from the library: the size of each save, its game's last known title, its profile and whether the game is installed.
- Two players who take turns on the console close the game between turns.
- [content.md](../design/content.md) and the [engine manifest](../../protocols/engine-manifest.md) change with the data layer: saves are kept by profile and game, the library creates `{save_dir}`, a unit carries `HEARTH_PROFILE`, and the storage page names the profile of a save whose game is gone.
- Development consoles lose sight of the saves and play time they had: nothing converts them.

## What would change it
Games that need one save for all players; a need to protect a profile from the others; profiles that move between consoles, which would need an export format.
