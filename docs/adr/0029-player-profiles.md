# 0029: Player profiles: saves in a directory per profile, play history in the library database

Status: accepted (2026-12-22)

## Context
Several people share a console. Each expects their own saves, and a home that shows what they play. On the Switch a console holds up to eight users, most games keep one save per user, and starting a game asks who plays ([Nintendo Support](https://www.nintendo.com/sg/support/switch/user/index.html)).

Until now a save was keyed by game alone (`/var/lib/hearth/saves/<game id>/`), and the library's row of a game held its favourite, play time and last play date ([0018](0018-game-library.md)). Import, the storage page and removed games' saves depend on both. No version of Hearth has been released, so the formats can still change without a migration; after the first release they change by additions only.

## Decision
- **A console always has at least one profile, and one of them is current.** The current profile is the player in front of the console: home, the library and the game pages show their history. Choosing a profile, starting a game as one, or resuming a game makes that profile current. A console has at most eight.
- **The library owns profiles.** They are rows of `library.sqlite`, the console's one database, in `hearth-library`:

  | Table | Columns |
  |---|---|
  | `profiles` | `id`, `name`, `avatar`, `created`, `current`, `removed` |
  | `plays` | `profile`, `game`, `favourite`, `play_seconds`, `last_played`; one row per profile and game |

  A unique index allows one current profile. `games` loses its favourite and play columns; a game without a row in `plays` was never played by that profile. The recent order is derived from `last_played`, never stored, and the date a game was added stays the console's, so a game just imported comes first for everyone.
- **A profile id is a random UUID.** It names directories, so it is never reused and says nothing about the player. `ProfileId` is a type of `hearth-games`, beside `GameId`.
- **A name is one to sixteen characters.** The first profile is created when the shell starts on a console without one, and like any new profile it starts with the name "Player <n>", so that no step requires typing.
- **An avatar is the name of a picture of the set Hearth ships**, chosen from an openly licensed one ([assets.md](../design/assets.md)). A name this version does not know shows a neutral icon.
- **Saves live under `/var/lib/hearth/saves/<profile id>/<game id>/`.** Hearth has one owner for the two upper levels, the library, which creates, measures and deletes these directories. What is inside still belongs to the engine ([0013](0013-game-saves.md)): the library reads sizes and dates there, never contents.
- **Engines know nothing of profiles.** `{save_dir}` is the profile's directory for the game, and it holds everything a game keeps for a player. An engine with state of its own, such as a Windows environment, keeps the player's part there and what can be rebuilt in its cache. A game sees no other profile's saves, as `/var/lib/hearth` is empty in its sandbox but for that directory.
- **A running game belongs to the profile that started it.** Its unit carries `HEARTH_PROFILE` beside `HEARTH_GAME`, since the unit is the only record of a running game after a shell restart. Its play time goes to that profile, even if another one became current while the game was suspended.
- **Removing a game keeps every profile's save and history of it**, as before. A save whose game is gone is listed on the storage page with its profile.
- **Removing a profile deletes its saves and history**, after a confirmation. The row is marked removed first, then the directory is deleted, then the rows. `Library::open` completes a removal it finds marked. The last profile cannot be removed, nor can the profile of an open game. Deleting one save moves its directory to `saves/.removed/` before deleting it, so that a crash never leaves half a save in place.
- **A save directory without a profile row** (a lost database) is left in place and logged, never deleted, as a game directory without a row is.
- **Settings stay the console's.** Picture, sound, language and controllers do not depend on the profile. Profiles carry no password: they separate histories, they do not protect them.

## Alternatives rejected
- **`saves/<game id>/<profile id>/`**: removing or, later, copying a profile would touch every game's directory.
- **A database or a settings file per profile**: a second writer of play history, and no transaction across a change of profile and its history.
- **The profile's name or a counter as directory name**: names change, and a counter restarts with a lost database and hands one player's saves to another.
- **The current profile in `settings.toml`**: it would refer to a row of another file, and removing a profile could not update both at once.
- **No current profile, asking at every launch only**, as on the Switch: its home appears to show the same row to every user (unverified), whereas each player's own order, favourites and play time need to know whose home it is.
- **A system account per profile**: games are already isolated from each other's saves by their sandbox, and accounts need privileged code ([0008](0008-no-in-house-privileged-code.md)).
- **Saves shared by all profiles for some games**: no engine tells Hearth which games would want it, and a setting per game would have to explain it.

## Consequences
- The functions of `hearth-library` that read or write a game's history take a profile. The shell keeps one `Game` record per game, the current profile's, and reads the library again when the profile changes.
- The first launch of a game by a second profile starts it from nothing.
- The storage page gets its numbers from the library: the size of each save, its game's last known title, its profile and whether the game is installed.
- A game that is suspended stays first on home whichever profile is current, and resuming it brings its own profile back.
- Development consoles lose sight of the saves and play time they had: nothing converts them.

## What would change it
Games that need one save for all players; a need to protect a profile from the others; profiles that move between consoles, which would need an export format.
