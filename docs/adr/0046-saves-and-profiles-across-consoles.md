# 0046: Saves and profiles that another console recognises

Status: accepted (2026-12-23), amends [0029](0029-player-profiles.md) and [0041](0041-recipes.md), amended by [0070](0070-one-home-of-paired-devices.md) (players are matched once for a home, favourites are shared, and consoles carry the saves of games they do not have)

## Context
Local sync comes after the beta, but formats only gain fields after the first release. Two questions were left open by [0029](0029-player-profiles.md): how another console recognises a profile, and which of two saves is the newer. A wrong answer loses hours of play, so both are settled before the release. How consoles find each other, pair and transfer is for the ADR of "Local sync".

What makes it hard:
- The clock of a console is set by hand and may be wrong; a console without a network never corrects it.
- Two consoles can be apart for weeks, each played on.
- The same person has a profile, with an id of its own, on each console before the two ever meet.
- A library database can be lost and rebuilt ([0018](0018-game-library.md)), a disk cloned, and a system rolled back to a version that knows nothing of sync.

What others do:

| | Which save is newer | Both moved forward |
|---|---|---|
| Switch | the console compares the backup with its own save | [the player overwrites one or the other](https://en-americas-support.nintendo.com/app/answers/detail/a_id/41228), and what is overwritten cannot be recovered |
| Xbox | [which side changed since the last sync](https://learn.microsoft.com/gaming/gdk/docs/features/common/game-save/game-saves-technical-overview), from two dates | the player chooses one when the game starts |
| PS5 | ["the most recent data"](https://www.playstation.com/en-th/support/subscriptions/ps5-ps-plus-cloud-storage/) | the page does not say |
| Syncthing | version vectors | [the file with the older date is renamed](https://docs.syncthing.net/users/syncing.html) and kept |

## Decision

### Profiles
- **The id of a profile stays as it is**: a random UUID that names its directories on this console. Joining it to another never changes it.
- **A profile answers to a set of ids**: its own, and those of the profiles it was joined to on other consoles. Joining two profiles gives both the union of the two sets; two profiles are the same player when their sets share an id. A union gives the same result in any order, so three consoles that meet two by two agree without a master.
- **Only the player joins two profiles, and lets them exchange.** A name or a picture is never a reason to join: two consoles may each have a "Profile 1". A shared id, through a third console or a cloned disk, only preselects the answer: each pair of consoles asks once for each profile, and nothing is exchanged before.
- **Undoing a join** gives the profile a new id on this console, so that nothing recognises it any more. It is rare, and done as the removal of a profile is in 0029: the new id is written first, the directories are moved and the rows changed, and opening the library finishes what was interrupted before it looks for profiles without a row. It does not bring back the saves that were replaced meanwhile; they are in the history.
- **Play time is counted per console.** `plays` stays what was played on this one, and what other consoles report is kept beside it, a row for each. The total shown is their sum, so no exchange counts an hour twice; the hours from before a disk was cloned do count twice. Favourites stay each console's.

### Which save is newer
- **A save has a revision**: a random 128-bit id, with the ids of the revisions it comes from. A save is newer than another when the other's revision is among its ancestors. When neither is an ancestor of the other, both moved forward. No date and no counter takes part.
- **The record of the revision lives in the save directory**, in a file of the library's, `.revision`, with the digest of the content it describes. So a deletion, even by a version of Hearth that knows nothing of it, takes both; a lost database loses neither; one exchange of directories replaces both. A version that meets a field it does not know in a record keeps it and passes it on, so that later features can mark a save as lent, or several as changed together.
- **A revision is given before a save is compared, sent or kept in the history**, if its content is not that of the record. It then comes from the recorded one. The engine does nothing for it, and a save changed by a version that knows nothing of revisions is noticed like any other.
- **A save that started again has no ancestor.** This is so without a record: a first save, or one begun after a deletion. It is so too when the engine set a damaged file aside since the record was written, since the game then went on from an older generation or from nothing ([0013](0013-game-saves.md)). The record lists the files set aside that it knows; the list is this console's and is not sent.
- **Without a known ancestor, neither save is newer.** If the contents differ, the player is asked. A lost record can so cost a question, never a save.
- **Content is compared before ancestry.** Two saves with the same content are the same save, whatever their revisions: nothing is asked, and both end with the same record. If one revision is an ancestor of the other, it is the later one; if neither is, it is the smaller id, with the other and its ancestors among the ancestors.
- **What counts as content** is the whole tree of the save directory: files, links, empty directories, and what an overlay writes to hide a file of the layer below. In the container of 0013, it is the media of the newest whole generation without the cartridge's clock, which moves by itself. The record, temporary files, files set aside and the work directories of overlays are not content and are never sent.
- **Only a whole save leaves.** None does while the engine reports a `SaveError`. A game whose engine cannot tell whether it was writing ([0037](0037-the-engine-for-windows-games.md): Windows and native games) sends its save when it ends, not when it pauses. Before such a game starts, its save is durably marked as in use, and the mark goes when the game ends cleanly: after a crash or a power cut the save stays here until a later session has ended so. It is still compared, so a save that arrives meanwhile finds that both moved forward.
- **A save with a slot that fails its checksum or cannot be read is left alone**: not compared, sent or replaced, until the next start of the game has settled it as 0013 says. What arrives waits beside it.
- **Dates are shown, never compared.** The question names the console, the date it gives and the play time.

### Both moved forward
- **All are kept.** Two saves or more can wait side by side, on a console or on a machine that only stores them, and none counts against a limit of a history until the player has chosen. The question comes at the start of the game and shows them all. The choice is a new revision that comes from all of them, so no other console asks again.
- **No save is replaced without being kept first.** That holds for the ones not chosen, for the one that a newer save replaces when it arrives, and for the current one when the player returns to an older one, which is itself a new revision that comes from the current one. What was replaced so stays for the ten later replacements of the save, whatever brings them, until the ADR of "Local sync" counts them in sessions of the game; of two with the same content, the older one goes, unless it was replaced together with others. Neither an import nor a limit of size takes it before. Without room to keep it, nothing is replaced, and the player is told.
- **A save is replaced whole**, in this order: the received one is complete and synced in `saves/.arriving/`; taking its final name there decides it; the two directories are exchanged in one step; the old one goes to the history in another. The disk alone tells where a power cut stopped, and the replacement goes on from there before the game starts. So saves that must change together, such as the two of a trade, are decided in one step. If a version that knows nothing of it let the player go on meanwhile, and nothing was exchanged yet, the player's save stays and the new ones go to the history. The files that an engine set aside here, which 0013 promises to keep, are carried into the directory that takes the place. A save is never replaced while its game is open.
- **A missing save is not a deletion.** Only a deletion the player asked for everywhere is sent, as a revision without content; the other consoles keep theirs in the history.
- **Data that several games share** ([0041](0041-recipes.md)) is a save of its own, with its revision and, if need be, its question, which gives its title. It is sent with the save of the game, but the two are not replaced in one step.
- **A save lent to another machine**, for a trade or for a game that reads another's cartridge, fits the same rules: what comes back is a revision that comes from the one lent. An owner who takes it back without waiting makes a new revision too, so a late return is a save that moved forward beside it, never one that replaces it. Until it is back or taken back, it is not played or replaced here.

### What a save can be read by
- **A save belongs to a game id and to the format its engine writes.** All the saves of the first release have the first format of their system. An engine or a version that writes another one, which the present one could not read, gives it a name, sent with the save. A console that does not know the name leaves its own save as it is and says that a newer Hearth is needed.
- **The processor is not part of it.** Saves are the original medium, the files of the console's own storage or the files of the game, not the memory of an emulator. The container is little-endian on every machine. That each core writes the same bytes on ARM is unverified: "ARM" proves it for each system by reading saves written on x86, before saves pass between the two.
- **Save states, if they come, stay on the console that made them**: they depend on the core, its version and possibly the processor.
- **One game may have two ids**, for a set of discs completed on one console and imported whole on the other ([0031](0031-games-of-several-files.md)). The digests of its discs, already in the library, tell that it is one game: its saves are exchanged across the two ids. When several games of one console match, the rule of 0031 picks one, and the others are left as they are. A game copied from another console keeps the id it has there, unless this one already knows the game.

### Before the beta
The database and the container do not change: sets of ids and the play time of other consoles are new tables, added with "Local sync", and a save without a record is one that never met another. These names are reserved. What a version does not know under them, it leaves alone:

- `.revision` in a save directory, which no engine writes ([engine manifest](../../protocols/engine-manifest.md#saves));
- `saves/.arriving/`, for saves being received, and `.replacement` in a save directory, which tells the received one from the old one until it is over;
- `history/<profile id>/<game id>/` beside `saves/`, for earlier saves. A profile removed by a version that does not know it leaves its history, which the next version that does deletes.

**The saves of the beta work with sync and with a home service from the day they come**, as they are, with nothing to convert: a save without a record gets one the first time it is compared or sent. Tests hold to it: before the release, a save of each system written by that version is kept as test data, and every later version must read it. Only a game already played on two consoles before they meet asks its one question.

One format gains a key, since a recipe with an unknown key is refused. A native game keeps its settings among its saves, and those of the picture suit one machine only:

```toml
[saves]
local = ["home/.config/example/video.cfg"]  # optional: files or directories that stay on this console
```

The paths are those of the player's layer, below `home/` or `program/`, under the rules of the other paths of a recipe. They are neither compared nor sent, and an exchange carries this console's own into the save that takes its place. Two consoles whose recipes differ leave out what either names. The data of an app, which holds its sign-ins, is not sent at all.

## Alternatives rejected
- **The date of the files**: a console whose clock is a year ahead would win every time.
- **A counter in each save, the higher wins**: two consoles that both played three sessions have the same number, and different ones say nothing of who played on.
- **Version vectors, one counter per console**: they need each console to never go back. A rebuilt database or a cloned disk counts again from an earlier number, and a new save then passes for an old one.
- **One id for the profile everywhere**: every join would move directories, and consoles that join two by two would need an order to agree on the id.
- **Revisions in the database**: a deletion by an older version, or a save directory put back by hand, would leave a record that describes another save, and a blank save could pass for the newest.
- **An account**: it needs a service that is always there, against [0020](0020-offline-first-and-player-engines.md).
- **Joining the contents of two saves**: only the game knows what they mean.
- **[Ludusavi's list](https://github.com/mtkennerly/ludusavi-manifest) of where PC games save**, to send only these files: Hearth already holds all that a game wrote for a player in one directory, and the list has no entry for a game it does not know.

## Consequences
- "Local sync" adds the tables and the record, and `hearth-library` reads the containers it only measured until now, to compare them. The format of the container moves to a crate shared with `hearth-emu`.
- The list of ancestors grows by 16 bytes for each exchange that follows a change. It is never cut: a missing ancestor costs a question.
- A game that writes a log or its settings at every start has a new revision each time. Opened on two consoles that did not meet in between, it leads to a question even if nobody saved. Wine may do so for every Windows game, since it rewrites the registry (unverified): "Local sync" measures it first, and settles what of a Windows game's settings belongs to one machine.
- Which files each core leaves in the save directory beside the saves is unverified for PPSSPP, melonDS DS and Azahar; "Local sync" checks it.

## What would change it
A core whose saves depend on the processor; games that save so often on two consoles that the question becomes usual.
