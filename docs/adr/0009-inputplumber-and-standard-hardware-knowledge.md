# 0009: InputPlumber owns controllers; hardware knowledge in standard places

Status: accepted (2026-12-21), amended by [0011](0011-input-focus-in-the-compositor.md) and [0034](0034-button-layouts-of-games.md), which says how the left and top face buttons are read. Supersedes [0004](0004-hardware-profiles-as-data.md).

## Context
Wayland has no gamepad protocol, so every program opens `/dev/input` itself. With the shell and the game both reading the same controller, focus was a convention between two programs: with a hung game or a third-party emulator, presses made in the overlay, and HOME, reach the game. The target is any Linux hardware, so the diversity of handhelds (proprietary protocols, back paddles, gyroscopes) is the problem to solve, not a single machine.

## Decision
- [InputPlumber](https://github.com/ShadowBlip/InputPlumber) is the single owner of controllers. It takes the physical devices and exposes a normalized virtual gamepad. Its intercept mode lets an overlay withdraw input from the game. Per-machine profiles are YAML, selected by DMI.
- Focus routing is Hearth's. [0011](0011-input-focus-in-the-compositor.md) places it in the compositor, which forwards HOME and reserved buttons to the shell whatever the game's state. The game host always reads a virtual gamepad of known layout, with no mapping database. "The button follows its label" applies in one place.
- No in-house hardware profile format. Hearth reads standard properties:

| Knowledge | Where it lives |
|---|---|
| Panel orientation | kernel quirk table (`drivers/gpu/drm/drm_panel_orientation_quirks.c`), exposed as a DRM connector property read by the compositor |
| Built-in controllers, special buttons | InputPlumber profiles |
| Module options (`hid_steam lizard_mode=0`) | `modprobe.d`, shipped for all machines, no effect elsewhere |
| Hearth-specific deviation on one machine | udev hwdb property, matched by DMI |
| Labels printed on a controller's buttons ([0012](0012-shell-protocol-input-and-outputs.md)) | udev hwdb property, matched by the controller's interface, vendor or product |

Adding a machine means contributing a hwdb entry or an InputPlumber profile, plus a hardware twin for tests.

## Alternatives rejected
- Direct evdev reading by each process: no real focus; every machine handled in Hearth code.
- An in-house broker inside the compositor that drives devices itself: one driver per handheld to write.

## Consequences
- A third-party root daemon on the input path, and one more hop to measure.
- Unverified: support for generic external controllers; added latency. In a VM it takes a USB gamepad presented by a gadget.

## What would change it
Measurable latency added by the virtual gamepad, or a blocking InputPlumber defect. The fallback is an in-house broker in the compositor, with the same interface as seen from games.
