# 0038: HOME goes home, holding it opens quick access over a game that goes on

Status: accepted (2026-12-22), amended by [0041](0041-recipes.md#dimming-and-sleep) (idle timers under quick access of an app) and by [0063](0063-games-of-a-computer.md) (a computer's game goes on behind home). Extends [0012](0012-shell-protocol-input-and-outputs.md); amends [0011](0011-input-focus-in-the-compositor.md): in pass mode the intercept mode is written again only once HOME is released, and quick access no longer pauses the game.

## Context
A press of HOME opened a menu everywhere, and home was one entry of that menu. On a Nintendo Switch a press goes to the home screen and a hold opens a small menu of quick settings, which is what the project owner wants. Two effects on one button need the real times of its press and of its release, during play too.

InputPlumber 0.86.1, read in its source (`src/input/composite_device/mod.rs`, not run on hardware):

- With its default activation, Guide alone, a press in pass mode switches the device to "always" (to "gamepad only" since a patch of 2026-12-22, [0011](0011-input-focus-in-the-compositor.md)) and sends `ui_guide` at once; the release is sent when the button is released, whatever the mode then.
- Writing the pass mode sends a release for every event still held. The compositor wrote it 500 ms after the press, to return a device that InputPlumber had switched, so a held HOME got a made-up release at the very time a hold takes effect.
- Writing "gamepad only", which the compositor does when an overlay maps, makes up nothing.
- The image maps the quick button to an event for the shell in every mode, which switches none (0012).
- An activation of several buttons (`SetInterceptActivation`) sends its target event as a press and a release 80 ms apart, whatever the buttons do.
- Taking the controllers from a game releases what is held on its virtual gamepads (`clear_state`, `clear_gamepad_state`), so a game that goes on under a menu sees no button stuck.

The menu used to pause the game and offer to resume it. On a Switch the quick settings are an overlay: the system tells a game that it lost the focus for a dialog the game opened, for the HOME Menu and for sleep, and by default suspends it for the last two only ([libnx, `applet.h`](https://github.com/switchbrew/libnx/blob/master/nx/include/switch/services/applet.h)). Nintendo's own page says how to [open and close them](https://en-americas-support.nintendo.com/app/answers/detail/a_id/22321), and nothing of the game. Sony describes the PS5's control centre as reached [without leaving the game](https://www.playstation.com/fr-ch/support/games/customize-ps5-control-center/). That a game goes on, picture and sound, under either is inferred from these: no source says it in so many words, and neither was tried on a console (unverified).

## Decision
- **The shell tells the two apart**, with one constant (500 ms) and one timer of its state machine. A press released earlier goes home, on the release; one still held at 500 ms opens or closes the menu at that instant, and its release does nothing. `quick` opens and closes the menu on press. The compositor keeps forwarding `guide` and `quick` as they are.
- **The menu leaves the game running**, picture and sound, and takes only its controllers. It has no entry to resume: closing it is enough. It opens on Volume, on which A does nothing, with the settings first, then Close game. No entry leads home either: a press of HOME does, over the menu too, and a controller without HOME cannot open the menu either. What pauses a game is leaving it (HOME, Close game), sleep, and the two events that need an answer (critical battery, a lost controller).
- **Waking goes back to the game**: sleep closes the menu, and a game that was in front resumes on waking; so does one that a restarted shell finds paused in front. It resumes only once what was reported during the sleep is read, so a game that ended or lost its picture meanwhile does not.
- **No idle timer runs under the menu over a game**, as during play: the picture that would dim is the game's.
- **No release is made up during a hold.** In pass mode, the compositor writes the mode again 500 ms after the last HOME event, and never while HOME is held; only a change of focus writes it sooner. A device that goes away releases what it held. A game that comes to the front with no menu over it takes the controllers, whose buttons are released for the shell: the shell forgets a HOME still held then, which would otherwise read as a short press and leave the game.
- **One mechanism during a launch.** HOME never opens anything over a launch: it asks for the game to stay suspended behind home. The deferral of HOME before the spinner is gone.
- **The graph has two rules per node** ([schema](../design/navigation.md#schema), version 15): `home` for the press, in the shell phase only, and `menu` for the hold and `quick`.

## Alternatives rejected
- **The compositor telling a press from a hold** and sending two actions: a product decision in the compositor, which 0011 leaves to the shell, and a second timer next to the shell's own.
- **The menu on the release of a long press**: the player cannot know that the hold has lasted long enough.
- **Home on press, the menu 500 ms later over it**: every opening of the menu from a game would leave the game first.
- **Pausing under the menu**: it cuts the sound the player is setting, interrupts the game for a change of volume, and needs a Resume entry. A player who wants a pause has the game's own, or HOME.
- **A Home entry in the menu**, for a player who does not know the short press: it does exactly what the button that opened the menu does.
- **The menu left over the paused game on waking**: with no Resume entry, nothing on it would say how to go on.
- **HOME on home going back to the suspended game**, as on a Switch: the project owner wants HOME to mean one thing, and A on the focused tile already resumes it.

## Consequences
- A game under the menu goes on without its player, who can lose in it.
- A game can be running again before a Bluetooth controller has reconnected after a sleep; the no-controller state waits 5 s.
- The play time shown in the menu is read as it opens, since no pause records it.
- Opening the menu no longer writes the save at once; it is durable within 5 s of the game writing it ([0013](0013-game-saves.md)).
- An InputPlumber activation of several buttons that targets Guide cannot carry a hold. The image sets none.
- A game that takes the focus while HOME is held gets the physical release of a button whose press it never saw, on its virtual gamepad.
- Focus going to a game writes the pass mode at once, held button or not, so that the game never waits for its controllers. HOME pressed while the menu slides out over a game (160 ms) and then held reads as a short press: home shows instead of the menu.
- Level 2 covers the hold in pass mode against the fake InputPlumber, which makes up releases as the real one does. The timing on real controllers is unverified.

## What would change it
Controllers whose HOME button reports a press and a release together, whatever the time it is held: the hold would need another button.
