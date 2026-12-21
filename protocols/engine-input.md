# Engine input

Engines read controllers only, and only InputPlumber's virtual gamepads.
They never read keyboards, never read InputPlumber's D-Bus API, and do not
use `wl_keyboard`.

- **Devices**: InputPlumber takes the physical controllers and hides them;
  each composite device presents one virtual gamepad as an evdev node. The
  target type is set by Hearth's InputPlumber profiles to an Xbox-layout
  gamepad (the exact InputPlumber target id is chosen and checked in M1).
- **Codes**: engines rely only on the Linux gamepad specification
  (`Documentation/input/gamepad.rst` in the kernel tree): `BTN_SOUTH`,
  `BTN_EAST`, `BTN_NORTH`, `BTN_WEST`, `BTN_TL`, `BTN_TR`, `BTN_SELECT`,
  `BTN_START`, `BTN_THUMBL`, `BTN_THUMBR`, `ABS_X`, `ABS_Y`, `ABS_RX`,
  `ABS_RY`, `ABS_Z`, `ABS_RZ`, `ABS_HAT0X`, `ABS_HAT0Y`. Positions, not
  labels: the label rule is applied by InputPlumber's capability maps.
- **Discovery**: every `/dev/input/event*` node the engine can open that
  reports `BTN_SOUTH` and `ABS_X`, followed with inotify on `/dev/input`. The
  sandbox has no network namespace access, so udev monitor messages never
  reach the engine.
- **Players**: player 1 is the oldest connected gamepad, player 2 the next,
  and so on; a disconnected player's slot is given to the next gamepad that
  appears.
- **Focus**: the compositor withdraws input from the game through
  InputPlumber's intercept mode ([ADR 0011](../docs/adr/0011-input-focus-in-the-compositor.md));
  engines need no focus logic.

Verification: at level 3, recordings are replayed through virtual
controllers in the VM. Level 2 has no `/dev/uinput`, so engine input is not
exercised there.
