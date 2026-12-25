# 0089: An app works on copies of saves, and Hearth puts the new ones in place together

Status: accepted (2026-12-25), not built. Amends [0013](0013-game-saves.md) (only the engine writes what a save contains), [0041](0041-recipes.md) (an app sees only its own files) and [0046](0046-saves-and-profiles-across-consoles.md) (every save that is replaced is kept: here, one for each session of an app)

## Context
Some apps are about what a player gathered in several games: they show it in one place and move it from one game to another. They need the saves of these games, which no app can reach today, and they write two saves for one move. What can go wrong is worse than with any other app:
- a move written in one save and not in the other loses what was moved, or makes two of it;
- the player goes on with a game while the app still holds its older save, and the app then writes over the new one;
- a faulty app writes a save that its game refuses, or empties it.

An app that opens the files itself has to solve all of this alone, and so does the next one.

Hearth cannot tell a good save from a bad one: only the games and the app know what is in it. It can keep an app from what it was not given, never replace a save that the app has not seen, put several in place in one step, and keep the ones before.

## Decision
### What a recipe says
```toml
[game_saves]                    # apps only
systems = ["gb", "gbc", "gba", "nds"]
```
- **`systems`** are those of the games the app can work with, at least one. A system is accepted when an engine of Hearth's keeps its save as the memory of a cartridge or a card: `gb`, `gbc`, `gba`, `nes`, `snes`, `md`, `nds` and `ps1`. The others keep directories of files, which would need rules of their own.
- **No network, then or later.** A recipe with `[game_saves]` and `network = true` is refused: the games of the player and what they did in them stay on the console. What an app read can be in its data, so once a player opened it with a game, no recipe with a network, nor one of a game, takes its place under the same id as long as a profile has data of it. A recipe with `[game_saves]` has no `[shared]` either, which another program could read. The app can read the USB drives.
- **Nothing is given by the recipe.** It only makes the app one that the player can give games to. The dialog of its installation says so, beside what it says of the drives, and an update that adds it shows it again.
- **`format` stays 1**: no version of Hearth that reads recipes is released yet.

### What the player gives
- **A list drawn by Hearth**, the page "Games for <app>": the games of these systems that have a save of the current profile, each with a switch, all off. It opens by itself before the app is opened for the first time by a profile, then from the options of the app. The app never sees the list, nor learns that a game was left out.
- **For one profile.** The choice is a row of the library's database for each profile, app and game. It goes with the profile, with the app when it is removed, and when a recipe from [another origin](0041-recipes.md#installing) takes the place of the app.
- **Taken back at any time**, from the same page. While the app is open, the shell, which owns the copies, deletes that of the save at once, and what the app proposes for the game is refused; the files of the game leave it when it closes. What the app already keeps in its own data stays there. A game added meanwhile is there the next time it opens. A game that is removed and imported again is still given, as its save is still there.

### What the app gets
In `/run/hearth/games`, also `{games}` in `exec` and `[environment]`, one directory for each game, named by its id in the library:

| | |
|---|---|
| `about.toml` | `title` and `system` |
| `game/` | the files of the game, as the library has them |
| `save` | the content of its save memory, with nothing added |

