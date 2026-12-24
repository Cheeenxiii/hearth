# 0053: Catalogues are open to every player, player engines stay in developer mode

Status: accepted (2026-12-24). Amends [0041](0041-recipes.md), which kept every recipe in developer mode, [0020](0020-offline-first-and-player-engines.md), under which unreviewed code runs only there, and [0047](0047-a-phone-as-second-screen.md), whose page acts on the game in front only. Extends [0051](0051-one-place-to-add-games-and-apps.md), whose page holds the catalogues. Nothing of it is built: it is part of "Developer mode and polish".

## Context
0041 calls a source what the player reads as a catalogue: a list of recipes that someone publishes and the player adds. It put all of them in developer mode and left opening them to every player as a decision of its own.

The project owner took that decision: catalogues, with the apps and native games they hold, are no longer hidden behind developer mode, and adding one must be easy. Player engines stay there.

Developer mode was never a protection: 0020 calls it a rule of the shell, on a console that belongs to its player. It did three things that now have to be done otherwise: nobody met unreviewed code without looking for it, a dialog said what it meant, and the player who never asked saw no technical word.

## Decision
### Open, and never suggested
- **Catalogues need no mode.** The row "Catalogues" of the page "Add" is always there. A game or an app from a recipe, of a catalogue or of a drive, is installed, shown and updated like any other.
- **Hearth still ships, names, suggests and links none**, in its code, its image and its documentation, the project owner's own included. The page is empty until the player adds one, and says only how that is done. There is no example address, no number of known catalogues and no search for them.
- **Recipes of `type = "engine"` stay in developer mode**, with the `.hearth-engine` archives and the files imported for an engine. While it is off, a catalogue neither lists nor counts its engines, and none is installed, looked up or announced for an update, whatever it came from. The type in `recipe.toml` decides, and a recipe whose index says another is refused. They open the player's own files with a program that Hearth does not know, which is where 0020 sees the risk of leading to a circumvention.

### What protects the player
- **One warning, when a catalogue is added.** The dialog shows its name and its address, and says that Hearth does not check what it offers, that its publisher answers for it, that what it installs is kept apart from the rest of the console, and that the console will look there for updates while that search is on. "Cancel" has the focus.
- **A recipe on a drive belongs to no catalogue**: the dialog of its installation gives the same warning each time.
- **Who publishes it stays visible**: the dialog of an installation and the details of a game or an app say "From <catalogue>, not checked by Hearth". The rest of 0041's dialog does not change: network, drives, licence, who built it. The tile on home has no mark.
- **The sandbox now protects every player**, not only those who asked for risk. What 0020 and 0041 leave unverified about it becomes a condition: no recipe is offered before the scenario shows that a game reads no other game's save, and none with a network before the microphone, the console's own services and the address filter are proven as 0020 asks.
- **Removing a catalogue** keeps what it installed, without updates, as in 0041.

### Easy to add
All of these end at the same dialog, and nothing is added before it.

- **A short address.** The player types `example.org`, without `https://`. An address without a path is looked for at `/.well-known/hearth/`, one with a path where it says. Redirections are followed, over `https` only; when they lead to another host, the dialog shows both addresses. The one kept, and recorded as the origin of 0041, is the one the player gave. A wrong address says that no catalogue was found there, and keeps what was typed.
- **A USB drive.** A `.hearth-source` file is offered when the drive is plugged in: its notice reads "USB drive connected · a catalogue to add", and the drive's page has a row for it. Without a network the catalogue is added by its address, and its name and content show at the first connection: until then the dialog and the page have the address alone. A name that [0052](0052-hearths-own-apps.md) refuses then keeps the content hidden, and the page says why.
- **A phone**, once "Companion screen" brings its link: the page "Add a catalogue" shows a QR code, and a phone the player added can send an address to the field. The player reads it on the console and confirms with a controller, because the page of [0047](0047-a-phone-as-second-screen.md) could be changed by someone who controls the network. It is the one thing that page sends outside a game, only while this one is open.

## Risks
- **More players, less warning by habit.** A catalogue that lists a bad program now reaches people who never chose a mode for it. The sandbox, the warning and the name of the publisher are what remains. An app with a network and the drives can send out what a drive holds, as 0041 says.
- **A program may be an emulator under the name of an app.** Hearth cannot tell, and checks nothing. Such an app gets no game of the library and no system of its own; it is what its author and its catalogue publish.
- **The legal ground of 0041 is thinner.** Sources were weighed as a tool for players who had asked for a developer's one. Open to all, a claim that Hearth makes unlawful programs easy to find is easier to make. What stands against it: no catalogue is named, engines are left out, and Hearth holds no list. The project owner accepts it, as in 0041, without a lawyer's opinion.
- **The owner's catalogue** answers for more people too, under the refusals of [0041](0041-recipes.md#a-catalogue-by-the-project-owner), which do not change.

## Apps of the project that go to a catalogue
An app of the project can be published in a catalogue instead of [Hearth's list](0052-hearths-own-apps.md), for instance when it is about the games of one maker. It then has the rules of any recipe there: that catalogue's refusals, "not checked by Hearth", no `hearth-` id. Access to saves (Saves for apps) is asked by a recipe and granted by the player, game by game, whatever the origin: such an app loses nothing. An app that Hearth did not review can ask for it too, which is why it only ever proposes saves, and the earlier ones are kept.

## Alternatives rejected
- **Turning developer mode on while adding a catalogue**: the mode would mean nothing any more, and engines would come with it.
- **A warning at each installation from a catalogue**: read once, then pressed away. The name of the publisher stays instead.
- **Engines too**: refused by the project owner, for the reasons above.
- **A list of known catalogues, or a short code for each**: Hearth would name them.

## Consequences
- The scenario of "Developer mode and polish" adds a catalogue of the tests by its short address and from a drive with developer mode off, installs an app from it, and finds its engine only once the mode is on.
- `/.well-known/hearth/` is not a registered name (RFC 8615): it is registered, or replaced, before the first release.
- `hearth-native`, the tab "Apps" and the pages of recipes no longer depend on the mode.

## What would change it
The legal opinions that 0041 names; harm done by a program from a catalogue that the sandbox should have stopped.
