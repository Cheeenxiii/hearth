# 0017: Retained frames across shell restarts, output power from the shell

Status: accepted (2026-12-21), amended by [0026](0026-display-switching-without-dialogs.md) (the level of a newly enabled output). Answers the technical needs "Retained frame across a shell restart", "Output power and dimming" and "Mute and brightness keys" of the [design](../design/technical-needs.md).

## Context
- A shell restart must be invisible ([lifecycle.md](../design/lifecycle.md#unrecoverable-failure)): while `hearth-shell.service` restarts, the screen keeps the shell's last picture and a foreground game keeps running. When the shell's client disconnects, Wayland destroys its surfaces and releases its buffers, so the compositor holds no live surface to show.
- Text is always a client's surface and the compositor draws none ([0015](0015-text-is-a-client-surface.md)), so what stays on screen is a frame of the shell's own picture, and the compositor's image is a plain fill.
- Idle and sleep ([lifecycle.md](../design/lifecycle.md#idle)) decide when outputs dim, turn off and come back. The shell owns that policy and its timers; the compositor owns the outputs.
- Some devices have mute and brightness keys, which only the compositor reads.

## Decision
- **Retained frames.** Only the last frame of the toplevel that had the home role is retained, one per output; when several homes share an output, the one mapped last, which was on top. The compositor takes a snapshot of every live home toplevel of the shell at each commit: the textures the renderer already holds for its whole surface tree, subsurfaces included (an uploaded copy for shared memory, the imported image for a dmabuf, which keeps the buffer alive). When the toplevel is destroyed because its client disconnected, the snapshot is promoted to the *retained frame* of its output and drawn exactly where the toplevel was. Promotion does not depend on which of the client's objects is destroyed first. A toplevel the shell destroys itself, client still connected, and a `hearth_shell_v1` object destroyed by a connected client, leave no retained frame. A live home toplevel of a connected client that maps on an output where none has faded in yet fades in over the retained frame, or over the compositor's image, in the time of a foreground transition. A shell that goes during that fade leaves its home as the retained frame at once, at full opacity: the picture completes the change early. A retained frame ends once that home has faded in, when the output is disconnected, and when the backend loses its snapshot with the GPU or renderer. On bind, `retained_frame(output)` tells the shell which outputs hold one, so it skips its boot scene there. An output without one shows the compositor's own image, a solid `bgBase` fill. Overlays and notices are withdrawn when the shell goes: no overlay stays, nothing is dimmed, and keyboard focus and the controller mode are those of a foreground without an overlay. The foreground stays, a foreground game keeps running, and controller input waits for the new shell except HOME, which has no receiver and is dropped.
- **Output power.** `hearth_shell_v1.set_output_level(output, level, duration)`: the output's picture is shown at `level`, from 1 (normal) to 0, reached by a fade of `duration` milliseconds. At 0 the output is turned off (DPMS through the CRTC) once the fade ends; any level above 0 turns it on first. Idle dimming sends the design's `idleDimLevel`, screen off and sleep send 0, so the design token stays in the shell. `output_level(output, level)` is sent when a fade ends (0 once the output is off), and on bind, as the level an output is fading to rather than the level it shows then, for every output not at 1. A level outside 0 to 1 is clamped. The level lives in the compositor, per output; the shell's idle policy decides it. A newly connected output starts at 1. When the shell object is destroyed, every output returns to 1, so a crashed shell cannot leave the console dark.
- **System keys.** `system_key` gains `mute`, `brightness_up` and `brightness_down`, taken from the keyboard stream (keysyms `XF86AudioMute`, `XF86MonBrightnessUp`, `XF86MonBrightnessDown`) like the volume keys, and from InputPlumber where its event names have them (unverified).

## Alternatives rejected
- **Keeping the client's surfaces alive after disconnect**: not possible in Wayland; resources die with the client.
- **Keeping the last whole output frame**: freezes a foreground game, which must keep running.
- **Fixed states (`on`, `dimmed`, `off`) with the dim level in the compositor**: a second copy of the `idleDimLevel` token.
- **The shell dimming outputs by drawing black itself**: cannot cover a game, which the shell does not draw over without mapping an overlay, and an overlay changes focus.
- **Dimming the built-in panel by its backlight**: it would save a little power for the 30 s before the output turns off, with a second way to dim, no fade, and a brightness left low for good when the shell crashes or the power is cut meanwhile.
- **The compositor running the idle timers**: a second owner of the idle settings, which belong to the shell.

## Consequences
- The renderer holds the textures of every live home toplevel, and those of a retained frame until a new home has faded in; the cost is one texture per surface of the tree.
- Level 2 covers retained frames (killing the shell client) and output levels through captures, and the keys' mapping at level 1; DPMS itself is verified at level 3.

## What would change it
A shell that could not restart within a few seconds would make retained frames misleading; the failure screen ([lifecycle.md](../design/lifecycle.md#unrecoverable-failure)) then takes over.
