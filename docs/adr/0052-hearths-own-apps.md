# 0052: Hearth offers its own apps, signed, without developer mode

Status: accepted (2026-12-24). Amends [0036](0036-networkmanager-for-an-optional-network.md), under which a connected console asks nothing outside by itself, and [0041](0041-recipes.md), under which Hearth ships no source, nothing from a recipe is shown outside developer mode and no index is read in the background. Extends to apps the search for updates of the system, which M7 brings. Nothing of it is built: it is part of M8.

## Context
The project makes apps of its own, in repositories of their own: a film client today, others later. Under 0041 a player would have to turn developer mode on and type the address of a source to get them.

The rules of 0041 and [0020](0020-offline-first-and-player-engines.md) exist for programs that Hearth does not review: it does not want to answer for them, nor lead to one that circumvents a protection. Neither reason holds for code the project writes, reviews and publishes itself. The project owner decided that Hearth offers these apps to every player, and that everything else keeps its rule: community recipes, the owner's [catalogue](0041-recipes.md#a-catalogue-by-the-project-owner) included, are neither shipped, named nor suggested, and need developer mode.

The project owner also decided that the console looks for updates periodically, with a switch and a small notice, for the system and for apps.

## Decision
### What the list holds
- **Apps of the project only**: their code is in its repositories, changed under its rules, built by its CI from public sources. A program by someone else is never listed, not even rebuilt or changed by the project. The libraries an app brings are named with their licences, as in any recipe.
- **Of `type = "app"` only.** The shell refuses a game or an engine from this list, so it cannot grow into a catalogue.
- **Each app is reviewed before it is listed**: what it reads, what it sends over a network, its licences, and the names and marks it shows. The project answers for what it lists, unlike for a source the player adds. An app that works on the saves of games also waits for M23, which gives it access to them.

### Where it comes from
The list is a source in the format of 0041, with a signature.

- **The image holds** its address, the public key and a copy of the list and its recipes, as they were when the image was built. So the page shows the apps on a console that never had a network, and says how to get them: online, or from a drive.
- **Online**, it is in a repository of the project made for it, read at the latest release of that repository on GitHub, as M7 plans for the system. The programs are in the releases of their own repositories.
- **From a drive**, each release offers one archive to unpack on it, with the signed list, the recipe and its downloads. The shell takes a recipe of a drive as one of Hearth's when its SHA-256 is in a list with a good signature: the one it has, or the one beside it. The app then installs without a network and without developer mode. Any other recipe follows 0041.
- **One origin.** An app of the list comes from the list, whatever carried it. The dialogs of 0041 for a recipe from a drive, about its saves or an older revision, do not apply: an older one is not installed.

### Signature
- **The chain.** The image, verified by dm-verity, holds the key; the key signs the list, `index.toml`, as a detached OpenPGP signature that `gpg` checks before the file is read; the list has the SHA-256 of each recipe, and each recipe those of its downloads.
- **A key of its own**, not that of the system's updates: apps are published more often, and whoever stole this key could publish an app in a sandbox, not a system. Both belong to the project owner, and neither is in CI. The image can hold two, for the time of a change.
- **The list has a number that only grows.** The console keeps the highest it has seen and ignores an older list, so nobody brings back a version with a known fault. A drive prepared earlier still installs an app whose recipe is the one in the current list. When the recipe has changed since, the drive's page shows the app greyed, with "A newer version is needed".

### What the lack of developer mode changes
- **Not the rights.** An app of the project runs in the sandbox of any recipe, with the same limits. A signature says who made a program, not that it has no fault. `network` and `drives` are declared as by any app, and the dialog of an installation says so. No app has a network before the microphone is out of its reach, as 0041 asks.
- **What is shown.** These apps, the tab "Apps" and the engine `hearth-native` are there with developer mode off. Turned off, it hides what other sources and drives installed, and [their transfers](0051-one-place-to-add-games-and-apps.md#the-list-of-transfers).
- **The words.** The dialog says "Made by Hearth" in place of the warning that nothing was checked.
- **The identity.** Ids that start with `hearth-` belong to this list, those of recipes, of `[shared]` data and of player engines. A recipe or an engine from elsewhere that has or names one is refused, even in developer mode: under 0041 it could have taken over the sign-ins of the app, or joined its data, after one dialog. An author who tries a build of such an app gives it another id.

### Looking for updates
- **One switch, one moment, one kind of notice**, those that M7 brings for the system, whose record settles the place of the switch, its first value and how often the console looks. When the console looks for the system, it also reads the list of Hearth's apps and, in developer mode, the sources from which something is installed. It reads no other source.
- **Nothing is downloaded or installed by itself.** The notice says that an app can be updated, or how many can, once for each version. The update is in the app's details, and becomes a [transfer](0051-one-place-to-add-games-and-apps.md#the-list-of-transfers) once accepted.
- **With the switch off**, a source is read when the player opens its page, as in 0041.
- **A source the player added learns more**: that this address looks regularly. The dialog that adds a source says that the console will read it from time to time while the switch is on. The requests still carry no identifier.

## Risks
- **The project answers for these apps**, to rights holders too. An app about the games of one maker, or that changes their saves, is where a claim is most likely, and offering it from every console exposes the whole of Hearth and not that app alone. The review above decides app by app, and one that is contested leaves the list without a new system.
- **A stolen key** is revoked only by a new version of the system. Until then a console that takes a signed list from the thief can install a bad app, with the network and the drives if the player accepts. The thief also needs the project's account, or a drive in the player's hands.
- **An app removed from the list stays installed**, without updates. Hearth deletes nothing on a console.
- **One host.** The list and the apps are on GitHub, as the system is. A drive works without it.

## Alternatives rejected
- **The apps in the image**: they would take room in slots of a fixed size ([0027](0027-verified-system-in-two-slots.md)) on every console, and change only with the system.
- **The list in the image alone**, without a signature: a fix to an app would wait for a new system.
- **HTTPS without a signature**, as for the sources of 0041: enough when the player chose the server and was warned, not for what Hearth offers. A drive would also have nothing to prove itself with.
- **One key for the system and the apps**: one theft would give both.
- **More rights for the project's own apps**: a fault in one would reach the console, and the sandbox costs them nothing.
- **Offering the owner's catalogue the same way**: its programs are not reviewed by Hearth, and the reasons of 0020 and 0041 stand whole.

## Consequences
- M8 gains the list, its signature and its page, and carries them out before the sources of players, whose format they share. The scenario gives the test image a list signed with a key made for the run, as for [updates](0028-updates-and-installation-by-systemd.md), and a server of the harness. It installs an app of the tests, with developer mode off, from a drive and from a network, and refuses a list changed after its signature, an older one, and a recipe from elsewhere with a `hearth-` id.
- The release of an app needs its key, which the project owner makes, as that of the system. Until the image holds a first signed list, the row of the page "Add" is hidden, since it would lead to nothing.
- A repository for the list is created with M8.

## What would change it
A legal opinion or a claim against an app that the review let through; a second party whose apps the project would want to offer, which would need rules for code it does not write.
