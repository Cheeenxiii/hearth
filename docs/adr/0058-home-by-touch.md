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
- **What a finger reaches**: the tiles of the recent row and of the library, scrolling both, the tabs of the library, where apps have their own, and the layers that can stand in the way: "Who's playing?", the dialog that closes the open game, a launch that can be cancelled, the power menu and the critical battery dialog. Wherever one of them shows the hint of B, a tap on it goes back. Over a game in front, none of them answers a finger: a brush of the screen must not be what turns the console off.
- **A tap is the focus, then A**, through the same code, so a finger can do nothing that a controller cannot. The view tells which element was tapped, as a list and a place in it. The state refuses one that is not in the layer in front. A tap acts when the finger lifts, as until then it may be a scroll.
- **What asks for a controller says so.** The buttons of home (Profiles, Add, Settings, Power) open screens that a finger does not use, and a game is played with a controller. With a controller or a keyboard connected, a tap on them acts as A does. Without one, it shows the no-controller state, which says what to connect and pairs a controller; the game is not started. A tap closes the state again.
- **A stray touch leaves the controller as it was.** The focus stays drawn and keeps its place while a finger scrolls. If it is out of view, a direction scrolls back to it and moves it, and A and ≡ only scroll back to it.
- **A stray touch loses no progress.** With a controller or a keyboard connected, the first tap on a choice that closes a game only moves the focus to it, even if the focus is there already: A, or a second tap on it, chooses.
- A finger is activity: it keeps the console awake, and the touch that lights the screen does nothing else.

### Leaving an app
- **The app has its own way out.** Its recipe says that it can be used by touch alone with `touch = true`, a key for apps only, false by default. That promises a button that quits, reachable by finger from anywhere in it. The program ends with the status 0 and home shows, as when any program ends (0041). The compositor and the shell need nothing for it.
- **An app without the key is treated as a game**: it asks for a controller before it starts.
- **When that button does not answer**, the power key held for 3 s opens the power menu, as everywhere but during a write, and a finger can use it. Over an app with the key, the menu has one more entry, "Home", which does what HOME does. A physical key comes first, so no touch alone gets there. Over a game the menu is as it was.

### Who drives the interface
**A touch screen on the primary output counts, like a keyboard, where a finger is enough**: on home and the library, during a launch, and in an app with `touch = true`, as long as the layer in front answers a finger. There:
- The no-controller state does not show by itself, except when the last controller disconnects on home or in the library, with the screen lit and outside the time that controllers have to come back (0023). Missed then, it does not show later.
- The loss of a controller in an app with the key is a notice. The app is not paused and no dialog opens: controllers turn themselves off while someone reads.

Everywhere else, in a game, an app without the key, Settings, the first boot and the installer, the state shows as before. So it does over a layer that ignores a finger, such as quick access or the options of a game. Where touch counts under that layer, a tap closes the state and the layer together; elsewhere a touch does nothing to the state.

### The built-in keyboard
- **Folded back, it types nothing.** The compositor drops its keys, in Hearth and in programs, and releases those that are held; the shell no longer counts it. The other input devices of the same keyboard, as its media keys often are, go with it. The power, volume and mute keys still act, whatever device they are on: on some machines the buttons on the side are wired as part of the keyboard.
- **A built-in keyboard is one that no connector leads to**, by the rule that already tells a handheld's own controls (0023). The rule gains the devices of the virtual bus that have a real driver, as the keyboard of a ChromeOS embedded controller, which programs cannot create. A keyboard whose place is unknown stays on, as does one that the player plugs in or pairs.
- **The shell decides.** The compositor tells it which keyboards are built in and whether the machine is folded, and turns them off at its request, which ends with the client. The shell asks once the first boot is over, with the setting on, and while a controller or a touch screen on the primary output is there. The installer and the failure screen never ask, so the last way in stays. As the last controller goes, the keyboard is back in the same step: on a machine without a touch screen on the primary output, no pairing starts, as with the keyboard of an open laptop.
- **The setting**: "Turn off the keyboard when folded", on by default, in Settings > Controllers, on a machine that reports a posture and has such a keyboard. It is for a machine that reports it wrongly.
- **libinput is told to leave it alone.** It would turn some keyboards off by itself, over all of the above and with their side buttons. The image has its [device quirk](https://wayland.freedesktop.org/libinput/doc/latest/device-quirks.html) against that, `ModelTabletModeNoSuspend`, for every built-in keyboard.

## Alternatives rejected
- **Every screen by touch, and buttons on the screen in games.** Written first, then given up by the project owner: Hearth is used with a controller, and reading is what asks for a finger.
- **A pointer that follows the finger.** Hearth has no cursor.
- **Buttons of home that a finger cannot press without a controller.** A button that does nothing looks broken.
- **A swipe from an edge that goes home.** It would have to work over every program, where a hand that holds the machine or brushes the screen would take the player out of a game. Limited to apps, it would still take touches from them that their own button does not.
- **A button for home, always on the screen.** It would cover the app.
- **Leaving the keyboard to libinput.** It covers the machines on its list only, and tells nobody, so the shell would count a keyboard that no longer types.
- **Turning the keyboard off by hand.** Turned back on from Settings, which a finger does not use, it could lock the player out. A machine that does not report its posture keeps its keyboard on.

## Consequences
- `hearth-shell-v1` gains two events, the touch screen of the primary output and the posture of the machine, and one request, which turns the built-in keyboards off. Its `keyboard` event tells which ones are built in.
- The recipe format gains `touch`, and its number grows, as with any new key (0041). An app of the catalogue that sets it is tried by finger alone, its way out included.
- A power or volume key among the keys of the folded keyboard still acts under the player's fingers, since nothing tells it from a button on the side.
- libinput may change its quirks at any version, and one it cannot read turns off all of them. The build of the x86-64 image checks that the version it ships still reads ours. That of the ARM image, whose version can be another, does not yet.
- The picture does not turn when the machine is held upright.
- On a machine that wrongly says it is folded, the keyboard goes off after the first boot. A controller or another keyboard is then needed to reach the setting.
- Unproven until real hardware, in the list of [ARCHITECTURE.md](../../ARCHITECTURE.md#unproven-until-real-hardware): which machines report the posture, and whether rightly.

## What would change it
- A machine that is known not to report its posture, whose owner reads folded.
- Players who ask for more of the interface by touch.