- **All of it is read-only**, and `save` is a copy, made when the app starts. The save directory itself is not in the sandbox.
- **The clock of a cartridge and the disc in the drive are not given**: they stay as they are.
- **A save that cannot be read whole is not given**: one with a damaged or unread part waits for the next start of its game, as in [0046](0046-saves-and-profiles-across-consoles.md#which-save-is-newer). The page says so in place of the switch.

### What the app proposes
1. The app writes the new save of each game it changes in `/run/hearth/proposed/<game id>`, then sends the line `propose-saves` on [`HEARTH_APP`](0041-recipes.md#what-an-app-can-be-told). It changes nothing there until the answer.
2. `hearth-native` reads these files, regular ones only, no longer than the copies that were given and 32 MiB together at most. It announces the proposal on [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml), where the shell takes the bytes. The shell never reads a directory that an app can write, and what the app writes is in the memory of its own unit.
3. The library checks the proposal as a whole: each game was given to the app and still is; its save on the console is whole, and is the one that the app has, byte for byte; the new one has the same size. A save that is not changed is checked too, then left alone. One that already is in place counts as done. One that sync has lent to another console is refused as `changed`. The library holds the saves from this check until they are in place: no arrival, deletion, loan or start of a game comes in between.
4. The saves are put in place [together](#together). The copies in `{games}` are then the new saves.
5. The app gets `saves-kept`, or `saves-refused <reason>` when nothing has changed: `access`, `changed`, `size`, `no-space` or `failed`. An app ignores the reasons it does not know.

An app closed before the answer finds in its copies, the next time, which saves were put in place. A shell that starts again while an app waits takes the proposal again, and finds in place what it had put there.

### Together
- **Whole saves are prepared first.** For each game, the save directory is copied into one directory of `saves/.arriving/`, and the copy gets the new content, written in both slots of the container of 0013. A damaged slot would otherwise bring back the content from before the exchange, in one of the games only. Each copy has a new revision that comes from the one it replaces, and names the others of the exchange.
- **One rename decides.** Everything is synced, then the directory takes its final name, which is synced before the first exchange. Until then, a power cut or a failure leaves nothing changed. From then on nothing is refused: each save is exchanged with its copy in one step, and what a power cut or a failure interrupted is finished before one of these saves is read or its game starts. The directory that waits tells what is left to do: it holds the new save before the exchange, and the replaced one after it.
- **Room is checked first**, for the copies and what they replace. Without it the answer is `no-space`.
- **What was replaced goes to the history**, by one rename, with the name of the app and the other saves of the exchange. The history keeps the last ten saves of a game for a profile. Of a whole session of the app, it keeps only the save from before its first change: an app that saves often cannot push out what the player did. Only the player opens an app.

### Bringing back an earlier save
The options of a game have "Earlier saves" when its history has one for the profile: a list with the date each was replaced, and by what. The one that is brought back is a new change like any other: the present save goes to the history first.

What one session of an app changed belongs together. Something that went from a first game to a second, then to a third, would be lost or doubled if one of them alone came back. So all the games of that session come back, in one step, and the dialog names them. For each it says when the game was played or changed since, by another session included, since that progress goes too, or that its earlier save is no longer in the history, so that it stays as it is. The player can also bring back only the game whose page is open; the dialog says that what was moved can then be lost, or be in two games.

## Alternatives rejected
- **The save directory in the sandbox of the app**: it would write in place, one file after the other, in a format that is the engine's, over a save that it may have read hours ago.
- **An app that is the only one to know which games it opens**, or a list of all the games offered to the app: it would tell it what the player has and did not give.
- **A question before each change**: the player already said yes in the app, and a dialog that always comes is not read.
- **Hearth reading what is in a save**, to check the new one: every game has its format, and only the app needs it.
- **Files of any system**: the save of a console with its own storage, or of a Windows game, is a tree where one path can be a link and another a cache. No app needs it yet.
- **A journal of the bytes changed**: most saves are under a megabyte, and a whole copy can be checked.
- **An app with a network and saves**, after a warning: what a warning lets through once stays open.

## Consequences
- "Saves for apps" is built after apps, their installation and the history; the revisions are those that "Local sync" uses, in a crate of both. The format of the container moves there from `hearth-emu`.
- For sync, an exchange is several saves changed at once. The revisions name each other. A console that receives one does not put it in place without the others whose games it has; the record of "Local sync" settles the rest.
- An app keeps what it holds itself in step with the saves: it writes its own data first, proposes, and compares at its next start. Hearth does not join its data to the exchange.
- An earlier save that is brought back can show an app something that it believes elsewhere. Only the app can tell, as it would with a save copied by hand.
- Nothing stops an app from proposing nonsense for a game it was given. The history is the answer.
- That a game accepts a save that an app wrote is unverified for every system: only the games tell.

## What would change it
An app that needs the saves of a system with files; a game whose save memory changes size; an app that moves so often that ten earlier saves are one evening.
