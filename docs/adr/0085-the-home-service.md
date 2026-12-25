# 0085: The home service: one static program that keeps saves and games as files

Status: accepted (2026-12-25). Delivers the home service of [0070](0070-one-home-of-paired-devices.md), over the protocol of "Local sync". Adds the setup of the service to the exceptions of [the controller is enough](../design/experience.md#principles).

## Context
[0070](0070-one-home-of-paired-devices.md) settles what the home service is for: a member of the home that is always on, without a screen or a player, which keeps every save with more earlier ones, and games. [0046](0046-saves-and-profiles-across-consoles.md) settles which of two saves is the newer. What is left is the program itself: what it runs on, how it stores what it is given, how many earlier saves it keeps, and what it refuses.

It runs on a machine that Hearth knows nothing about: a small board beside a media server, a NAS, an old computer. Its owner may never look at it again.

## Decision

### The program
- **`hearth-home` is one static program**, for x86-64 and 64-bit ARM, in this repository. It shares with the consoles the crates that decide: `hearth-save` (which save is the newer, which earlier ones stay), the protocol of the members, and the part of `hearth-library` that recognises the games of a directory.
- **It is its own reader of discs**: started again with a hidden argument, it reads a compressed disc in the sandbox that a console uses for this ([0018](0018-game-library.md)), since the container holds no other program.
- **Two ways to install it**: a container image that holds the program and nothing else, or the program with a systemd unit. In a container it needs the network of the host, since announcements on the local network do not enter that of a container.
- **It has no settings file and no page.** Its options are arguments, or environment variables of the same names, which is what a container is given.
- **`serve` runs it; `pair`, `devices` and `remove` speak to the one that runs**, over a socket in its directory of data. Only `serve` opens the store, so there is never a second writer.
- **It uses little**: files are read and written as they pass, never held whole in memory, and it runs behind everything else of the machine.

### What it stores
```text
<data>/home.db                      players, saves, what is shared, the devices of the home
<data>/files/<ab>/<sha256>          the files of the saves, each once
<data>/games/<system>/<title>/      a game, its files as they came
<data>/games/<system>/<title>/hearth.json
<data>/incoming/                    what is being received
<data>/shelf.db                     digests of the directory its owner names; made again if lost
```
- **A save is a record in the database and files named by their digest.** Two saves that share a file store it once, so an earlier save costs what it changed.
- **A game is a directory a person can read**, with `hearth.json` beside its files: the id, the title, the date, what was added to it, and what no file can tell, such as the files that an update hides. No database holds any of it: a directory of games copied to another machine is whole, and a lost database costs no game.
- **Nothing is acknowledged before it is synced to the disk**, its digests checked: first the files, then what names them. A stop at any point leaves files that nothing names, which the next start deletes, and never a name without its files. What was received of a file of a game is kept, and goes on from there.
- **A damaged file is never given as a good one.** A save's file is checked whole when it is opened, a game's as it is read, and the device that receives checks both. A console that holds the same save repairs it by offering it again.
- **A console deletes a game that it moved here only after the service has read every byte of it again.** That can take minutes.
- **A damaged `home.db`, or one of a newer version, stops the service**, which deletes nothing. Without `home.db`, the files of the saves are put aside, never deleted.
- **What a disk of any kind may not hold is only recorded**: links, files that an update hides, which files are programs. The names `hearth.json`, `hearth.new`, `hearth.png` and `hearth.jpg` are the service's.

### Which saves it keeps
- **Every save that none is newer than**, for each player and game: one, or several until a player chooses. No limit removes one.
- **Earlier ones, spread over time**, since a count alone keeps three copies of the same evening. They are, beside the session, the day and the week of the current save:
  - the last save of each of the last 3 sessions;
  - of each of the last 7 days on which the game was played;
  - of each of the last 4 weeks in which it was played.
- **Besides, any that a choice, a return, a deletion or a save of another console replaced**, for the next 5 sessions of the game, so that the player who looks for the right one among several does not lose the first.
- **Days are those on which the game was played**, so nothing expires while nobody plays. Saves are in the order in which the service got them; the dates that consoles give only group them.
- **A limit on the earlier saves of all games**, 20 GB unless the owner says otherwise, past which the oldest leave first, those just replaced last.
- **A save that is already known, or older than one it holds, changes nothing.** Two with the same content become one, by the rule of 0046.
- **A save outlives a deletion made beside it**, and then comes from it: what the player deleted does not come back, in whatever order the service hears of both.
- **A save of a player it does not know is kept**, since a console sends none without the player's consent and refusing it could lose the only copy.
- **Players who turn out to be one** bring their saves together: their current ones then wait side by side, as if two consoles had played apart.

### Which games it keeps
- **Those it was sent**, in its own directory. One game can have several versions there; each is told by the digest of its files, and a new one never replaces another.
- **Those of a directory that its owner names** (`--games`), which it only reads: the files that an import from a USB drive takes, recognised by the same code. A file there that changes is another version, and one that is not a game is ignored. A game is offered once its files have not changed for 90 seconds, by a clock that nobody sets, so that one still being copied there is not. It is offered as the file, the archive or the folder it is, which the console imports as from a drive. Nothing there counts as a safe copy, so a move to the service always writes one of its own.
- **One that only passes through**, taken from a console for another that asked for it, is marked so. It leaves once it is delivered or no longer asked for, unless a player sends the same game meanwhile, which makes it stay.
- **Room is checked first.** The service leaves 1 GB of its disk free. A game that does not fit is refused before it is sent; a save is refused too rather than put in the place of another, and the console says it once.

### What it tells of games
- **One list**, of its own directory and of the named one, whose number only grows. It is told once the named directory was looked at after a start: until then its games would seem gone.
- **It makes no picture smaller**, since it would have to decode images that others made. A cover of up to 128 KiB serves as its own small one; a larger one beside a game of the named directory is not shown in the lists of the others.

### What it refuses
- **It answers only the machines of its network**: private and link-local addresses, and the IPv6 prefixes of its own interfaces. A prefix is at most as wide as a /64. An option names other ranges, for a private tunnel. This holds before any key is looked at. On a rented server, neighbours can be in those ranges: only the keys keep them out there.
- **It answers only the devices of the home**, by the protocol of the members. It adds none by itself, and a removal at its terminal is the one thing that it signs.
- **It opens no connection to the Internet**, not even to look for a new version. The version it runs shows in "My devices".
- **It never runs or converts what it is given**, and a path or a link in it never leads out of its directory: nothing is created through a link, and the links of a save are only data.
- **Saves are stored as they are**, not encrypted: whoever administers the machine can read them. The documentation says so.

### Versions
The service and the consoles are updated apart. The protocol settles on the older of two versions; a field that the service does not know in a record is kept and passed on, so an old service does not hold back a newer console.

## Alternatives rejected
- **The database of the console's library for the games**: it is made for one console with players and engines, and a game would be hidden behind it.
- **The files of the games by digest too**: each file once, but a directory that nobody can read without Hearth, which 0070 excludes.
- **Saves as plain directories**: a copy of all of a PC game's save for each earlier one. What a save holds, such as a file hidden by an overlay, could not be written on every disk either.
- **A web page to administer it**: a second interface, with a password of its own, open on the network.
- **The packages of distributions**: one more thing to build for each; a static program runs on all of them.
- **An own copy of the encrypted store, with the keys on the consoles**: losing the consoles, the very case the service is for, would lose the saves.

## Consequences
- SQLite and the cryptography of the protocol are compiled with musl in CI for both processors.
- The names of directories follow the titles at the time the game came. One that is renamed on a console keeps its first name on the service, and its new title in `hearth.json` when it is sent again.
- A partial transfer gives up its room when something else needs it, the oldest first.
- Each look at the named directory reads the start of every disc and archive again, which may keep the disks of a NAS awake.
- A copy of the data made while the service runs may miss what is being written: the documentation says to stop it first.
- The first pairing needs a terminal on the machine. Everything else is done on a console with a controller.

## To check
- That the sandbox of the reader of discs starts inside that of the systemd unit.
- How long the first look at a large directory of games takes on a small board: every file is read once for its digest.
- That a container with the network of the host is found on the common systems of a NAS.

## What would change it
Homes where the only machine that is always on can run no program of its own, such as a plain network drive.
