# 0058: An app opened by touch, and a built-in keyboard that turns off when it is folded back

Status: accepted (2026-12-24). Extends [0011](0011-input-focus-in-the-compositor.md) (a touch screen that drives home), [0012](0012-shell-protocol-input-and-outputs.md) (the shell protocol), [0023](0023-controllers-in-the-shell-protocol.md) (which keyboards the shell is told of), [0035](0035-on-screen-keyboard.md) (touch beyond the on-screen keyboard) and [0041](0041-recipes.md) (a key of the recipes of apps)

## Context
A convertible laptop folds its keyboard back and becomes a tablet: the player holds the keys in their fingers, and only the screen is left to use. The project owner wants to read there without a controller: open an app by touch, leave it, and have the keyboard off. Settings and games keep asking for a controller or a keyboard, and touch must never make them worse: a finger that brushes the screen must not take the player out of a game.

What there is:
- The compositor already routes each finger to the toplevel under it (0035), so an app gets its touches. In the shell, only text entry answers.
- The no-controller state covers everything as soon as neither a gamepad nor a keyboard is left, even where a finger could do.
- The kernel reports the posture as the switch `SW_TABLET_MODE`, on the machines whose firmware tells it. libinput passes it on, and [turns off by itself](https://wayland.freedesktop.org/libinput/doc/latest/switches.html) the keyboards it takes for internal. It tells nobody, and knows them by bus and from a list: a keyboard that is not in it keeps typing.

## Decision
**A finger opens a game or an app from home, and leaves an app with the app's own button.** It does nothing else in the interface. The controller stays the way to use Hearth, and no gesture of the system exists: over a game or an app, every touch belongs to the program, and none can take the player out of it.

### In the shell
- **What a finger reaches**: the tiles of the recent row and of the library, scrolling both, going back from the library, and the layers that can stand in the way: "Who's playing?", the dialog that closes the open game, "Cancel" on a launch, the power menu and the critical battery dialog. Over a game in front, none of them answers a finger: a brush of the screen must not be what turns the console off.
- **A tap is the focus, then A**, through the same code, so a finger can do nothing that a controller cannot. The view tells which element was tapped, as a list and a place in it. The state refuses one that is not in the layer in front. A tap acts when the finger lifts, as until then it may be a scroll.
- **What asks for a controller says so.** The buttons of home (Profiles, Add, Settings, Power) open screens that a finger does not use, and a game is played with a controller. With a controller or a keyboard connected, a tap on them acts as A does. Without one, it shows the no-controller state, which says what to connect and pairs a controller; the game is not started. A tap closes the state again.
- **A stray touch costs nothing.** The focus stays drawn and keeps its place while a finger scrolls, and the controller answers as before after a touch. The first direction or A scrolls back to a focus that a finger left out of view, and only then does A do nothing else.
- A finger is activity: it keeps the console awake, and the touch that lights the screen does nothing else.

### Leaving an app
- **The app has its own way out.** Its recipe says that it can be used by touch alone with `touch = true`, a key for apps only, false by default. That promises a button that quits, reachable by finger from anywhere in it. The program ends with the status 0 and home shows, as when any program ends (0041). The compositor and the shell need nothing for it.
- **An app without the key is treated as a game**: it asks for a controller before it starts.
- **When that button does not answer**, the power key held for 3 s opens the power menu, as everywhere, and a finger can use it. Over an app with the key, the menu has one more entry, "Home", which does what HOME does. A physical key comes first, so no touch alone gets there. Over a game the menu is as it was.

### Who drives the interface
**A touch screen on the primary output counts, like a keyboard, where a finger is enough**: on home and the library, during a launch, and in an app with `touch = true`. The no-controller state then does not show by itself, with one exception: a last controller that disconnects on home or in the library still shows it, and a tap closes it. Everywhere else, in a game, an app without the key, Settings, the first boot and the installer, it shows as before, and a touch does nothing to it.

### The built-in keyboard
- **The compositor turns it off while the machine says it is folded back**, and it alone decides. libinput would turn some keyboards off by itself, over the setting below, so the image tells it not to, with its own [device quirk](https://wayland.freedesktop.org/libinput/doc/latest/device-quirks.html) for that, `ModelTabletModeNoSuspend`. A built-in keyboard is one whose bus says so, by the rule that already tells a handheld's own controls (0023). Off, it is gone for the shell and its keys are released. A keyboard that the player plugs in or pairs is never touched, nor are the volume and power keys that are a device of their own.
- **A setting keeps it on**: "Turn off the keyboard when folded", on by default, in Settings > Controllers, on a machine that reports a posture and has such a keyboard. It is for a machine that reports it wrongly. The shell keeps it and sends it, like the confirm button ([0044](0044-confirm-follows-the-controller.md)).
- **It never takes away the last way in.** The shell asks for the keyboard to stay on in the first boot and the installer, and while there is neither a controller nor a touch screen on the primary output.

## Alternatives rejected
- **Every screen by touch, and buttons on the screen in games.** Written first, then given up by the project owner: Hearth is used with a controller, and reading is what asks for a finger.
- **A pointer that follows the finger.** Hearth has no cursor.
- **Buttons of home that a finger cannot press without a controller.** A button that does nothing looks broken.
- **A swipe from an edge that goes home.** It would have to work over every program, where a hand that holds the machine or brushes the screen would take the player out of a game. Limited to apps, it would still take touches from them that their own button does not.
- **A button for home, always on the screen.** It would cover the app.
- **Leaving the keyboard to libinput.** It covers the machines on its list only, and tells nobody, so the shell would count a keyboard that no longer types.
- **Turning the keyboard off by hand.** Turned back on from Settings, which a finger does not use, it could lock the player out. A machine that does not report its posture keeps its keyboard on.

## Consequences
- `hearth-shell-v1` gains two events, the touch screen of the primary output and the built-in keyboard that can fold, and one request, the setting.
- The recipe format gains `touch`, and its number grows, as with any new key (0041). An app of the catalogue that sets it is tried by finger alone, its way out included.
- The picture does not turn when the machine is held upright.
- On a machine that wrongly says it is folded, the keyboard goes off after the first boot. A controller or another keyboard is then needed to reach the setting.
- Unproven until real hardware, in the list of [ARCHITECTURE.md](../../ARCHITECTURE.md#unproven-until-real-hardware): which machines report the posture, and whether rightly.

## What would change it
- A machine that is known not to report its posture, whose owner reads folded.
- Players who ask for more of the interface by touch.
