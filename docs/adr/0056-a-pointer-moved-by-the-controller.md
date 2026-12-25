# 0056: A pointer moved by the controller, for installers that ask

Status: accepted (2026-12-24, project owner). The part on [games played with a mouse](#games-played-with-a-mouse) is proposed. Amends [0020](0020-offline-first-and-player-engines.md) (an installer may show its window), [0054](0054-installers-of-windows-games.md) (what follows an installer that asks), [0006](0006-in-house-smithay-compositor.md), [0032](0032-windows-games-through-proton.md) and [0035](0035-on-screen-keyboard.md) (the seat can have a pointer), and [0051](0051-one-place-to-add-games-and-apps.md) (an installer that asks leaves its import).

## Context
[0054](0054-installers-of-windows-games.md) runs the installer of a Windows game without a window. One that insists on a question fails, and the game can only be installed on a computer. [0020](0020-offline-first-and-player-engines.md) refused to show its window, with a pointer moved by the controller, as a desktop on a console. The project owner accepts it as a last resort: a game that the player owns and cannot install is worse than a pointer seen once.

What is known, from the pinned Proton (11.0-20261204) on the prototype's compositor and from the sources of its parts:
- **The windows are readable.** Installers made with NSIS, Inno Setup and MSI, started without the options that silence them, each showed one window, which the compositor enlarged to the height of the screen, or to its width, as [0032](0032-windows-games-through-proton.md) does for any small window. No answer was given to them: that compositor has no pointer.
- **A silent installer cannot be opened.** It draws on Wine's `null` driver, chosen when it starts. To be seen, it has to start again.
- **Wine draws the pointer itself.** Its Wayland driver takes a `wl_pointer` when the seat has one, and hands the compositor the picture of the pointer as a surface, unless the compositor offers to draw the usual shapes (`cursor-shape-v1`).
- **InputPlumber turns a stick into a mouse.** Its `mouse` target moves at a speed given by the stick, and a device profile, the mechanism of [0034](0034-button-layouts-of-games.md), says which stick and which buttons.

## Decision
### When it is offered
- **Every installer first runs without a window**, as in 0054, and most never show one.
- **Hearth offers to open one that stayed blocked**: it did nothing for the time 0054 gives. It leaves its import and becomes an entry of its own in the [list of transfers](0051-one-place-to-add-games-and-apps.md#the-list-of-transfers), which "needs the player": "This game asks questions before it installs", with the action "Answer". The player is never interrupted, and the other entries go on. The word "installer" is still not used.
- **One that ended with a failure can be opened too**, which goes further than the last resort that was asked for: some do not wait for an answer that cannot come, and fail at once. Its entry has failed, "Couldn't be installed", and offers "Open" beside "Remove", since its window may say why. One that was stopped, that lost its drive or its storage, or that left no game, is not offered.
- **An installer of a patch or an extension** ([0055](0055-updates-and-add-ons-of-imported-games.md)) that stays blocked is offered in the same way, over its game. One that fails is not: that is how it says that it is for another game.
- **It starts again from the beginning**, on an empty layer. The dialog that opens it says so, and which buttons do what.

### While it is open
- **It is in front like a game**, one at a time with the games: HOME goes home and freezes it, its entry brings it back, its next window comes to the front by itself after a last one that was there, a hold of HOME opens quick access, which can close it. What 0054 says of its end, of its storage and of an interruption still holds; only the watch for an installer that does nothing is off, since the player may be reading.
- **For the power key and the list it is a game, not a write in progress**: sleep freezes it, power off closes it, and it holds no turn in the list, so that a question left unanswered keeps nothing waiting.
- **Its unit is that of 0054 with the Wayland socket.** It still has no controllers, sound, graphics processor or network, so an answer that needs the Internet fails there too.
- **The buttons**, the same for every installer:

  | Control | Does |
  |---|---|
  | Left stick | Moves the pointer |
  | Confirm button ([0044](0044-confirm-follows-the-controller.md)) | Left click; held, it drags |
  | X (`context`) | Right click |

  A long text is scrolled by dragging its bar: InputPlumber cannot turn a stick into a wheel.

  Text is typed on Hearth's keyboard, opened from quick access, as 0035 decides for the fields of a program. A finger on a touch screen goes to the window as it does to any program.
- **When it ends, by itself or closed, the pointer goes with it.** Closed or cancelled, the game is not installed, and its entry offers it again while the drive is there.

### The pointer
- **The seat has a pointer exactly while a program that the shell opened for it is in front**, never over the interface, and not while quick access or the keyboard covers it. The shell says so with the program, by the sandbox engine `org.hearth.pointer` of its security context, as it does for an app ([0041](0041-recipes.md#dimming-and-sleep)): so the compositor knows before the program sees any global, and still does after the shell restarts.
- **The compositor still draws no cursor of its own.** It shows the surface the program gives it, at the scale of its window, and does not offer `cursor-shape-v1`. It parses no image.
- **The shell chooses, the compositor applies**: it loads a profile that moves InputPlumber's virtual mouse when the program takes the focus, and takes it back whenever the pointer goes, the keyboard and quick access included: the intercept mode of InputPlumber holds back only the events of a controller, so a stick that is a mouse would never reach the interface. InputPlumber gives a `mouse` target to every controller of a PC that it knows but one, to which a patch in the image adds it.

### Games played with a mouse
Proposed, for after the beta. The same pointer can serve a game that is played with a mouse, which 0032 leaves out.
- **The player turns it on for a game, in its options.** Nothing tells reliably that a game wants a mouse, and Hearth holds no list of them. The choice is kept with the game, like its button layout.
- **It is enough for games played with a mouse alone**: adventures, strategy, management. A game that hides the pointer to turn a camera also needs `pointer-constraints` and `relative-pointer`, which Wine uses.
- **It is not enough for games that need a keyboard as well.** Giving keys to the buttons is a larger piece, which needs its own record.
- **It comes with the stores**, which bring most of these games.

## Alternatives rejected
- **Showing the window from the start**: most installers need no answer, and the player would see Windows for nothing.
- **Bringing an installation that is stuck to the screen as it is**: Wine's driver does not change while a program runs. Running every installer on the compositor's display, with its windows hidden, was rejected by 0054.
- **The D-pad for Tab and the arrows, and a button for Enter, without a pointer**: enough for plain dialogs, but many installers draw their own buttons, which only a mouse reaches.
- **A pointer always there for PC games**: seen in games that never use it, and one that reads both would react twice to the stick.
- **The compositor working out the movement from the stick**: InputPlumber does it.

## Consequences
- Principle 5 of [experience.md](../design/experience.md#principles), no cursor and no window, has this one exception.
- The keyboard over a program, which 0035 planned with the engine for Windows games, had to be built first. It is.
- An installer that takes long, then asks, is run twice.
- A program made with another tool than the three of 0054 is still not offered. This makes it possible, since the player could answer it, but nothing yet tells such an installer from any other program.
- The installers come in "Developer mode and polish", whose list of transfers they need, before the beta. In its scenario, an installer of the tests that refuses to go on without a click and a typed word is installed with a controller alone, and no capture before or after shows a pointer.
- Verified with the pinned Proton: a click and a typed word install a game, and the pointer on the screen is Wine's. This Proton declares no field unless `WAYLANDDRV_IME` is set, and then declares it before its window has the focus, where the protocol says to do it after: the word arrives as keys, the first letter included.
- Unverified: the speed that suits a stick; controllers of several players at once; installers that need Direct3D to draw their window.

## What would change it
Players who meet installers that ask more often than not: silence first would then only waste their time.
