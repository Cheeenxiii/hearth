# 0058: Everything by touch, and a built-in keyboard that turns off when it is folded back

Status: accepted (2026-12-24). Extends [0011](0011-input-focus-in-the-compositor.md) (gestures of the system, devices that drive the interface), [0023](0023-controllers-in-the-shell-protocol.md) (which keyboards the shell is told of), [0012](0012-shell-protocol-input-and-outputs.md) (the shell protocol) and [0035](0035-on-screen-keyboard.md) (touch beyond the on-screen keyboard)

## Context
A convertible laptop folds its keyboard back and becomes a tablet: the player holds the keys in their fingers, and only the screen is left to use. A handheld has a touch screen beside its controls. The project owner wants the keyboard to turn off in that posture and all of Hearth to be used by touch, then games to have buttons on the screen.

What there is:
- The compositor already routes each finger to the toplevel under it (0035). In the shell, only text entry answers: every other screen has a focus in its Rust state, moved by directions, and no element that can be touched.
- The no-controller state opens when neither a gamepad nor a keyboard is left, over a screen that a finger could use.
- The kernel reports the posture as the switch `SW_TABLET_MODE`, on the machines whose firmware tells it. libinput passes it on, and [suspends by itself](https://wayland.freedesktop.org/libinput/doc/latest/switches.html) the keyboards it takes for internal. It knows those from a list by bus and by model; on another bus than PS/2, a keyboard that is not listed keeps typing.
- Not every convertible reports its posture, and some report it wrongly.

## Decision
**Touch is a third way to drive the interface, beside the controller and the keyboard: every journey completes with it alone.** The principle that a controller is enough does not change, and nothing is offered to a finger alone.

### In the shell
- **A tap is the focus, then A.** An element that is tapped gets the focus and does what A does on it, through the same code, so a finger can do nothing that a controller cannot. The view tells which element was tapped, as a list and a place in it, with the numbers it already draws the list from. The state refuses an element that is not in the layer in front, so a tap that crosses a change of screen does nothing.
- **A tap acts when the finger lifts**, unlike a button and unlike a key of the on-screen keyboard: until then it may be the start of a scroll. The element is drawn pressed as soon as the finger lands.
- **A list scrolls under the finger** without moving the focus. The next direction from a controller brings the view back to the focus.
- **A value** that left and right change is changed by the two arrows of its row, and a level by its bar, which follows the finger.
- **The hints are buttons.** Each hint of the bar presses its button. This gives Back, options and the action of every screen to a finger, in the place where they are already named. While touch was the last to act, the glyph of the button leaves and the label stays, and a Back stands on every screen that has one.
- **The focus is not drawn while touch was the last to act.** The first direction or A brings it back, and does nothing else, as on the on-screen keyboard.
- A finger is activity: it keeps the console awake, and the touch that lights the screen does nothing else.

### In the compositor
- **Two gestures from the edges work everywhere, over a game too.** Up from the bottom edge goes home, down from the top edge opens or closes quick access: what a press of HOME and `quick` do. The compositor recognises them, since a game would otherwise get the finger, and sends the shell an event of their own. An action would say neither that it came from a finger nor, for `guide`, that it is not a hold.
- **They belong to the primary output**, the one that shows the interface. The touch screens of other displays, and of a device that serves as one ([0047](0047-a-phone-as-second-screen.md)), belong to the game whole.
- A finger that lands in the narrow strip of these edges is held back for a fraction of a second at most. If it goes far enough inwards in that time, it is the gesture and the client never hears of it. Otherwise the client gets it, from where it landed. No other touch waits.
- **A touch screen on the primary output drives the interface.** The compositor tells the shell when there is one, and the no-controller state then stays closed, as with a keyboard. So the automatic pairing of that state does not start either: a finger pairs a controller in Settings.
- **A finger is not a controller.** Where the interface waits for a press of a given controller (the check of the first boot, the order of the players, the controller test), a tap leaves the step or goes on, and never counts as that press.

### The built-in keyboard
- **The compositor turns it off while the machine says it is folded back**, and it alone decides. libinput would turn some keyboards off by itself, over the setting below, so the image tells it not to, with its own [device quirk](https://wayland.freedesktop.org/libinput/doc/latest/device-quirks.html) for that, `ModelTabletModeNoSuspend`. A built-in keyboard is one whose bus says so, by the rule that already tells a handheld's own controls (0023). Off, it is gone for the shell: its keys are released and it no longer counts as a device that drives the interface. A keyboard that the player plugs in or pairs is never touched, nor are the volume and power keys that are a device of their own.
- **A setting decides otherwise**: "Built-in keyboard", in Settings > Controllers, on a machine that has one. "Automatic", the default, follows the posture. "Off" is for a machine that does not report it, and "On" for one that reports it wrongly. The shell keeps it and sends it, like the confirm button ([0044](0044-confirm-follows-the-controller.md)).
- **It never locks the player out.** Whether the posture or the setting turns it off, the keyboard stays on as long as neither a touch screen of the primary output nor a controller can drive the interface, and comes back when the last of them goes.

### In games
Buttons on the screen come after the menus, with a record of their own: they are a virtual gamepad, so they concern the player numbers of 0023 and the layouts of [0034](0034-button-layouts-of-games.md).

## Alternatives rejected
- **A pointer that follows the finger.** Hearth has no cursor. It would make each element answer to hover and click, a second path beside the focus.
- **A layout of its own for touch.** Two sets of screens to design and to test. The rows and tiles are made to be read from a sofa: a row is 12 mm high on a 13-inch panel. On a 7-inch one it is 7 mm, under the 9 mm of a fingertip, and the interface size makes it larger.
- **A tap that only focuses, then a second one that acts.** Safer, and unlike every phone and tablet. What destroys something asks first, on a dialog, already.
- **Buttons for home and quick access, always on the screen.** They would cover the game.
- **Gestures recognised by the shell.** It does not get the fingers of a game.
- **Leaving the keyboard to libinput.** It covers the machines on its list only, and tells nobody, so the shell would count a keyboard that no longer types.
- **Turning the keyboard off whenever the screen is touched.** A laptop is used with both at once.

## Consequences
- `hearth-shell-v1` gains three events, the touch screen of the primary output, the built-in keyboard and the gestures, and one request, the setting.
- Every element that can have the focus can be tapped, and a test goes through them: an element of the navigation graph that no finger reaches fails.
- A new screen is not done until it works by touch: a line of the [review checklist](../design/review-checklist.md) says so.
- The applications made with the interface library get the same behaviour from its components, each when it takes them.
- The picture does not turn when the machine is held upright. Hearth's screens are made for a wide display, and the panel's mounting is the only rotation.
- Unproven until real hardware, in the list of [ARCHITECTURE.md](../../ARCHITECTURE.md#unproven-until-real-hardware): which machines report the posture, whether their report can be trusted, and how the strips of the edges feel over a game.

## What would change it
- A game that needs the edges of the screen, which would make the gestures ask for a second swipe there.
