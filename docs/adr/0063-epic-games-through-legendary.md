# 0063: Epic: the player's games through Legendary, kept by Hearth like any other

Status: proposed (2026-12-25). Whether Hearth itself offers this store, given what its [terms](#what-the-terms-say) leave open, is the project owner's decision. Not built. Completes [0020](0020-offline-first-and-player-engines.md) (a store in two parts), extends [0051](0051-one-place-to-add-games-and-apps.md) (its row and its transfers) and [0055](0055-updates-and-add-ons-of-imported-games.md) (updates of a store's games), would amend [0031](0031-games-of-several-files.md) (the id of a store's game), 0020 and [0037](0037-the-engine-for-windows-games.md) (the network of a Windows game), and would extend [0056](0056-a-pointer-moved-by-the-controller.md) (the pointer on a sign-in page).

## Context
"Stores" opens with Epic. [0020](0020-offline-first-and-player-engines.md) named Legendary and left four things unverified: that the terms allow it, that a player can sign in with a controller alone, what works offline, and how a store fits the library.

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
- **The [agreement of the store](https://cdn1.epicgames.com/eulatracking-download/egstore/en/v3/r1/05bdd7338f5ffb236fdb042a42ce2e3a.pdf)** names no rule about other clients. It licenses the games for personal use on one device at a time, forbids any use it does not expressly authorise, and forbids reverse engineering. This copy is of 2021. The current one, said to be of January 2025, could not be read from here.
- **The [terms of service](https://cdn1.epicgames.com/eulatracking-download/epicgames_tos/en/v2/r7/08546c91b2759912512925987037a68c.pdf)** of September 2026 leave the store out and cover accounts and launchers. They forbid reverse engineering, programs that automate their use, and giving one's credentials to others. A version that applies from 21 January 2027 is reported, and not read.
- **So nothing allows it in words, and nothing names it.** What a rights holder could contest is that Legendary presents itself as Epic's launcher. Epic could close that door, or an account, without notice.
- **In practice** no statement of Epic against these clients was found, nor a confirmed ban for their use. Heroic, public since 2021, [calls a ban unlikely](https://heroicgameslauncher.com/faq).

## Decision
### Legendary, behind a service of Hearth
- **`hearth-epic`, a program of its own, is the store service of 0020.** It is a sandboxed user unit, started when something is asked of it. It has the network, listens to nothing, and keeps the account in a directory that no game sees.
- **It uses Legendary as a library**, unmodified and pinned by version and SHA-256 in the image, from a small program in Python that signs in, lists, downloads and moves saves, and reports in messages of Hearth's own. Nothing reads the text that Legendary prints. The rest of Hearth never meets it: the shell speaks to the service in terms of games, transfers and saves. A client by Epic that a controller can drive could take its place.
- **It asks nothing of Legendary's own server.** What that server gives, a newer identity of the launcher or the optional parts of a game, comes with a version of Hearth or not at all. A game is installed whole.
- **What Legendary lacks, the service does.** It checks every file against the digests Epic gives before a game counts as installed. It freezes the download when the network goes, and thaws it when it is back.
- **Only what the player owns is listed.** No shop, no price, no purchase, no free game claimed for them.
- **Nothing is circumvented.** A game that refuses to start without its store's client, or on this system, does not run.

### Signing in
- **On the console, with the controller.** A page of Settings opens Epic's own sign-in page in a web view, with the pointer of 0056 and the on-screen keyboard. The view has no address bar, lives in a unit of its own, stays on the hosts a sign-in goes through, and closes when Epic answers with its code. The password goes to Epic's page, and Hearth stores only the session.
- **What it costs.** WPE WebKit takes 146 MiB installed, and Qt WebEngine 283. It is a large part to keep up to date, for one page. The sign-in pages of public Wi-Fi networks need the same view.
- **A phone in its place, later.** Once "Companion screen" brings its link, a phone can open Epic's page and send the code, as [0053](0053-catalogues-for-every-player.md#easy-to-add) does for an address. Typing that code with a controller is not offered.
- **One account for the console**, linked to the profile that signed in. The token and the saves of the account serve that profile only. The others play the same games as offline, with saves of their own. An offline game is given the name of the profile that plays, and the number of the account, which some games name their saves by.
- **Signing out** ends the session and stops its transfers. The installed games stay, and start offline: the service, which writes their arguments, keeps the number of the account with them.

### Games
- **An installed game is a game**: a tile, its cover, its details, its saves in each profile, as if it had come from a drive. "Epic Games" shows in its details and on its page of "Add", nowhere else.
- **Its id** is the SHA-256 of `hearth store 1\nepic\n` and Epic's name for the game. It stays the same through updates and on every console. The same game brought from a drive is another one, since nothing says that its files are the same.
- **Files.** Legendary writes in `incoming/`, seen at a fixed path in its unit, and a game enters the library whole, by the moves of [0031](0031-games-of-several-files.md). It is run by [`hearth-pc`](0037-the-engine-for-windows-games.md), with Epic's number for the fixes of Proton.
- **Transfers** are those of 0051. Pausing freezes the download where it is. After a restart of the console, finished files are kept and one that was not starts over.
- **Add-ons the player owns** are listed in the game's details and installed into it.
- **A title that needs another store's client** is listed greyed, with "Needs another store".

### Updates
- **They follow 0055**: an overlay over the present state, then a new state beside the previous one, with the way back. Never a hard-linked copy that Legendary writes in, for the reason measured above.
- **The room** asked for is the size of the files that change, not that of the download.
- **Looked for with those of the system** ([0049](0049-updates-over-the-network.md)), under the same switch, and installed when the player accepts. An older version always starts.

### Starting a game
- **It never waits for the network.** With one, the service asks Epic for the token for a few seconds at most, then starts the game offline.
- **An engine of its own, `epic`**, runs these games: `hearth-pc` again, with a manifest that sets `network = true`. The network so stays a property of the engine, as 0020 wants, and a game from a drive still has none. Until the conditions of 0020 for such an engine are proven, every game starts offline.
- **A game that Epic does not mark for offline use** says so in its details: "May need the Internet".
- **The token is an argument of the game**, as Epic made it, and is written nowhere. The proof of ownership is a file, the only one of the service that the game's unit sees, read-only, deleted when the game ends.

### Saves
- **Before a start and after an end, when there is a network.** Neither the start nor the return home waits for more than a few seconds.
- **Dates decide nothing.** The service records what the console and Epic held when they last agreed. One side changed: it is copied to the other. Both did: the player chooses. Whatever is replaced is kept first, as in [0046](0046-saves-and-profiles-across-consoles.md).
- **For "Local sync", a save that came from Epic is one more change** made on this console: it gets a revision that comes from the one it replaced. Two consoles that exchange it both ways then hold the same content, and nothing is asked.
- **The folder** is the one Epic declares, looked for in the player's layer of the game.

## Alternatives rejected
- **Waiting for Epic's client**: no date, and nothing says that a controller can drive it. It is looked at when it comes.
- **Epic's Windows client through Proton**: windows made for a mouse, a second launcher on screen, and more memory than some games.
- **Heroic**: a desktop application around the same Legendary.
- **[`egs-api`](https://crates.io/crates/egs-api)**, a client in Rust (MIT): it knows the account and the lists, not the installation nor the updates, and presents itself as the same launcher.
- **Legendary's command line**, one call for each action: its progress is a text for people, which changes with it, and it contacts its own server.
- **A client of Hearth's own**: the same standing towards Epic, and every change of theirs to follow alone.
- **The store as an app from a catalogue** ([0053](0053-catalogues-for-every-player.md)): it would clear Hearth of a claim, but a sandboxed app cannot put games in the library. It would be a launcher on a console.

## Consequences
- Once accepted, `experience.md` gives the pointer its second use, the sign-in page.
- The milestone gives in this order: the service with its tests; the list and the installation; starts and updates; saves; the web view, which can be built beside them.
- **Its scenario** needs no account: a server of the harness answers for Epic, by the names and the certificate given to the test image, as `online-update` does for GitHub. With a controller alone: an account signed in, a game installed, the download cut by a restart and resumed, a damaged piece refused, the game played with the network cut, updated, brought back, and its save found on a second console. One changed on both asks.
- **An account is needed once, before a release**, to try the real sign-in, one game that runs offline and one with saves at Epic. A free game is enough.
- A file of tens of gigabytes that a power cut or a restart interrupts is downloaded again whole. If real games show it matters, the change belongs in Legendary, for everyone.
- To prove: a download frozen for hours, whose addresses at Epic may have expired; Epic's page in the web view, with its checks against robots; games with an anti-cheat, whose Linux parts Proton does not hold.

## What would change it
Epic refusing third-party clients, or a claim: the store leaves the next version, and the installed games stay. Epic's own client for Linux, driven by a controller. Legendary dormant again.
