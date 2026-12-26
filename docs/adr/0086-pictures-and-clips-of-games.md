# 0086: Pictures of a game, clips of its last 30 seconds, and the album that keeps them

Status: accepted (2026-12-25), in progress as "Album". Uses the picture, the sound and the encoder of a game that [0092](README.md) ("Play on another screen") brings. Amends [0008](0008-no-in-house-privileged-code.md) (a USB drive is written to, for the time of a copy) and [0012](0012-shell-protocol-input-and-outputs.md) (one more action).

## Context
Players of a Switch, a PS5 or a Steam Deck keep a moment of a game with one button: a picture, or the seconds that have just passed. Hearth has nothing of the kind.

- **Clips cost while nobody asks for one.** To save the last 30 seconds, they must have been recorded, so every second of play is encoded. On a machine with a GPU that encodes, this is nearly free. Elsewhere the processor does it, beside the game.
- **A game is any program**: an emulator, Windows through Proton, a native one. Only the compositor has the picture of all of them.
- **Not every controller has a button for it**, and nothing may need one that some lack.

## Decision

### Taking
| With | A picture | The last 30 seconds |
|---|---|---|
| The capture button of the controller (Capture on a Switch controller, Share on an Xbox one, that of a handheld) | A press | A hold of 500 ms |
| Any controller | HOME with R1 | HOME with L1 |
| Quick access, over the game | "Take a picture" | "Save the last 30 seconds" |

- **The game goes on**, and never sees these buttons. HOME already takes the controller from the game while it is held ([0011](0011-input-focus-in-the-compositor.md)); a press of R1 or L1 then uses up that HOME, whose release does nothing and which no longer opens quick access.
- **A picture is taken on the release** of the capture button, since only then is it not a hold. It is that of the release: a picture is saved as soon as it is asked for, and one asked for at the press would have to be thrown away after a hold. With HOME and R1, it is that of the press of R1.
- **Only of a game in front.** Elsewhere these buttons do nothing: home, Settings and applications are not captured.
- **The answer is a notice** at the usual place, silent, with the icon of what was saved: "Picture saved", "Last 30 seconds saved". The notice is not in the next picture.

### What is captured
- **The game alone**, as it is shown: with its bars or its blurred edges, at the size of the display, without quick access, notices or dimming. A game of two screens gives both in one picture.
- **The sound of the game alone**: no sound of Hearth, no music that plays behind, no microphone. The volume of the console does not change it.
- **The time that the game was in front.** Home and a pause are cut out of a clip. A clip never spans two games.

### Recording
**A program of its own, `hearth-album`**, takes the pictures, keeps the last 30 seconds and writes the files. A driver that encodes can crash the program that loads it, and that must take neither the game nor the interface with it. The shell tells it over the session bus (`org.hearth.Album1`) which game is in front, and asks it for a picture or a clip. The bus starts it on the first request, and it leaves when it has had nothing to do for a while.

- **The last 30 seconds stay in memory, encoded.** Nothing is written until the player asks: storage is not worn, and what is not asked for is gone with the game.
- **H.264 and AAC in MP4**, with a key picture each second at most, so that a phone or a computer opens a clip without anything to install. The cut falls on a key picture, so a clip lasts up to a second more than 30.
- **Size and rate**: that of the display up to 1920x1080, at 60 pictures a second, where the GPU encodes; up to 1280x720 at 30 on the processor.
- **On the processor, the cost is measured, and bounded.** The program is below every game in the shares of the processor, and a picture that is not encoded in time is left out: the clip loses it, not the game. It times each picture. When they take more than 4 ms on average, which is 12 % of one core, it goes down to 960x540, then to 640x360. When that is still too much, clips stop on this console, and the shell greys their entry and says why. What was found is remembered for the next start. As in [0048](0048-what-a-machine-can-run.md), no machine is named, and nobody sees a level.
- **On by default**, with one setting, "Record the last 30 seconds", in Settings > Games. Off, the program does not run during play, and pictures still work.

### The album
**The files are the album.** `/var/lib/hearth/album/` holds a file for each picture (PNG) and each clip (MP4), named by its time in UTC and the id of its game, with the title of the game written inside. No list is kept beside them, so none can disagree. A small picture of each, for the page, is in `thumbnails/`, and losing one costs nothing.

- **One album for the console**, as on a Switch, not one for each profile: a picture holds nothing of a save, and a family looks at it together. Removing a profile or a game removes no picture.
- **A file is written beside, synced, then renamed**, so an interrupted one never shows.
- **When storage is short**, by the same reserve as an import, nothing is saved and a notice says so. Hearth never deletes a picture by itself.

**The page "Album"** opens from a round button of home, between Add and Settings. It is a T2 Grid of wide tiles, newest first, with the tabs All, Pictures and Clips. A opens one in a T12 Player, where left and right go to the next one. ≡ has "Copy to a USB drive" and "Delete". Y starts a selection, for doing either to several at once.

**A clip is played by the shell**, which decodes it on a thread of its own. The files are Hearth's own and never come from elsewhere.

### Copying to a USB drive
Removable drives are mounted read-only, so that pulling one out is always safe ([feedback.md](../design/feedback.md#usb-drives)). That stays true at every moment but one:

- **For the time of a copy, the drive is mounted again for writing**, then synced, and mounted read-only again. The page says "Keep the drive connected" meanwhile, then that it can be removed.
- **The files go in a folder `Hearth`**, named for people: the title of the game, the date and the time. Nothing on the drive is replaced or removed.
- **A drive pulled out** during a copy stops it with a notice. The console keeps the originals.
- udisks2 gets `rw` in the options that a request may name, and `ro` stays what it does when none is named. The shell is the only one that asks.

## Alternatives rejected
- **The compositor encodes**: no copy between processes, but a driver that crashes takes the screen with it.
- **The game host keeps its own picture**: Windows and native games have none.
- **Recording to storage**, as a computer does: gigabytes written for clips that nobody asks for, on memory cards.
- **Starting and stopping a recording by hand**: the moment has passed when one thinks of it.
- **Pictures in JPEG**: smaller, but it blurs the pixels of old games, which PNG keeps in little room.
- **AV1 or VP9**: free of patents, but slow on a processor, and not every phone plays them. The question of the patents of H.264 is asked once for all of Hearth, in 0092.
- **An album in each profile**: the same moment kept twice, or lost with a profile.
- **A database of the album**: a second truth beside the files.
- **Editing, sharing on a network**: later, if asked. A drive needs no account.

## Consequences
- `hearth_shell_v1` gains the action `capture`. The default profile of InputPlumber sends `Screenshot` to it, as it does the quick button.
- The rule "removable drives are only ever read" has one exception, in `feedback.md`.
- The scenario takes a picture and a clip in a game that goes on, checks the picture and the sound of the clip, finds both after a restart, copies them to a drive, then deletes them.
- Unverified: the cost on a real GPU and on small ARM machines, and which controllers report their capture button.

## What would change it
- A measured cost on the battery of a handheld that players notice: clips would then be off by default there.
- Players who share a console and want their pictures apart.
