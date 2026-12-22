# 0016: The game host draws what surrounds the picture

Status: accepted (2026-12-21). Amends [0006](0006-in-house-smithay-compositor.md) and [0010](0010-ui-toolkit-by-prototype.md): the compositor dims the game under the overlay and does not blur it. Amended by [0024](0024-original-screen.md): the setting "Sharpness" becomes "Picture", with a third value. Amended by [0032](0032-windows-games-through-proton.md): a game window that is not fullscreen is scaled and centred by the compositor, on black.

## Context
A game's picture rarely has the shape of the screen. The bars beside it are black by default; a global option fills them with the game's own frame, blurred and darkened. Two more global options shape the picture: sharpness and stretching to the full screen. The game's toplevel covers the whole output, which is what lets the compositor hand its buffer straight to a display plane ([0006](0006-in-house-smithay-compositor.md)). Hearth ships no art of its own; a fill derived at run time from the game's frame is the game's art, not Hearth's.

Records 0006 and 0010 give the compositor "dimming and blur of the game under the overlay". The design that followed them ([experience.md](../design/experience.md)) dims the game with a black layer, blurs nothing, and reaches the picture settings from the Settings screens only; the compositor as built has no blur pass. This record makes that the decision, so that the fill is not placed by analogy with a blur that does not exist.

## Decision
Everything inside a game's toplevel belongs to the engine: where the picture sits, how it is scaled and what fills the rest. The compositor owns where toplevels sit on outputs, and draws no blur.

- **Fill.** `hearth-emu` draws the bars in the frame it presents. Black is a clear; "Blurred picture" is the frame it is about to present, downsampled, blurred and darkened on the GPU from the texture it already holds. No image file is involved and nothing is copied through the CPU. The strength of the blur relative to the output's height and the darkening are values of the design system.
- **Compositor.** It shows the toplevel as it is, by direct scan-out whenever nothing covers it, whichever option is chosen.
- **Settings.** The three options are owned by the shell's settings. Their values at launch are part of how the shell starts the engine's unit ([engines and game units](../../protocols/engine-manifest.md)), so the engine's first frame already has them. A change reaches an open game through writable properties of [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml); a write returns once the engine has committed a frame drawn with the new values, also while paused; it does not wait for the frame to be shown, since a hidden toplevel is never presented. Settings change only from the Settings screens, which are reached from home, so an open game is then paused, frozen and hidden, and a frozen engine cannot answer: at each change the shell thaws the unit, writes the values and freezes it again, still paused, and the first frame the player sees again has them. An engine that has not taken them within 2 s is given them again when the game resumes, before `Resume()`, as is a game that a previous shell started. Launch values and properties carry the same state from the same owner at two moments; the engine keeps no copy beyond its lifetime.
- **Two screens.** Each screen's toplevel fills its own bars from its own picture, and "Fill the screen" stretches each picture to its own toplevel. On a single output the compositor places the two toplevels ([`hearth-game-v1`](../../protocols/wayland/hearth-game-v1.xml)); what separates them belongs to that layout, which is still to be decided (open question 2 of `docs/design/README.md`), and each fill stops at its toplevel's edge.
- **Other engines.** An engine that does not take these settings keeps whatever it draws around its picture. v1 has no such engine.

## Alternatives rejected
- **The compositor fills the bars.** It would work for any engine. The game's toplevel would shrink to the picture, so either the compositor takes over scaling and its filter, or the geometry of one picture is split between two processes. The full-screen buffer on the primary plane, the scan-out path every driver supports, would be replaced by a positioned plane with black bars and by composition of every frame with the blur. The compositor would gain its only shader pass over client content, which its Pixman engine cannot run, so level 2 would test a different path from the product.
- **The shell fills the bars.** The shell never sees a game's frames; giving it a capture protocol for this would add a copy and a frame of delay.
- **Launch values only.** They could not change for a game that is already open.
- **Properties only.** The engine presents frames before the shell connects, so its first frames would carry values the player did not choose.

## Consequences
- The engine manifest gains the launch values, `org.hearth.Game1` the picture properties, and `hearth-emu` a blur pass of its own (cost on a low-end GPU unverified).
- A change of a setting while a game is open is: thaw, write the properties, freeze. Resuming writes them too when the game may lack them.
- Black bars and the blurred fill are tested at level 2 by capturing the game's output on the headless engine.
- Blur under the overlay leaves 0006 and 0010. If the design brings it back, it belongs to the compositor, because the game is frozen then; it would not move the fill.
- This closes open question 3 of `docs/design/README.md`.

## What would change it
A second engine that cannot draw its own fill, for a system where the fill matters.
