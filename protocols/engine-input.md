# Engine input

Engines read InputPlumber's virtual gamepads and, for a console with a touch
screen, the touches the compositor sends them with `wl_touch`. They never read
keyboards, never read InputPlumber's D-Bus API, and do not use `wl_keyboard`.
The programs of a Windows game are the exception: Wine binds `wl_keyboard`, as
Windows gives every program a keyboard.

- **Devices**: InputPlumber takes the physical controllers, which no engine
  can open, whether it runs or not
  ([ADR 0023](../docs/adr/0023-controllers-in-the-shell-protocol.md));
  each composite device presents one virtual gamepad as an evdev node, of the
  kind InputPlumber's configuration gives the controller: Xbox for most, a
  DualSense for Sony's, one of its own for a few others (whose codes are
  unverified). The controllers of other devices are among them
  ([remote-pad.md](remote-pad.md)).
- **Codes**: engines rely on the Linux gamepad specification
  (`Documentation/input/gamepad.rst` in the kernel tree): `BTN_SOUTH`,
  `BTN_EAST`, `BTN_NORTH`, `BTN_WEST`, `BTN_TL`, `BTN_TR`, `BTN_SELECT`,
  `BTN_START`, `BTN_THUMBL`, `BTN_THUMBR`, `ABS_X`, `ABS_Y`, `ABS_RX`,
  `ABS_RY`, `ABS_Z`, `ABS_RZ`, `ABS_HAT0X`, `ABS_HAT0Y`. The two
  names that drivers disagree on are read as SDL does: `BTN_NORTH` is the left
  face button and `BTN_WEST` the top one, as on an Xbox controller, except on a
  gamepad with Sony's vendor id, where they are what they say. Positions, not
  labels: a layout that follows the labels is applied before the engine, by the
  InputPlumber profile the compositor loads while the game has focus
  ([ADR 0034](../docs/adr/0034-button-layouts-of-games.md)).
- **Layout**: where a console's buttons are on those positions is data of the
  engine manifest ([engine-manifest.md](engine-manifest.md)), never code.
- **Discovery**: every `/dev/input/event*` node the engine can open that
  reports `BTN_SOUTH` and `ABS_X`, followed with inotify on `/dev/input`. The
  sandbox has no network namespace access, so udev monitor messages never
  reach the engine.
- **Players**: gamepads found together are taken in ascending event number,
  the others as they appear; each takes the lowest free player slot, and a
  disconnected player's slot is given to the next gamepad that appears.
  Engines receive no other order. The compositor owns the player order the
  shell shows and lets the player change
  ([ADR 0023](../docs/adr/0023-controllers-in-the-shell-protocol.md)): it has
  InputPlumber create the virtual gamepads in that order, so the rule above
  yields it, as it does in a native game. When the order changes, every
  gamepad disappears and the gamepads appear again in the new order; an
  engine frozen meanwhile applies the removals and the additions in the
  order they happened when it resumes, and so numbers the players anew.
- **Force feedback**: a game's rumble is played on the player's virtual
  gamepad as one `FF_RUMBLE` effect (strong and weak magnitudes, no length,
  stopped when both are zero), uploaded when the game first asks for it. The
  engine opens the node read-write and, when that is refused, read-only
  without rumble. It is silent while the game is paused and while the
  setting "Vibration" is off, and when a gamepad leaves its slot; the game's
  last request applies again on resume or when the setting is turned on.
  Writing to a virtual gamepad waits until InputPlumber answers, so force
  feedback runs on a thread of its own, never in the main loop; of requests
  that queue up while a controller answers, only the latest is applied.
  InputPlumber forwarding `FF_RUMBLE` from the virtual gamepad to the
  physical controller is unverified until level 3.
- **Focus**: the compositor withdraws input from the game through
  InputPlumber's intercept mode ([ADR 0011](../docs/adr/0011-input-focus-in-the-compositor.md));
  engines need no focus logic.

## Touch

A console with two screens has its touch screen on screen 1
([engine-manifest.md](engine-manifest.md)). The core reads it as a
`RETRO_DEVICE_POINTER` over its whole picture, always at the centre of a pixel of
the touch screen, so a touch never reaches the other screen.

- **Finger**: a finger that lands on the picture of the touch screen touches it
  until it lifts. Beside the picture it does nothing; one that slides off the
  picture stays at its edge. The console feels one touch at a time: the first
  finger down counts, and another does not take over when it lifts. A tap shorter
  than a frame of the game lasts one frame. `wl_touch.cancel` takes the touch
  back, a tap the game has not seen included. The game goes on when the seat
  gains or loses its touch capability.
- **Stylus**: without a touch screen, or with the hands on the controller, the
  first player moves a stylus with the right stick and touches with a button
  (`--stylus`). It comes out where it was last when the stick is pushed or the
  button is pressed, and goes away after 3 s without use, or when a finger
  lands. The press that takes it out does not touch: the player had not seen
  where it was. When the console has a right stick of its own
  (`--stylus-shares-stick`), only the button or a click of the stick takes it
  out, and the stick is the game's while it is away. Its speed grows with the
  square of the push, up to 1.2 heights of the screen per second. The speed and
  the 3 s are chosen, not measured (unverified with players).
- **Whose the stick is** (to build where marked). The game comes first: a
  control that the game uses too moves the stylus only while the stylus is out.
  - *A console without a right stick*, such as the Nintendo DS: the stick is the
    stylus's, always.
  - *A console with one*, the C-stick of the New Nintendo 3DS: the stick is the
    game's in every game, as nothing Hearth reads says which games use it. The
    stylus borrows it: a click of the right stick takes the stylus out or puts it
    away, at once. To build: the player can give the stick to the stylus for one
    game, on the page of its buttons. That is a setting of the engine, beside the
    layouts of [ADR 0034](../docs/adr/0034-button-layouts-of-games.md), which it
    amends.
  - *A machine without sticks* (to build): the stylus's button takes it out, the
    D-pad moves it while it is out, and L2 puts it away; that press does nothing
    else until it is released. While the stylus is away, L2 closes the console
    as on every machine ([ADR 0022](../docs/adr/0022-libretro-cores.md)). The
    two buttons keep these roles unless the player moves them, as those of the
    console. A console that has them too, the New Nintendo 3DS, needs another
    place for the stylus, to settle with the machines that can run its games.
  - *Data, not a rule of the shell* (to build): the engine manifest says which
    controls drive the stylus of each system, and the page of the buttons shows
    what it says.
  - *A trackpad* (to build, unverified that its events reach the game host): where
    the controller has one, a finger on it moves the stylus and its click touches,
    and the stick stays the game's.
  - *A gyroscope* does not move the stylus: games of these consoles read one
    themselves.
  - A finger on a touch screen always comes before the stylus.
- **Mark**: a white ring with a dark edge, filled while it touches, drawn over
  the picture of the touch screen by the engine.

Verification: at level 3, recordings are replayed through virtual
controllers in the VM. Level 2 has no `/dev/uinput`, so reading a device is not
exercised there; the cores' tests feed evdev events to the host's mapping, with
the layout of each engine manifest, and check every button the game reads
(`crates/hearth-emu/tests/cores/controls.rs`) and that a Nintendo DS and a
Nintendo 3DS game feel the stylus at the pixel it points at (`nds.rs` and
`n3ds.rs` there). They do not go through the host's main loop: that a manifest's
layout reaches a device is unverified until level 3.
