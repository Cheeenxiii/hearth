# 0063: A store is installed apart and puts its games in the library

Status: proposed (2026-12-25). Not built. That a store such as Epic's is installed apart from Hearth, still puts its games in the system, and is offered in Hearth's own list, is the project owner's wish; the rest is proposed. Would amend [0020](0020-offline-first-and-player-engines.md) (who provides a store's service, the network of its games), [0031](0031-games-of-several-files.md) (the id of a store's game), [0037](0037-the-engine-for-windows-games.md) (a Windows game with a network), [0041](0041-recipes.md) (a fourth type of recipe), [0049](0049-updates-over-the-network.md) (a look for updates made with an account), [0054](0054-installers-of-windows-games.md) (what a game needs beside its files) [0051](0051-one-place-to-add-games-and-apps.md) (its row "Stores", and a store's transfers) and [0052](0052-hearths-own-apps.md) (a store in the list, [an exception](#in-hearths-own-list)). Would extend [0046](0046-saves-and-profiles-across-consoles.md) (some folders of a save), [0055](0055-updates-and-add-ons-of-imported-games.md) (updates of a store's games) and [0056](0056-a-pointer-moved-by-the-controller.md) (the pointer on a sign-in page).

## Context
This record was written for Epic, and [0065](0065-gog-and-itch-io.md) holds GOG and itch.io against it. [0020](0020-offline-first-and-player-engines.md) named Legendary and left four things unverified: that the terms allow it, that a player can sign in with a controller alone, what works offline, and how a store fits the library.

**Epic has no client for Linux.** One was [announced for "soon"](https://www.gamingonlinux.com/2026/08/epic-games-store-will-get-a-linux-version-sometime-soon/) in August 2026, without a date. Its Windows client is made for a mouse.

**Legendary** is a free client in Python, GPL-3.0-or-later like Hearth, used by Heroic. It was dormant, [moved to an organisation](https://gamingonlinux.com/2026/04/legendary-the-free-and-open-source-epic-games-launcher-has-moved-to-a-new-organisation) in April 2026, and is released again: [0.21.1](https://pypi.org/project/legendary-gl/) is of September 2026. With the libraries the image lacks it takes under 15 MiB.

Its source was read and its downloader run, without an account, against a local server with two versions of a made-up game of 88 MiB:

| Tried | Result |
|---|---|
| An installation killed halfway, then started again | Goes on with the files that were not finished. 60 of 88 MiB were kept |
| An update of a hard-linked copy of the game | The new version is right, and **the old one is damaged**: a file that shares nothing with its new version is overwritten in place |
| The same update through an overlay, the old version below it | Both right. 27 MiB downloaded and 86 MiB written, since a file that changes is written whole |
| A piece of the game damaged by the server | **Not noticed**: it ends with status 0 and a wrong file |
| The server gone | Tries again some 2,800 times a second, for as long as it runs |
| The program frozen for 14 s, the server and its connections cut meanwhile | Goes on when both are back, with no piece asked for twice |

Read in its source, and unverified until an account is used:
- **Signing in.** Epic gives third parties no code to enter on another device. Legendary uses the client identity of Epic's own launcher. After the sign-in page, Epic answers with a code that is used once. Sessions are renewed without the player.
- **Offline.** A game starts with arguments that name the player. Online they hold a token that Epic gives at each start, and for some games the path of a file that proves the ownership; offline both are left out. Epic marks the games that may run offline.
- **Its command line** asks Legendary's own server for news at each sign-in, whatever its settings, and forgets who the player was when they sign out, without which no game starts, even offline. Its library does neither by itself.
- **Saves.** Epic keeps those of games that declare a folder. Legendary finds the newer one by the dates of the files.
- **Some titles belong to other stores**: they need the client of Ubisoft or EA.

### What the terms say
- **The [agreement of the store](https://static-assets-prod.epicgames.com/epic-store/static/webpack/2024-12-13_EGS_EULA_EN.pdf)** names no rule about other clients. It licenses the games for personal use on one device at a time, forbids any use it does not expressly authorise, and forbids reverse engineering. It bans unauthorised programs only when they give an advantage in a game. This copy is of December 2024. The one in force, dated 15 January 2025, could not be opened to compare.
- **The [terms of service](https://cdn1.epicgames.com/eulatracking-download/epicgames_tos/en/v2/r7/08546c91b2759912512925987037a68c.pdf)** of September 2026 leave the store out and cover accounts and launchers. They forbid reverse engineering, programs that automate their use, and giving one's credentials to others. A version that applies from 21 January 2027 is reported, and not read.
- **So nothing allows it in words, and nothing names it.** What a rights holder could contest is that Legendary presents itself as Epic's launcher. Epic could close that door, or an account, without notice.
- **In practice** no statement of Epic against these clients was found, nor a confirmed ban for their use. Heroic, public since 2021, [calls a ban unlikely](https://heroicgameslauncher.com/faq).

## Decision
### A store is a recipe
- **`type = "store"`**, beside games, apps and engines. The recipe installs a program without a window that knows one store: its account, its list, its downloads, its saves. Nothing of it is in the image. Until the player installs it, the console holds only its line in the list.
- **From Hearth's own list only.** A catalogue, or a recipe from elsewhere on a drive, cannot bring one: a store sees an account and brings programs that no recipe pins, so each one is reviewed before it is listed. Developer mode plays no part.
- **Steam does not go this way**: its client is Valve's own, with a screen of its own ([0064](0064-steam-as-valves-own-client.md)).

### In Hearth's own list
- **One exception, for Epic alone.** 0052 lists apps only, and sends to a catalogue what a rights holder could contest. This store is listed all the same: it downloads only games the player owns, from where Epic publishes them, with the player's own account, and gives nobody a game they do not have. Another store needs a decision of its own ([0065](0065-gog-and-itch-io.md)).
- **What the exception accepts.** Epic can contest the program: Legendary presents itself as Epic's launcher, and the [terms](#what-the-terms-say) neither allow nor name that. The project answers for it, and a claim can reach the whole of Hearth, as 0052 warns. Epic could also close an account. The dialog of the installation says that the store is made by Hearth, neither by Epic nor with it.
- **Withdrawing it needs no new system.** A new signed list, with a higher number, leaves it out. A console that has that list stops offering the store, and refuses it from a drive or an older list too, with words that say it is no longer offered. An installed store stays, with its games, and gets no more updates. Hearth deletes nothing on a console.
- **The limits of that.** A console offers the store until it has read the newer list, which one without a network never does, nor one whose search for updates is off and whose page is never opened. Erasing the player's data brings back the list of the image until the next look. So the next image has to hold the new list too.
- **The type comes before the first list.** A console refuses a whole list with a type it does not know. So `store` has to be known to the first version of Hearth that ships a list, well before the store itself.
- **A repository of its own**, so that a claim against the program does not stop the system's.

### Who does what
| The store's program | Hearth |
|---|---|
| Says which page signs in, or gives a code to scan, and turns the answer into a session | Shows the page, with the pointer and the keyboard, or the code |
| Lists the games owned: title, cover, version, add-ons | Shows them, in its own words |
| Writes the files of one game in the directory it is given, and checks them | Gives that directory, freezes and stops the download, takes the game into the library whole |
| Gives the program to start, or leaves it to the import, and its arguments, with and without a network if the game has a use for one | Starts it with `hearth-pc`, offline if the store does not answer |
| Fetches and sends one save | Decides which way, and keeps what is replaced |

- **One contract, `protocols/store.md`.** Each request starts the program once: a JSON object on its standard input, then JSON objects on its output, one per line, the last a result or an error from a closed list. Nothing of the program stays in memory between requests, and its text for people goes to the journal only.
- **Two requests at once** are a download, which may be frozen, and one short request. Only a short one renews the session: a download that finds it ended says so, Hearth has it renewed by a short request, and starts the download again, which goes on where it was. A frozen download so never holds up a game.
- **Lost network.** A request that meets it ends with "no network" after a few tries. Hearth freezes a download as soon as it knows, and starts the request again if it ended.
- **Limits.** A download is stopped when it writes more than it announced, or reaches the room Hearth keeps free. A line and an answer have a largest size, and titles and covers pass the checks of [0018](0018-game-library.md) and [0021](0021-game-visuals.md).
- **Its unit** has the sandbox of a recipe, the network under the address filter of 0020, a directory of its own for the session, and the one directory of the request. It sees no game, no other save, no drive, and listens to nothing.
- **What it answers is checked as anything from outside.** Files enter by the checks of an import. The program to start is a path inside the game, the folders of its saves relative ones, and none is followed through a link. The arguments reach that game only. A store cannot choose the engine, a setting of Proton or a variable.
- **What a game needs beside its files**, such as a library of Windows to install, is a program of the game that the store names. It runs once, without a display, in the unit where [0054](0054-installers-of-windows-games.md) runs an installer, and what it writes joins the game. 0054 leaves such programs out, so this would amend it, and is to be proven.
- **Windows games first**, with the default settings of Proton. A store may say that a game is for Linux: `hearth-native` runs it, under the limits of 0041.
- **Other stores were held against this contract**: GOG and itch.io, in [0065](0065-gog-and-itch-io.md).
- **Removing the store** signs out and stops its transfers. Its games stay and start offline, since Hearth keeps their offline arguments with them. The name of the player is a placeholder there, filled at each start by the rules of `{player}` in 0041.

### The program for Epic
- **`hearth-epic`**, written by the project, uses Legendary as a library for the account, the lists, the descriptions of games and the saves, unmodified and pinned by version and SHA-256. It never uses its command line, and contacts nothing of Legendary's own server. A game is installed whole: the choice of optional parts, which that server describes, is not offered.
- **It brings its Python**, which the image does not promise to recipes.
- **One transfer, shared with the program for GOG, takes the place of both stores' own downloaders**, whose faults are in the table above and in 0065. New and changed files are written apart, with what the old version already holds, and checked against the digests of the store. They take their place together once all are right, so an old version is never written in, even hard-linked. A journal names the pieces that are on the disk: a transfer goes on inside a file, however it was stopped. A wrong piece is fetched again a few times and a wrong file once, then refused, and a server that stays away ends the request.
- **A record beside the game says what its directory holds.** An update trusts it for the files that do not change, and checks their size alone. Without the record every file is read and checked, which is how a game is repaired.
- **Only what the player owns is listed.** No shop, no price, no purchase, no free game claimed for them.
- **Nothing is circumvented.** A game that refuses to start without its store's client, or on this system, does not run.

### Signing in
- **On the console, with the controller.** The store's own page, behind its row of "Add", opens Epic's own sign-in page in a web view of Hearth's, with the pointer of 0056 and the on-screen keyboard. The view takes no address, starts from an empty profile each time, lives in a unit of its own and stays on the hosts the recipe names. It closes on the answer, one named field of one named page: the store's program gets that and no cookie, script or content of a page. The password goes to Epic's page, and only the session is stored.
- **What may ask for more.** Epic can send a code by e-mail, read on another device: an account is made elsewhere too. `experience.md` gains both as one exception: having an account of a store. If the checks of the page against robots cannot be passed with a controller, the store is not offered, as 0020 asks.
- **What it costs.** WPE WebKit takes 146 MiB installed, and Qt WebEngine 283. It is a large part to keep up to date, in the image, for one page. The sign-in pages of public Wi-Fi networks need the same view, which is why it is Hearth's and not each store's.
- **A phone in its place, later.** Once "Companion screen" brings its link, a phone can open Epic's page and send the code, as [0053](0053-catalogues-for-every-player.md#easy-to-add) does for an address. Typing that code with a controller is not offered.
- **One account for the console**, linked to the profile that signed in. The token and the saves of the account serve that profile only. The others play the same games as offline, with saves of their own. An offline game is given the name of the profile that plays, and the number of the account, which some games name their saves by.
- **Signing out** ends the session and stops its transfers. The installed games stay, and start offline.

### Games
- **An installed game is a game**: a tile, its cover, its details, its saves in each profile, as if it had come from a drive. The name of the store shows in its details and on its page of "Add", nowhere else.
- **Its id** is the SHA-256 of `hearth store 1\n`, the `id` of the recipe, a line feed and the store's name for the game. It stays the same through updates and on every console. The same game brought from a drive is another one, since nothing says that its files are the same.
- **Files.** The store writes in `incoming/`, seen at a fixed path in its unit, and a game enters the library whole, by the moves of [0031](0031-games-of-several-files.md). It is run by [`hearth-pc`](0037-the-engine-for-windows-games.md).
- **Transfers** are those of 0051. Pausing freezes the download where it is. After a restart of the console, it goes on from the last pieces noted in the journal.
- **Add-ons the player owns** are listed in the game's details and installed into it.
- **A title that needs another store's client** is listed greyed, with "Needs another store".

### Updates
- **They follow 0055**: an overlay over the present state, then a new state beside the previous one, with the way back. Never a hard-linked copy that the store writes in, for the reason measured above.
- **The room** asked for is the size of the files that change, not that of the download.
- **Looked for with those of the system** ([0049](0049-updates-over-the-network.md)), under the same switch, and installed when the player accepts. An older version always starts.

### Starting a game
- **It never waits for the network.** With one, the store has a few seconds to give the arguments, then the game starts offline.
- **A second engine of Hearth's** runs these games: `hearth-pc` again, with a manifest that sets `network = true`. The network so stays a property of the engine, as 0020 wants, and a game from a drive still has none. 0020 closes the local address to such a unit, and 0037 says that Windows programs talk over it: the unit gets a network namespace of its own, with a local address that leads to nothing of the console, as in [0064](0064-steam-as-valves-own-client.md#the-sandbox). Until this, the conditions of 0020 and a microphone out of its reach (0041) are proven, every game starts offline.
- **A game that Epic does not mark for offline use** says so in its details: "May need the Internet".
- **The token is an argument of the game** and works once. It reaches `hearth-pc` through a file of the unit that only it reads, never in the command or the properties of the unit, nor in a log. The proof of ownership is a file, the only one of the store that the game's unit sees, read-only, deleted when the game ends.

### Saves
- **Before a start and after a clean end, when there is a network.** Neither the start nor the return home waits for more than a few seconds.
- **Dates decide nothing.** Hearth records what the console and the store held when they last agreed. One side changed: it is copied to the other. Both did: the player chooses. Whatever is replaced is kept first, as [0046](0046-saves-and-profiles-across-consoles.md) wants. "Stores" comes before "Local sync", so it builds that part of 0046, the revisions and the earlier saves, for the folders a store knows, taken together as one save.
- **For "Local sync", a save that came from a store is one more change** made on this console: it gets a revision that comes from the one it replaced. Two consoles that both use the store and "Local sync" can then be asked which save to keep, since the rest of the player's layer differs. That record settles it.
- **The folders** are those the store declares, looked for in the player's layer of the game. A store that keeps no saves declares none, and nothing is said of it.

## Alternatives rejected
- **Waiting for Epic's client**: no date, and nothing says that a controller can drive it. It is looked at when it comes.
- **Epic's Windows client through Proton**: windows made for a mouse, a second launcher on screen, and more memory than some games.
- **Heroic**: a desktop application around the same Legendary.
- **[`egs-api`](https://crates.io/crates/egs-api)**, a client in Rust (MIT): it knows the account and the lists, not the installation nor the updates, and presents itself as the same launcher.
- **Legendary's command line**, one call for each action: its progress is a text for people, which changes with it, and it contacts its own server.
- **A client of Hearth's own**: the same standing towards Epic, and every change of theirs to follow alone.
- **The store in the image**, as this record first proposed: every console would carry a client that Epic's terms neither allow nor name, and withdrawing it would take a new version of the system.
- **The store in a catalogue**, as 0052 would have it: the console would have to bound a store that nobody reviewed, with an account and programs of its choice, and the player would add a catalogue that Hearth cannot name.
- **The store as an app** of 0041: an app cannot put games in the library. It would be a launcher on a console.
- **The store as a player engine**: hidden behind developer mode, with games that a second engine for Windows would run.

## Consequences
- Once accepted, `experience.md` gives the pointer its second use, the sign-in page, and the exception for the account. 0052 and the format of its list gain the type.
- **A new repository** in the organization, which the project owner makes when the program is ready to be published.
- **A store brings programs that no recipe pins**: the games. They are what the player bought from it, checked against its digests, and they run in the sandbox of any Windows game.
- **On the page "Add"**, the row "Stores" of 0051 is always there. Its page has the stores of Hearth's list, to install, and Steam, to turn on, in place of a page of Settings. A store that is installed or turned on has a row of its own.
- The milestone gives in this order: the contract, with a store made for the tests; the list and the installation; starts and updates; saves; the web view, which can be built beside them.
- **Its scenario** needs neither Epic nor an account: a store of the tests, installed from the signed list of the tests, whose server is in the harness. With a controller alone: an account signed in, a game installed, the download cut by a restart and resumed, a damaged piece refused, the game played with the network cut, updated, brought back, and its save found on a second console. One changed on both asks. The store then leaves the list and stays installed, is removed, and the game still starts.
- **The program for Epic has its own tests**, in its repository, against a server that answers for Epic. Those of the transfer cut it at each of its steps.
- **An account is needed once, before a release of that program**, to try the real sign-in, one game that runs offline and one with saves at Epic. A free game is enough.
- To prove: a download frozen for hours, whose addresses at Epic may have expired; Epic's page in the web view, with its checks against robots; games with an anti-cheat, whose Linux parts Proton does not hold.

## What would change it
Epic refusing third-party clients, or a claim: the store leaves the list, and the installed games stay. A store that the contract does not fit. Epic's own client for Linux, driven by a controller. Legendary dormant again.
