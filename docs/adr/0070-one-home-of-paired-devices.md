# 0070: One home of paired devices, and one keeper for each thing they share

Status: accepted (2026-12-25), not built. "Local sync" and "Home service" deliver it. Amends:
- [0046](0046-saves-and-profiles-across-consoles.md): players are matched once for a home, favourites are shared, and a console carries saves of games it does not have;
- [0047](0047-a-phone-as-second-screen.md): its devices are shown with those of the home;
- [0051](0051-one-place-to-add-games-and-apps.md): one page for the games of all the player's devices, in place of a row for each, which may put forward the player's own games and search them;
- [0034](0034-button-layouts-of-games.md): the layout the player made for a game is shared between consoles;
- [0041](0041-recipes.md): Hearth's own apps on one device share the sign-in to a media server;
- [0020](0020-offline-first-and-player-engines.md): another service listens on the local network, only while a device is paired or being paired.

The designs of [#244](https://github.com/hearth-console/hearth/issues/244) (between consoles), [#245](https://github.com/hearth-console/hearth/issues/245) (home service) and [#309](https://github.com/hearth-console/hearth/issues/309) (another screen, away from home) hold for what is not repeated here.

## Context
The plan was made for two consoles and an optional server. A home may have several consoles, most of them off at a given time, beside media servers, phones, computers and e-readers that only run Hearth's applications. Then:
- **Pairing two by two does not scale**: eight devices make 28 pairs, each with its code, and its question for each player.
- **Two consoles are seldom on together**, and each has only the saves of its own games, so it cannot pass on those of another.
- **Pairing was designed four times**: consoles (#244), a phone (0047), a computer and a tunnel (#309).
- **Nothing says what media servers already keep**, so Hearth could do it again.
- **A game that is on another console is out of sight**, and a console short of room has nowhere to put one.

## Decision

### Each thing has one keeper
| What | Kept by | Reaches the others |
|---|---|---|
| Saves, with earlier ones; profiles; favourite games; play time, with the date a game was last played; the layout made for a game; from their milestones, themes and achievements | The consoles, and the home service | By itself |
| Games | Each console, and the home service | When the player asks |
| The list of which device has which game | Each device, for its own | By itself |
| Place in a film, a book or a series; "My list"; playlists; what was watched | The media server | Each application speaks to its server |
| Place in a file that no server has, such as one on a USB drive | The device | No |
| Offline copies | The device that made them | No |
| Display, sound, Wi-Fi, controllers, storage | The device | Never: they describe the machine |
| Saves of a PC game played on another system | The store of that game | By the store ("Stores") |

**Hearth never keeps a second copy of what a media server keeps.** Two keepers would disagree, and other clients of that server would be left out.

### The devices of a home
| Kind | Takes part | Holds |
|---|---|---|
| Hearth console | Fully | Its games, the profiles, the saves it can carry |
| Home service, optional | Fully, without screen or player | All the saves with more earlier ones, games |
| Phone, tablet, e-reader, computer with another system | Through applications; as a second screen and controller; the computer also with the preparation tool | Its offline copies |
| Media server | Not a member: it knows accounts, not devices of Hearth | Media, places, lists |

A console that also starts another system is absent from the home while that one runs.

- **A home is a list of devices**: for each, its public key, kind, name, and the console that added it, whose signature covers the entry. No member is the master.
- **A device joins once, on any console, and the others learn it from the list.** Only consoles add devices. `hearth-home` can remove one, in its terminal.
- **One page in Settings, "My devices", and two gestures.** Between two devices with a screen, the six digits of #244, confirmed on both. With a phone, the QR code of 0047. The home service shows its digits in its terminal.
- **The player decides the kind**, on the console that adds: "Add <name> as a console? It will receive the saves of the players you choose." What a device says of itself only words the question. A QR code never adds a console or a home service. Rights follow from the kind alone.
- **Consoles and the home service hold the whole list.** Any other device holds only the names and keys of these, passes nothing on, and is never told that a save exists.
- **A browser is not a member.** Its key is valid for one page of one console (0047), so it is added to that console alone and shown there on "My devices". An application is a member.
- **A console is in one home at a time.** One that has another leaves it first, and says what that means.
- **A friend's console is not in the home.** It is paired by the same digits with another choice, "A friend's console", for play together, a loan or a copied game. Only the console that paired it knows it. It learns of no player or device, and of no save but one that is lent to it.
- **The question about a player is asked once for each profile that the home does not know**, when a console joins or when the profile is first met: "the same as <profile>", "add this player here" or "keep only here". The answer spreads. Until then nothing of that profile is announced.
- **A computer whose games are played keeps the pairing of its own program**, Sunshine, whose protocol wants a code for each console. "My devices" shows it.

### Removing a device
- **A removal names a key and is kept for ever**, so an old copy of the list, or a console restored from an old disk, never brings the device back. A device that returns makes a new key.
- **Once a console has heard of a removal, it accepts nothing more signed by that key.** The page of a removal lists every device that the removed one had added and asks for each whether it stays; the answer spreads with the removal, and that console signs again the entry of each device that stays.
- **Its games leave "All my games".** A request or a transfer goes with it only when no remaining member has that version.
- **Two consoles that removed each other are both out**, until one that is still in adds one again. A thief can so put a console out, never read more than what the stolen one held.
- **Every addition and removal shows a notice** on every console that hears of it.
- **A member that was off goes on accepting the removed device** until it hears of it. The page says which ones have not.
- **It does not sign the device out of a media server.** The page says so, and offers to revoke its key where the server allows it.

### Who holds the keys
The shell keeps the list, in its own database, and signs an entry only once the player confirms it there. `hearth-home` signs one thing, a removal asked in its terminal; what the removed device had added is then asked on the next console that hears of it. `hearth-sync`, the sandboxed program of #244, gets the list, checks what it receives against it, and can sign no entry. It alone speaks the protocol of the members; the second screen keeps its own service.

### Consoles carry the saves of the others
- **A console takes the saves of the players it knows, also for games it does not have**, within a limit (512 MB, less on a small card) and up to a size for each (16 MB); both are to be tuned. Larger ones are only announced. A hundred saves of 128 KiB, the largest of the GBA, take 12.5 MiB.
- **So a save goes from one console to another through a third**, although the two are never on together.
- **A carried copy is an extra**, received for a game that this console never had. A save played here, with its history and the saves that wait for a choice, is never one, even once the game is moved or removed: 0046 binds it as before, and only the player deletes it.
- **What a carrier may drop.** What 0046 says of the history and of saves that wait for a choice binds every console on which the game was played and the home service, not a carrier. It passes on what it received, whole and with its revision, keeps each of several that are not newer than one another while there is room, and never tells of one it dropped as deleted.
- **When**: on waking, at each pause and end of a game as #244 says, when a member appears, and in the few seconds that the system allows before sleep. A machine asleep is off, and nothing wakes it.
- **A lost console holds the saves of the home.** This is accepted: it already held those of its own games, and profiles have no password (0029).

### All the player's games on one page
- **"All my games" is a page of "Add"**, in place of a row for each paired console or server in 0051. It shows the games of the home that this console does not have. The library stays the place of those it has, so no game is in both. With no device paired, it says so and leads to "My devices".
- **It tells what is available now**, from a device that answers, and what is on a device that is off, with its name and when it was last seen: "On <console>, last seen yesterday".
- **It holds hundreds of games**, with a controller and on a weak console, in tabs that L1 and R1 switch:
  - **"Selection"**, where it opens: the title of the focused game and where it is, over rows of tiles, as the home of Hearth Cinema has them. The first, "Continue", holds what this player started on another device, at the size of the tiles of Home; "Never played" and "Recently added" follow at that of the library. A row with nothing in it is not shown.
  - **"All"** and **"Available now"**: the grid of the library, with the same sort, filter and jump by letter, on the same buttons. Here the filter also has a search and the device. The line at the bottom has the title, then the device and the size in place of the play time.
- **It has no look of its own**: flat background, tiles, tabs, focus and hints are those of [the design system](../design/design-system.md). Two things are missing there, and are added to it before this page is built: rows of tiles under a title as a template, shared with the applications, and a mark for a tile whose device is off.
- **The rows come from what this console knows**: the list of games, and the saves and play time of the player who is signed in, which the devices already share. Dates only order the tiles: a wrong clock costs nothing else. Covers load as they come into view.
- **≡ on a game opens its options**, as everywhere, and its details from there, with where it is and its size. What needs the game here, such as playing or removing it, is not offered.
- **One tile for each game.** One game on several devices is one tile, and the console picks the one that answers fastest among those with identical digests. Where the digests differ, by an update or a disc (0055, [0031](0031-games-of-several-files.md)), the tile says so and the player picks a version. A transfer never changes source between two versions.
- **A downloads the game**, as an entry of the list of transfers. For a device that is off, A asks for it: the entry says "Waiting for <console>", as 0051 has it, and starts when that device appears. If the home service meets it first, it takes the game, passes it on, and deletes it once it is delivered or the request is removed. Without room for it, the request goes on waiting for the console.
- **Each device tells the list of its games**: id, digests, title, system, size, date added, a small cover, and the format of its saves. The first row asks a device that answers for the full cover, and shows the small one meanwhile. The list has a revision and only its device changes it. Consoles and the home service keep the last one of every member, so it is there without a network. Taking games from it is refused if they have left since, and the entry says so.
- **A game this console cannot run says why, and cannot be asked for** ([0048](0048-what-a-machine-can-run.md)). One that needs a player's engine shows only in developer mode.
- **It is not the store front that 0051 rejects.** It holds only what the player already has on their own devices: what is put forward comes from their own games and play, nothing is for sale, and no stranger publishes there. Games owned in a store stay on the page of that store.
- **What it tells of others.** Every player of a console already sees all its games; now the players of the other devices see them too. "My devices" has a switch for each console, "Show its games to the other devices", on by default. Who plays what is never part of the list.

### The home service keeps games
- **It is a full keeper of games**, always optional. Whatever it holds is "Available now" for every console while it runs.
- **Three ways in:**
  - from a console: "Send to <server>" in the details of a game;
  - from a computer: the preparation tool, once it exists;
  - from a directory of the server that the player names, which the service reads and never writes.
- **Making room**: "Move to <server>" in the details of a game, and for several at once in Settings > Storage. The game leaves the console only once the service has it whole in its own store, synced to the disk, with matching digests: a copy in the named directory does not count, since its owner can delete it. A move never replaces another version there; both are kept. The way back to the previous version (0055) is not moved, and the dialog says so when there is one. Its saves stay on the console, as with any removal, and it comes back from "All my games".
- **What it can hold**: every game that a console can send to another, with its updates and add-ons ([0055](0055-updates-and-add-ons-of-imported-games.md)). Not the games of a store, which the store gives again, nor those of a computer, which are never copied, nor apps, engines or firmware.
- **It only stores.** It runs, converts and fetches nothing, and files are laid down as they came, under names that a person can read, so that the player's games are never locked in it. Beside them it keeps what they cannot tell: the id, which finds the save again, the record of additions, and the files that an update hides.
- **Removing one from its store** is done from a console. The games of the named directory are shown as such and cannot be removed from there. The dialog names the devices that have the game; only one that answers now counts as a copy, otherwise it says that this may be the last one. Nothing is removed by itself: a full service refuses the next game and says so.

### Changed on both sides
- **Saves**: by the rules of 0046. The player chooses, and what is not chosen is kept.
- **The rest never asks.** Favourites and layouts have revisions too. When both sides moved, a favourite stays one, play times add up as they already do, and for a layout the smaller id wins: arbitrary, the same everywhere, and made again in seconds.
- **Places in books and films.** An application that was offline compares the date of its own clock with the server's, so a wrong clock can lose a place or put back an old one. Instead, it remembers the last place the server told, beside the one it owes. If the server still says that one, the new place is told. If not, both moved: the server's is left alone, and the next opening on this device offers both.

### Signing in to media servers
- **The home shares the addresses of the media servers and the name of the account, never a password, nor a key in use.** An address that came from another device is shown before a password is typed.
- **A new device asks, and one that is signed in lets it in**, after a confirmation on its screen. Each device has a key of its own:
  - Jellyfin: a signed-in application [authorizes the code](https://typescript-sdk.jellyfin.org/interfaces/generated-client.AuthenticationApiAuthorizeQuickConnectRequest.html) of the new one;
  - Komga: a signed-in one [creates an API key](https://komga.org/docs/openapi/create-api-key-for-current-user/) and sends it to the new device alone, over the paired connection, without keeping it;
  - Kavita, with its [auth keys](https://wiki.kavitareader.com/guides/user-settings/3rdpartyclients/), and Navidrome, with [a key for each player since 0.65](https://github.com/navidrome/navidrome/releases/tag/v0.65.0): the same, if an application may create one without the password (unverified).

  Where a server offers none, the password is typed.
- **Hearth's own applications on one device share the sign-in**: whoever linked one finds the next one linked. Those from catalogues get nothing of it, and the data of an app is still never sent (0046).

### Away from home
"Play away from home" (#309) uses the same list: an entry also holds the device's WireGuard key.
- **Being in the list does not open the door.** Access from outside is off by default and turned on for chosen devices, a choice kept by the machine that holds the door. The tunnel reaches only the ports of what is played.
- **A removal closes the door once that machine has heard of it.** Until then a lost console can still come in, so the page says this first.
- **The addresses at which the home was reachable** go only to devices for which that access is on.

## Order
"Local sync", then "Home service", come right after "Stores". The project owner chose this, since a lost save cannot be made again.
- **"Local sync"** brings the list, "My devices", the saves that are carried and "All my games" between consoles, where a game asked from a console that is off waits for it.
- **"Home service"** adds the games it keeps, "Move to", and the requests it fulfils.
- **"Companion screen"** adds the QR code, "Preparation tool" sends games as a member, and "Play away from home" adds the tunnel.
- **The applications** compare places without clocks, and share a sign-in on one device, without waiting for any of these. On a console, where an app sees only its own files, the shared sign-in comes with "Local sync".

## Alternatives rejected
- **Places and lists through Hearth**: a second keeper, as above.
- **The media server as the store of saves**: none has a place for them, and a console would need an account.
- **A master console**: it would be the one that is off, or lost.
- **Phones as carriers of saves**: Android limits what an application does in the background, so nobody could count on them.
- **Copying a session or a password**: removing one device would sign out all of them.
- **Games out of reach shown in the library**: every tile there starts a game, and a grid half made of tiles that do not would lose that.
- **Balancing games between devices by itself**: a game would leave the console the evening it is wanted.

## Consequences
- What is carried shows in Settings > Storage, as one amount.
- Small covers and lists of games of every member are kept on each console; their size is to be measured.
- The members' protocol lives in a crate without Qt or a system library, so that a small 32-bit ARM device can use it.
- On Android, an application that targets version 17 [asks for access to the local network](https://developer.android.com/privacy-and-security/local-network-permission). If it is refused, the application goes on by itself.
- The home service needs a terminal once, on its own machine: its milestone adds this to the exceptions of [the controller is enough](../design/experience.md#principles).

## To check first
- A security review of the list, with members restored from an old disk and additions and removals made apart.
- How long the system can hold back sleep, and what a save takes on a slow card.
- On which networks devices do not find each other.

## What would change it
Players who miss the place in a file that no server has, or who leave a console out because it carries the saves of the others.
