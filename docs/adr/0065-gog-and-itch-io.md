# 0065: GOG and itch.io, two more stores of the same kind

Status: proposed (2026-12-25). Not built. The project owner wants GOG, and perhaps itch.io. Rests on [0063](0063-stores-installed-apart.md), whose contract was widened to fit both, and would extend its [exception](0063-stores-installed-apart.md#in-hearths-own-list) to Hearth's own list, one decision for each store.

## Context
0063 was written for Epic. Its place for a store is only worth building if it holds others. GOG sells its games without protection, with installers to keep. itch.io is where independent authors publish, often for free, and often for Linux too.

### GOG
- **No client for Linux yet.** GOG [announced one](https://www.gamingonlinux.com/2026/11/a-new-gog-galaxy-is-coming-in-2027-with-full-linux-support/) for 2027, part of a new Galaxy for every system, which stays optional. Nothing is said of a controller.
- **The tool.** `gogdl` (GPL-3.0, in Python), the part of Heroic that talks to GOG: 1.4.1 was read and run. It signs in, downloads, updates by pieces or by patches, and moves saves.
- **Signing in** is a page of GOG that ends on an address with a code in it, as with Epic. The tool uses the identity of Galaxy.
- **Offline.** A start needs no account and no token. A file of the game names its program and its arguments. Some old games start through DOSBox or ScummVM, which come with them. Only the parts of a game that use Galaxy need it running: scores, achievements, some games of several players.
- **Saves.** Those of games that declare folders, sometimes several, each file apart, with dates and digests.
- **Linux versions** come only as installers, outside the system that gives the updates.

The downloader was run without an account, against a local server with two versions of a made-up game of 33 MiB:

| Tried | Result |
|---|---|
| An installation killed, then started again | Right, but only whole files are kept: 33 of the 34 pieces were asked for in the second run, after 16 in the first |
| An update of a hard-linked copy of the game | The new version is right, and **the old one is damaged**, as with Legendary |
| A piece damaged by the server | Noticed, and asked for again without end: still running after 40 s |
| The server gone | Still running after 45 s, with 92 requests. In each round of five tries, all but the first ask for an address that does not exist, since the name of the piece is added to it again |

**The terms say more than Epic's.** The [agreement](https://support.gog.com/hc/en-us/articles/212632089-GOG-User-Agreement), last changed on 9 March 2026, could not be opened from here. An undated [copy](https://gitweb.gentoo.org/repo/gentoo.git/plain/licenses/GOG-EULA) was read, and a [note of another project](https://github.com/zarcsis/OpenSacred/issues/2598) that read the version of March 2026 is reported to quote the same clause. The copy forbids, in its section 11, software that interacts with GOG's services, and names "unauthorised third party programs that intercept, emulate, or redirect" what GOG and its services say to each other. It names the emulation of protocols too, and calls a breach of these rules a serious one, which can suspend or end the player's access to GOG and to their games there. For changing or studying GOG's own software, the same section invites people to ask for a permission, and says that GOG wants to open its protocols some day. `gogdl` has none that was found. Heroic does this in public since 2021, and no statement of GOG against it was found.

### itch.io
- **It has a way for other launchers.** Its manual has a page on [building a launcher](https://itch.io/docs/butler/launcher-integration.html) with `butler`, itch.io's own tool, whose service signs in, lists, installs, updates and says what to start. The page was read through a search, since itch.io refuses the requests made from here. Its terms were not read. `butler` is [MIT](https://github.com/itchio/butler), and carries 7-Zip under the LGPL.
- **`butler` was run** (15.32.0, 23 MiB): its service answers over its standard input and output, so no port is opened. Its patches write inside the files: a hard-linked older version is damaged too.
- **Signing in.** itch.io [offers](https://itch.io/t/7114687/oauth-updates-authorization-code-flow-device-login-new-scopes) a code to scan with a phone, made for handhelds, to applications it approved. Without that approval, a page of the web.
- **Offline.** No protection, no token. Authors can use a key of itch.io in their game, which few need to start.
- **Saves are not kept** by itch.io.
- **What it holds is uneven.** Archives of any shape, installers, pages to play in a browser, games without a controller, several files for one game, and versions for Linux that often count on X11 (unverified: how many).

## Decision
### Both go through 0063
| | Epic | GOG | itch.io |
|---|---|---|---|
| Program | Legendary, as a library | Its own, with the identity and the names of languages of `gogdl` | `butler`, over its standard input and output |
| Transfer | The one of 0063 | The one of 0063 | That of `butler` |
| Sign-in | Page | Page | Code to scan, or page |
| Token at the start | Yes | No | No |
| Arguments at the start | From the store | From a file of the game | None, or from `butler` |
| Saves at the store | One folder | Several | None |
| Place in Hearth's list | Exception, decided | Exception, to decide | Its own way for launchers, once its terms are read |

- **A game of GOG or itch.io starts as one from a drive**, without a network. What asks for Galaxy is left out: the program that stands for it, [`comet`](https://github.com/imLinguin/comet), listens on a local port and would run beside each game.
- **`hearth-gog` speaks to GOG itself**, as `gogdl` does. The functions of `gogdl` hide failures, print on the standard output that the contract uses, and try without end, so as a library they would need a workaround for each. The program asks for new addresses when they expire, and takes both ways GOG publishes games, the present one and the former.
- **Some games ask for a script of GOG** when they are installed, or for files of its installer. The game is installed without them, and how many games need them is to be found with real ones.
- **Games that start through DOSBox or ScummVM** are refused at first when their installation starts, before their files are downloaded, since GOG's list does not tell them apart: [0037](0037-the-engine-for-windows-games.md) does not take them.
- **The Windows version first.** That is the one GOG updates, and the one `hearth-pc` runs. `hearth-gog` takes no other. A Linux version of itch.io is taken when there is no other, and only when it can draw on Wayland and uses the libraries of [0041](0041-recipes.md#the-engine-hearth-native): `hearth-native` then runs it.
- **itch.io lists what can be played here**: a version for Windows or Linux to download. A page to play in a browser is not one. A game whose page does not say that it has a controller is listed with "May need a keyboard or a mouse".
- **Installers to keep are the way that depends on nobody.** The player can put GOG's installers on a drive and import them ([0054](0054-installers-of-windows-games.md)), without any of this. No installer of a store was tried with it yet.

### The order
1. **GOG.** Its games ask for no network, no token and no file of proof, so not the parts of 0063 that are hardest to prove. The sign-in page and a download whose addresses expired remain. It is the store that fits an offline console best, and shows the contract with the least.
2. **Epic**, which adds the token and the network of a game. Its program is the most advanced.
3. **itch.io**, with a page of the web to sign in, unless it approves the code to scan by then.
4. **Steam** ([0064](0064-steam-as-valves-own-client.md)), which goes another way and needs a real GPU to be tried on.

Whether `hearth-gog` is listed despite those terms is the project owner's decision, taken when the program is ready: the account of the player is at stake, not only the project. The dialog of its installation says so. If it is not listed, GOG waits for its own client, and Epic goes first.

## Alternatives rejected
- **Waiting for Galaxy on Linux**: 2027 is a year, not a date, and it is a client with a screen of its own. It is looked at when it comes.
- **`lgogdownloader`** for GOG: it downloads the installers, without updates by pieces.
- **`comet` in the unit of each game**, for scores and achievements: looked at once games of several players are.
- **One program for the three stores**: a claim against one would take the others with it, and each has its own tool and its own pace.
- **The key of an itch.io account typed by hand**: a long text, with a controller.

## Consequences
- Two more repositories, made by the project owner when each program is ready.
- Each program has its tests against a server that answers for its store, and an account is needed once before its release.
- The scenario of 0063 covers what is shared. Its test store gains a game without a token, and one with two folders of saves.

## What would change it
GOG refusing such programs in words that name them, or its own client. Terms of itch.io that forbid such a launcher. A Linux version that the player would want over the Windows one.
