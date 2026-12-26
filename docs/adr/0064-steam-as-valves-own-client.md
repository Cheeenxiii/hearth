# 0064: Steam: Valve's own client, one program in front like a game

Status: proposed (2026-12-25), not built. It comes after the stores of [0063](0063-stores-installed-apart.md). Completes [0020](0020-offline-first-and-player-engines.md), and would amend it (the network of a store), [0051](0051-one-place-to-add-games-and-apps.md) (turned on from "Add", its downloads not in the list) and [0032](0032-windows-games-through-proton.md) (gamescope, for this one program).

## Context
[0020](0020-offline-first-and-player-engines.md) chose Valve's official client, downloaded when the player turns Steam on. Left open: the terms, signing in with a controller, the sandbox, and how the client and its games fit Hearth.

**The terms.** Valve's [agreement](https://store.steampowered.com/subscriber_agreement/), read on 2026-12-25:
- It may require the client to run, and a connection.
- It forbids imitating the protocols of Steam, and driving Steam with scripts or bots.
- The packages of the client are under the same agreement, which gives no right to distribute them. The licence of the image that restores a Steam Deck [forbids to preinstall that image](https://store.steampowered.com/steamos/download/?ver=steamdeck) without Valve's.

So there is no other client than Valve's, and none in the image.

**The client was started** in a container, by an ordinary user, on an X server without a GPU, with `-gamepadui` and no account:

| Seen | |
|---|---|
| Download | 505 MB; 3.2 GiB on the storage |
| Time | The sign-in screen less than two minutes after the first start, on a fast network |
| Signing in | A code to scan with Steam's application, or a name and a password. The screen shows the buttons of a controller |
| Its own sandbox | It runs in a container that it starts itself, which needs user namespaces |
| Memory | Some 2 GB on the sign-in screen, parts shared between its processes counted several times |
| Display | X11 only, with messages meant for gamescope, the compositor of SteamOS |
| Network | Three TCP ports on the local address, and one UDP port open to the network, for the discovery of devices |

**Offline**, Valve [asks](https://help.steampowered.com/en/faqs/view/0E18-319B-E34B-B2C8) that the player signed in once with "Remember me", and that each game was updated and started once online. It publishes no limit of time. A game that needs another launcher or a connection does not start.

## Decision
### What it is
- **Steam is one program in front, like a game.** One unit holds the client and the games it starts: Steam starts its games itself, with its own Proton, and ends with them.
- **It is turned on from the row "Stores" of the page "Add"**, where a dialog says that it comes from Valve, under Valve's agreement, and how much room it takes. Hearth then downloads the installer from Valve over `https`, checks it against the signature of Valve's repository, whose public key is in the image, and lets the client bring the rest and update itself.
- **In a directory of its own**, with its games, outside the library. Turning Steam off deletes it, after a dialog that gives its size.
- **Only its controller interface is started**, never the desktop one.

### On the console
- **First step: a tile "Steam" on Home.** It opens the client where the player left it. HOME, quick access and closing work as with any game.
- **Second step: a tile for each installed game**, read from the files in which Steam lists what it installed. Opening one asks the client, with its own `-applaunch`, to start it. Two things gate this step. Whether one start for one press of the player is the automation that the agreement forbids is to be settled first: it is the client's own command, and it replaces no act of the player, but the wording is broad. Steam's screens may also show for a moment: how much of them is measured before this step is accepted, since the player must not feel that a second console is behind the first.
- **Buying, installing, updates, saves and friends stay in Steam.** Its downloads are not entries of [0051](0051-one-place-to-add-games-and-apps.md): nothing lets another program follow and pause them, and the agreement refuses to have it driven.
- **Its room** is counted as used wherever Hearth checks what is left. Hearth cannot hold it to the 512 MB kept free: a quota on its directory is to be tried, and otherwise the storage page says how much it takes.
- **When the player leaves for Home**, Steam is paused whole, as any game, with what it downloads. An unfrozen client would still read the controllers. So Steam downloads only while it is in front.
- **An account of Steam is one for the console**, as in 0063. Steam's own accounts and family sharing are the player's to use inside it.

### How it is shown
- **gamescope, inside the unit, between the client and Hearth's compositor.** The client speaks X11 and expects gamescope to place its screens, its overlay and its games. Hearth's compositor sees one ordinary window. gamescope is free (BSD), 4 MiB, and brings Xwayland. [0006](0006-in-house-smithay-compositor.md) excludes it as the compositor of the console, which it is not here.
- **HOME stays Hearth's.** The client gets the virtual controller that every game gets, without its HOME button. How its own menu opens without that button is unverified.

### The sandbox
- **That of a game, with the network and user namespaces**, once the conditions of 0020 for a network are proven and the microphone is out of its reach ([0041](0041-recipes.md)). It sees its own directory only.
- **It listens in a network of its own.** The ports on the local address are how the parts of the client talk to each other, and the other serves to be found by devices. The unit gets a network namespace made without privileges, with `pasta`, which forwards nothing inwards and is told not to lead to the console's own local address, as it does by default: the client reaches the Internet, and nothing reaches the client. `pasta` runs in a unit of its own, which keeps the address filter of 0020. The unit of the client, which has no other way out, goes without it, since its parts talk over the local address of their namespace. The rule of 0020 then holds for the console. Unverified. If it cannot be done, Steam waits for a design that can.

## Alternatives rejected
- **SteamCMD, or a free client that speaks Steam's protocols**: the agreement forbids it, the player's password would go through it, and most games ask for the client anyway.
- **The client in the image**: Valve does not allow it, and it updates itself.
- **Xwayland in Hearth's compositor**: it would become a window manager for X11, which 0006 excludes, for one program that already has its own.
- **Flatpak's Steam**: made by volunteers, with a second sandbox and a second runtime.
- **Steam's games run by `hearth-pc`**: most of them look for the client, and getting around that would circumvent a protection.

## Consequences
- **It cannot be proven by the usual scenario.** No server can stand in for Valve's. The milestone closes for Steam with two parts: in CI, Steam turned on and downloaded, no port open on the network, and Steam turned off with its room freed; then, by hand on a machine with a GPU, which gamescope needs, and an account: the player signed in with a controller, a game installed, played, paused, and started again without a network.
- `-applaunch` and the files that list the games are Valve's to change, and Hearth follows.
- To prove, before anything is built, in this order: gamescope inside Hearth's compositor on a real GPU, as it stops on the software one ([0032](0032-windows-games-through-proton.md)); the client's container inside the sandbox of a unit; a controller in a game of Steam without access to its real device; freezing the client and its games, then waking them; a start without a network on an account that signed in before.
- An ARM console has no Steam until Valve publishes its client for it.

## What would change it
Valve offering a licence to preinstall the client, or an interface for other programs to list and start games; gamescope unable to run inside another compositor, which would leave Steam out.
