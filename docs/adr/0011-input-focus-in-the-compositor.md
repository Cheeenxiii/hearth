# 0011: Input focus policy lives in the compositor

Status: accepted (2026-12-21), amended (2026-12-22). Amends [0009](0009-inputplumber-and-standard-hardware-knowledge.md). Extended by [0035](0035-on-screen-keyboard.md): touch.

## Context
ADR 0009 makes InputPlumber the single owner of controllers and leaves focus routing to "an input broker" without naming the process that runs it. Three facts decide where it belongs:

- Focus follows what is on screen: the foreground (home or a game) and whether an overlay is mapped. The compositor is the only process that knows this without being told, because it composes those surfaces.
- HOME must work while the game is hung and while the shell restarts. The shell can crash; the compositor is designed not to, and its watchdog restarts it if it does.
- Keyboard focus already belongs to the compositor through `wl_keyboard`. A second component deciding controller focus would split one policy across two processes.

## Decision
The compositor owns input focus for every device.

- **Keyboard**: `wl_keyboard` focus goes to the foreground client, or to the shell while an overlay is mapped.
- **Controllers**: the compositor sets the `InterceptMode` property of every InputPlumber composite device (`org.shadowblip.Input.CompositeDevice`, system bus). Values from the [usage documentation](https://inputplumber.readthedocs.io/en/latest/usage/):
  - game in the foreground, no overlay: `1` (pass); the game reads the virtual gamepad, Guide is intercepted;
  - home in the foreground, or an overlay mapped: `3` (gamepad only); gamepad input is intercepted, keyboards keep reaching libinput.
- **Intercepted input** arrives as `InputEvent(event: s, value: d)` signals on each device's `org.shadowblip.Input.DBusDevice` target ([API](https://inputplumber.readthedocs.io/en/latest/dbus-interface/target_dbus/)). Event names such as `ui_accept` or `ui_guide` are defined in InputPlumber's source (`src/input/event/dbus.rs`; the version is pinned with the image's snapshot), not in its documentation. InputPlumber applies its own thresholds to sticks (0.60) and triggers (0.75) and sends only `1.0` for a press and `0.0` for a release (amended 2026-12-22: the compositor thresholded these values again, to no effect). InputPlumber sent no release when a D-pad went straight from one direction to the opposite one, and dropped the next press of the first; a patch in `image/inputplumber/patches` makes it send that release (2026-12-22). One release is still missing: when a controller sends L2 or R2 as a button before the trigger's first analog value, the D-Bus target ignores the button from that value on and drops its release. The shell uses neither input. The compositor forwards each press and release as a `hearth_shell_v1.action` event ([protocol](../../protocols/wayland/hearth-shell-v1.xml)). `ui_volume_up` and `ui_volume_down` become `system_key` events; events with no `action` counterpart are dropped. Mapping physical buttons to actions, including "the button follows its label", is done in InputPlumber profiles and capability maps, nowhere else. The buttons a game sees are a profile too, loaded while it has focus ([0034](0034-button-layouts-of-games.md)).
- **Mode changes by InputPlumber**: in mode `1`, Guide switches the device to mode `2` by itself, and InputPlumber does not announce `InterceptMode` changes. While the focus calls for mode `1`, every device is held in mode `1`, so a `ui_guide` event means its device may now be in mode `2`. 500 ms after such an event, and on every focus change, the compositor writes to every device the mode its current focus requires. A write that fails is made again after a second, with the mode required by then (2026-12-22). A device switched to mode `1` reports the release of every input it had reported pressed, but for that case of L2 and R2. The compositor does not wait for it: as focus leaves the shell, it releases every action the shell holds, and drops the release that follows (amended 2026-12-22: it also released held system keys itself). A device that loads a profile releases nothing on its D-Bus target, and a button held meanwhile may never be released there, so the compositor releases the buttons that may have moved itself. InputPlumber then drops the next press of the button that the held one was seen as: one press may be lost.
- **Hot-plug**: the compositor follows InputPlumber's objects (`org.freedesktop.DBus.ObjectManager`), applies the current mode to each composite device as soon as it appears, and subscribes to its D-Bus target.
- **System keys** (volume, power) arrive through libinput, or from InputPlumber for devices it manages, and go to the shell only, as `hearth_shell_v1.system_key`. The shell owns the power key: logind ignores a short press and powers off on a long one.
- **InputPlumber absent or restarted**: the compositor keeps running with keyboards only, and applies the current modes when `org.shadowblip.InputPlumber` appears on the bus. The image restarts InputPlumber whenever it ends, without a limit (2026-12-22): nobody could start it again without a controller. The delay before a restart grows with each one, from 1 s to 15 s from the sixth on, and starts at 1 s again only when the console does, since systemd does not reset its count of restarts after a healthy run: at each start InputPlumber has udev remove and add every input device, which makes logind drop the 5 s long press of the power key, so restarts at a shorter interval would take away the last way to power off. As read in its source, it starts by giving back the devices that a killed instance had hidden, then takes them again; the kernel ends the grabs of the killed one. The level 3 scenario `input-plumber-killed` settles it (unverified until it runs). Level 2 tests run a fake InputPlumber on a private bus (`DBUS_SYSTEM_BUS_ADDRESS`), so controller actions are exercised without a device.
- **Product decisions stay in the shell**: the compositor reports HOME; the shell decides to map the overlay and pause the game. The compositor sees the overlay mapped and switches modes itself.

Only the compositor decides focus. The shell never opens an input device; engines read InputPlumber's virtual gamepads only ([engine input](../../protocols/engine-input.md)).

## Alternatives rejected
- **Focus in the shell**: lost while the shell restarts, exactly when HOME must answer; and the shell would mirror the compositor's foreground state.
- **A separate broker daemon**: a fourth first-party process holding state the compositor already has, plus a protocol to keep the two in sync.

## Consequences
- The compositor becomes a system-bus client. It sets one property and listens to one signal per device; it parses no content.
- InputPlumber's shipped bus policy lets any local process reach it, and its property access goes through polkit; whether the session user may set `InterceptMode` by default is unverified, and the image ships a polkit rule if not. The compositor's main Wayland socket is likewise reachable by any process of the session user. Game units are therefore denied the buses and that socket by their sandbox ([engines and game units](../../protocols/engine-manifest.md#sandbox)), verified by a VM test in M1.
- Menu navigation is digital: InputPlumber thresholds sticks and triggers.
- A quick-access button (Steam Deck "...") reaches the compositor in every mode through the image's InputPlumber profile (2026-12-22, [0012](0012-shell-protocol-input-and-outputs.md)); in mode `1` only a Guide press is intercepted, and only it switches the device to mode `2`.
- Unverified, to settle in M1: the latency of the intercepted path.

## What would change it
InputPlumber's intercept path proving unable to carry HOME reliably, or too slow for navigation. The fallback keeps the policy in the compositor and has it read controllers through its own source instead of InputPlumber's D-Bus target.
