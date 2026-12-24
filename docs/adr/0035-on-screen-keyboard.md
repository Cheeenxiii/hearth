# 0035: The shell draws the on-screen keyboard; touch goes through the compositor

Status: accepted (2026-12-22), amended by [0041](0041-recipes.md#what-an-app-can-be-told) (an app can ask for the keyboard) and [0042](0042-a-shared-interface-library.md) (its state and its view are in the interface library, for the apps too), and by [0056](0056-a-pointer-moved-by-the-controller.md) (the seat may have a pointer). Extended by [0058](0058-home-by-touch.md) (home answers a finger). Extends [0011](0011-input-focus-in-the-compositor.md); fills in the text entry of [0020](0020-offline-first-and-player-engines.md).

## Context
Text is needed to name a profile, then for Wi-Fi passwords, store accounts and the Windows programs of the PC games milestone. No keyboard or mouse may be required, so Hearth needs one on-screen keyboard, used with a finger on a handheld and with a controller everywhere. Its bar is the project owner's: a key answers the finger at once, typing latency is measured and budgeted like the input latency of a game, and the controller moves from key to key, with no emulated cursor.

Two kinds of field receive the text:

- **Hearth's own fields.** They are state of the shell ([0010](0010-ui-toolkit-by-prototype.md)).
- **Fields of a program**, in another process. Wine's Wayland driver supports `text-input-unstable-v3`, but enables it for every surface that gets the focus (`wayland_text_input.c`): the compositor cannot tell that an edit field has the focus. A program under Xwayland has no such protocol at all and reads keys.

The compositor ignored touch screens, and draws no text ([0015](0015-text-is-a-client-surface.md)).

## Decision
**The keyboard is a component of the shell**: a pure state in Rust (layout, focused key, shift, text, caret, fingers) and one QML view. There is one keyboard, whatever receives the text and whatever types.

- **Hearth's own fields.** The keyboard and its field are one screen of the shell, text entry ([keyboard.md](../design/keyboard.md)). A key changes the text in the state machine in the same call: no Wayland round trip, no input method.
- **Fields of a program** (built; no scenario on the image yet). The keyboard is a shell toplevel with a role of its own in `hearth_shell_v1`, shown over a program alone. Its window covers the output and takes a finger only where its keys are; any other reaches the program. While it is mapped the program keeps the keyboard focus and is neither dimmed nor paused, controllers are intercepted for the shell, and touches on the keyboard go to the shell. The text leaves the shell through two standard protocols that Smithay implements, both offered to the shell alone: `input-method-unstable-v2` commits text to a program that has `text-input-v3`; `virtual-keyboard-unstable-v1` sends Enter, Backspace and the arrows, and every character to a program without it, with a keymap that holds them. The keymap is sent when the keyboard opens, well before the first key. It holds every character of the keyboard, at codes of its own, so nothing depends on the arrangement that the program expects. The player opens the keyboard, from quick access; it never opens by itself, since nothing says reliably that a field has the focus, but for an app that [says so](0041-recipes.md#what-an-app-can-be-told). The shell does not know where the field is, so a key moves the keyboard to the other side of the screen, off a field that it would hide. Tried with Wine 11.23's Wayland driver on a copy of the compositor: a Windows edit control received committed text intact, accents included; of a text typed as keys right after its keymap it lost the first character, for a reason not found. Unverified: programs that draw their own fields and read keys.
- **Touch.** The compositor owns it like every input. The seat has touch exactly while a touch screen is present, and a pointer only in the case of [0056](0056-a-pointer-moved-by-the-controller.md). A touch screen belongs to one display. A finger goes to the toplevel that takes input under it, as the keyboard focus would choose it, except that beside a game's dialog it goes to the window seen there, as on Windows, and its touch is cancelled when that toplevel stops taking input. Each touch frame is flushed to the client in the dispatch it arrives in.
- **A key acts when it is pressed**, by finger as by controller, like every button of the interface ([interaction.md](../design/interaction.md)). The view shows the key pressed and the character typed in the first frame it draws after the touch, without an animation before it.
- **Every point of the keyboard is a key.** The gaps between keys belong to the nearest one, and the state, not the view, tells which key is under a finger.
- **Budget.** From the touch reaching the compositor to the end of the refresh that shows the pressed key and its character: at most 50 ms, three refreshes at 60 Hz, one of which is the shell's own time, from receiving the touch to submitting that frame. `cargo xtask text-entry` measures both in CI, on the assembled compositor and shell, with software rendering.

## Alternatives rejected
- **The compositor draws the keyboard, or its pressed keys.** It would save one refresh at most, and put text, layout and state in the process that must not crash.
- **A separate keyboard process.** A second owner of the interface's look and focus, and a Wayland round trip for each key typed in Hearth's own fields.
- **An existing keyboard** (Qt Virtual Keyboard, Maliit, Squeekboard). Each brings its own state, focus and look outside the shell's state machine, against [0010](0010-ui-toolkit-by-prototype.md), and none is built for a controller.
- **An input method for Hearth's own fields too.** One path for everything, at the price of a round trip through the compositor to change a string the shell already holds.
- **Text requests of our own in `hearth_shell_v1`.** The standard protocols carry the same thing.
- **Typing when the finger lifts**, as phones do, to allow sliding to another key first. It adds the time the finger rests to every character. A wrong key is corrected with Backspace.

## Consequences
- A screen that needs text asks the shell's text entry for it and never draws a field.
- The compositor reads touch screens; the headless engine has virtual ones, which the tests press.
- Any toplevel may get touches. A program that handles none may still react: a toolkit may turn them into pointer events. That is its own behaviour on any touch screen.
- Unproven until real hardware, in the list of [ARCHITECTURE.md](../../ARCHITECTURE.md#unproven-until-real-hardware): the latency of a real touch panel and display, the feel of the keyboard, the mapping of real touch panels.

## What would change it
- A measured latency over the budget that the shell cannot bring down.
- Windows programs that accept neither path.
