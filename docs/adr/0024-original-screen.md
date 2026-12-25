# 0024: "Original screen": the game host renders the screen each system was made for

Status: accepted (2026-12-21), amended (2026-12-22). Amends [0016](0016-game-host-draws-around-the-picture.md): the setting "Sharpness" becomes "Picture", with a third value.

## Context
Games were drawn for the screens of their time. A home console's picture went through a cathode-ray television, usually by composite video, and its artists relied on it: scanlines round off pixels, the phosphor glow lights the dark, and the composite signal blends dithered patterns into transparency (waterfalls, shadows). A handheld's picture was a small LCD with its own colours, a visible pixel grid and slow pixels that blur what flickers. Shown as sharp squares on a modern panel, the same games look harsher than their authors intended.

The project owner wants this rendering with few options, real quality, and automatic fit to the screen and to the machine's power, with no jargon. Hearth ships no art of its own; a shader is code that transforms the game's own picture, not art.

[ADR 0016](0016-game-host-draws-around-the-picture.md) gives the game host everything inside the game's toplevel: scaling, filtering and what fills the bars. Its setting "Sharpness" (Sharp, Soft) already chooses how the game's pixels are drawn.

The free shaders of the emulation ecosystem are collected in [libretro/slang-shaders](https://github.com/libretro/slang-shaders), which has no licence of its own: each file carries its own. Their headers, read on 2026-12-21 (cathode-retro's upstream licence file on the same day):

| Shader | Use | Licence |
|---|---|---|
| crt-guest-advanced (full, HD and fast variants) | television | GPL-2.0-or-later |
| crt-guest-advanced NTSC encoding passes (`ntsc-pass1` to `ntsc-pass3`) | composite video | none stated |
| cathode-retro | composite video signal and television, every file | MIT stated by the port; the upstream repository (DeadlyRedCube/Cathode-Retro) is under BSL-1.0 and has no copyright line |
| crt-lottes-fast | television, lowest cost | Unlicense |
| crt-hyllian | television | MIT |
| crt-beans, cathode-retro | television | MIT |
| crt-royale | television | GPL-2.0-or-later in some files, none stated in others (several passes, `bloom-approx`, `scanlines-horizontal-apply-mask`) |
| crt-easymode, crt-aperture | television | "GPL" without a version |
| Sony Megatron | television, HDR | none stated |
| gba-color, gbc-color, nds-color, psp-color, dslite-color | handheld colours | public domain |
| authentic_gbc | Game Boy Color screen | CC0-1.0 |
| lcd3x | handheld grid | public domain |
| sameboy-lcd | handheld grid | MIT |
| mGBA agb001, ags001 | Game Boy Advance screen, front-lit and back-lit | MPL-2.0 |
| response-time | slow LCD pixels | GPL-2.0-or-later |
| lcd-grid-v2 | handheld grid | none stated |

The compositor renders SDR only and has no Wayland colour management. Its `wl_output` reports the physical size and the subpixel order the kernel gives: an eDP panel's own data, a television's EDID, which is often coarse or zero, and a subpixel order that is usually unknown for external displays. The output's name (`wl_output` version 4) names the connector.

## Decision

### What the player sees
The setting "Sharpness" becomes "Picture", with three values: "Sharp", "Soft" and "Original screen". Help line: "Original screen shows each game as it looked on its console's own screen." No other setting is added, and no word of the rendering (shader, scanline, mask, grid) appears anywhere. The three values are exclusive ways to draw the same pixels, so one setting holds them; a separate switch would allow meaningless pairs. Like the other picture settings, a change applies to the paused game at once, so the player judges it on their own game. "Around the picture" and "Fill the screen" keep working with every value.

The `{sharpness}` placeholder and the `Sharpness` property of `org.hearth.Game1` become `{picture}` and `Picture`, with values `sharp`, `soft` and `original`.

### What "Original screen" is, per system
The game host owns the map from system id to screen, since it owns the picture. v1:

| System | Screen | Rendering |
|---|---|---|
| `nes`, `snes`, `md`, `sms`, `ps1` | NTSC television on composite video | cathode-retro's composite signal (encode, artifacts, decode), then a television level from the ladder below |
| `gba` | Game Boy Advance LCD, unlit | gba-color colours, LCD grid, response time |
| `gb`, `gbc` | Game Boy Color LCD, unlit | the colours as the core corrects them, response time, the subpixels of authentic_gbc |
| `gg` | Game Gear LCD | the game's own colours, LCD grid, response time |
| `nds` | Nintendo DS LCD, for each of the two screens | nds-color colours, LCD grid, response time |

A Game Boy Color plays the games of both consoles, so both have its screen; those of the Game Boy are drawn in greys, as their core gives them. authentic_gbc is drawn at its highest brightness: lower ones, closer to the console, darken a picture that has no sun to light it. Even so its stripes leave white with about 60 % of the light, which no shader can give back in SDR.

No shader under a free licence has the colours of the Game Gear's screen, as far as is known (unverified), so they stay as the game gives them.

Later rows: PSP (its colour shader and grid), Nintendo 64 (television, composite). A system without a row draws "Original screen" as "Soft".

The colorburst phase from one line to the next is the console's: a PlayStation line lasts 3413 clocks of 1/15 of a cycle, 227 8/15 cycles. Its interlaced pictures of 480 lines are drawn as pictures of 480 lines, whose scanlines a television did not show; their look is unverified.

Composite blending is part of the television screen, not an option: the games of these systems were drawn for it, and RGB-clean rendering is what "Sharp" and "Soft" already offer.

### Fit to the screen and to the machine
The game host settles the screen and its level when the game is placed, before the game is reported ready, and again whenever what they depend on changes: the game moves to another output (display switching), its output or its picture changes, or the player changes "Fill the screen". A television does not depend on how many pixels a line of the game has, since its signal has none: a Mega Drive game that switches between 320 and 256 of them in play keeps its screen. Nor does it change when the game interlaces: a picture with more lines than a field of any television shows (288, PAL) is two fields, and is drawn with the scanlines of one, each the mean of the two rows that fell on it. The flicker between the fields is not drawn. A known output's level comes from the cache below, so a return to it is instant. Until the first frame at the new size the compositor shows the previous one, scaled to fit its new place, on black ([0026](0026-display-switching-without-dialogs.md)). An output not yet in the cache is measured before that first frame, a short hitch, and the game is not paused for it. The settlement is made at the next frame, on the final state, whatever order the compositor sent the events in; the description of an output that appears is waited for, so that a move to it settles once. Within a settlement the look does not change during play, so there is no seam but the switch itself. What follows the drawn picture is the size of the mask's stripes and whether the LCD grid is drawn: they are decided from the picture's size each time it is drawn. It decides from three inputs:
1. **Output pixels per game line**: the height of the drawn picture over the number of scanlines. A phosphor triad is as wide as a game line is tall, in whole stripes: a stripe is a third of that, rounded. Below three output pixels per line a triad cannot show its three colours and makes moiré, so the television keeps its scanlines, glow and composite blending and draws no mask. An LCD grid needs at least three output pixels per game pixel, in both directions; below that, only the colours and the response time remain.
2. **The output.** A connector named as a built-in panel (`eDP`, `DSI`, `LVDS`) is a screen seen from arm's length: scanlines are drawn softer. A stripe of one output pixel is aligned to the subpixels, and only when the output reports a horizontal RGB or BGR order; in every other case a stripe is at least two output pixels, so the subpixel order does not matter. The subpixel order is taken in the panel's native orientation and turned by the output's transform. The output's physical size is not used: no decision depends on it.
3. **The GPU.** Before the game is reported ready, the game host builds the candidate levels from the cheapest, draws a few frames of each off screen and measures them with GPU timer queries, in a single `glFinish` per frame and no polling. It keeps the richest level that takes less than a quarter of the game's frame period and stops at the first that does not. Where the timings cannot be trusted (no timer queries, a disjoint event, or no result once the GPU has finished), the fast level is taken and the reason is logged. A GPU that cannot draw to targets of 16-bit floats (`EXT_color_buffer_float` or `EXT_color_buffer_half_float`), which the composite signal needs, gets the lightest level. A level that cannot be built (a shader that does not compile, a framebuffer that is not complete) gives way to the next one down, to the lightest; only if every television level fails does the game draw as "Soft", and an `original screen unavailable` error is logged with the cause. The game's picture is never held back for it. A cold GPU at start-up (clocks that have not risen, shaders not yet in a cache) makes the first frames slower than the later ones, so the measurement biases toward lower levels. Hearth runs on any hardware, so the ladder reaches as high as a desktop GPU allows; the player still makes one choice.

The level of a television is remembered in the engine's cache, under a key made of the GPU, its driver, the output, the number of scanlines, the size of the drawn picture and the game host's rendering sources (the shaders, the Rust that sets the passes and their scale factors, and the rule that chooses the level), so that the next start builds it without measuring. A level measured on a cold or throttled GPU stays until one of those changes. This is accepted: the ladder is coarse, and losing the cache only re-measures. A level that came from a failure to build a level or to time the GPU is not remembered, and a remembered level that cannot be built is forgotten and measured again.

| Level | Composite signal | Television |
|---|---|---|
| Reference | cathode-retro | cathode-retro's own screen: masks, screen texture, distortion-free |
| Fast | cathode-retro | crt-guest-advanced fast |
| Lightest | none | crt-lottes-fast, about the cost of the plain picture |

crt-guest-advanced's full and HD chains are levels between Reference and Fast; they are added when measurements on real GPUs show machines that fit neither.

The output the toplevel is on is the one its `wl_surface.enter` names. Hearth's compositor sends it when the game's first buffer is mapped, and the game host waits for it before it settles: it commits that one buffer, black because no frame has run, with no frame callback, so nothing else is drawn and nothing is emulated or played, then returns to the event loop and logs once that it is waiting for the compositor to place the game. The wait has no timeout of its own and is not blocking: a stop request ends the game the usual way, so a compositor that does not answer ends the start through the service manager's start timeout, which stops the unit with SIGTERM. An output that appears while it waits is bound, so a game started with no display is placed when one is connected. On `enter` it runs the first frame, settles, draws the first picture the player sees with the result, and only then reports ready; control requests that come before are answered after. A game that is switched to "Original screen" later settles then, on the output it is on. The game stays on the last output it entered until it enters another or that output's global is removed; then it is on the only output left, or on an unknown one until the compositor enters it on another. A `leave` changes nothing: the compositor sends it before the `enter` of the new output.

A game's toplevel cannot be seen before the shell shows it: the compositor stages a game only on the shell's `show_game`, which the shell sends after the game's start has returned, and that is the game's `READY=1`. Whatever the game host commits before it reports ready, the first buffer included, is never visible; the first frame the player sees is drawn with the settled screen.

Brightness: a mask darkens the picture. In SDR the mask strength and glow are set so that the picture's white stays close to the interface's white. HDR, which would restore the full brightness, waits for colour management in the compositor; it will come with its own record and needs only the output's image description from the compositor.

### Code and licences
The shaders are written for Vulkan (slang). `hearth-emu` draws with OpenGL ES 3, so each pass used is ported to GLSL ES, file by file, with `SPDX-FileCopyrightText` and `SPDX-License-Identifier` lines in the file: the upstream copyright line where there is one (crt-guest-advanced, authentic_gbc), a statement that there is none where there is not (Cathode-Retro, crt-lottes-fast, response-time, gba-color, nds-color, lcd3x), and the project's own for the changes. A ported shader is a derived work under its upstream licence; every licence above that is used is compatible with GPL-3.0-or-later. The cathode-retro shaders carry both licences, BSL-1.0 of the upstream repository and the MIT that its libretro port states; the licence texts are in `LICENSES/`. Shaders with no stated licence, or a GPL without a version, are not used. The rendering is a stage between the core's texture and the final draw, in the game host's GPU pipeline, with no copy through the CPU ([AGENTS.md](../../AGENTS.md), principle 8).

### Tests
Level 2 captures the game's output on the headless engine for each value and each screen: the television's scanline period matches the game's line height, the mask is absent below three output pixels per triad while the scanlines are drawn, the grid of a handheld appears at the expected scale, no captured frame after the game is shown is a plain picture, the compositor's `enter` arrives, and the logged screen, level, panel and subpixel order (structured fields) are logged once and do not change during play unless the game moves to another output, which settles it again, with the game running throughout. Level 1 tests the decision from its inputs (pixels per line, connector name, subpixel order, measured times, the climb of the ladder and its failures) and draws each level and each screen on an off-screen context. Hardware rendering and the thresholds are unverified until level 3 and a real device.

## Alternatives rejected
- **A list of filters, or settings per filter**: the project owner wants a minimal choice, and a list asks the player to judge rendering techniques.
- **A separate "Classic screen" switch**: combinations with "Sharp" or "Soft" would mean nothing.
- **Choosing per game or per system in settings**: one global choice, resolved per system by the game host, says the same thing without a screen per system.
- **Adapting during play**: a look that changes mid-game is a seam.
- **The compositor draws the effect**: the compositor does not see the game's own resolution or system, and ADR 0016 keeps everything inside the game's toplevel to the game host.
- **crt-royale as the top level**: the level is welcome on strong GPUs, but several of its passes state no licence; cathode-retro, permissively licensed throughout (BSL-1.0, MIT) and a full simulation of the composite signal and the tube, takes that place.
- **crt-guest-advanced's NTSC passes**: the passes that encode and decode the composite signal state no licence; cathode-retro's composite stage replaces them.
- **Sony Megatron**: no licence is stated in its files; its idea of using HDR brightness is kept for the HDR record.

## Consequences
- `hearth-games`, the engine manifest and `org.hearth.Game1` rename sharpness to picture and gain the value `original`; the shell's setting is renamed.
- `hearth-emu` gains a rendering stage, the ported shaders under `crates/hearth-emu/shaders/`, a start-up measurement of the GPU, and reads the `wl_output` name, subpixel order and transform.
- Start-up takes longer when "Original screen" is chosen, mostly to compile the shaders and measure the levels: on Mesa's software GL (llvmpipe, release build, median of five starts), a television game reported ready 209 ms later (225 ms against 16 ms) and a Game Boy Advance game 31 ms later (51 ms against 20 ms), measured from the audio thread to `READY`. Measured on software GL; unverified on real GPUs.
- The design documents (experience.md, content.md) change the setting's name, values and help line.

## What would change this
- Colour management in the compositor: HDR rendering of the television, in a new record.
- A shader of the same quality at a lower cost, or a licence change upstream.
- Level 3 or device captures showing the thresholds wrong: the numbers change, not the decision.

## Amended (2026-12-22)
- The slow pixels of a handheld move with the game's frames, not with the display's refreshes, so that flicker blurs alike at 60 and at 240 Hz. A paused game that is drawn again is drawn settled.
- The Nintendo DS has its row. nds-color is the LCD of the first model; dslite-color, of the second, is nearer to the game's own colours and is not used, since one choice is made per system. The response time is the Game Boy Advance's (unverified for the Nintendo DS). Side by side on one output, the screens are often below three output pixels per game pixel, so the grid is not drawn there.
- The rendering sources in the key of a remembered level include the rule that chooses it: the budget and the comparison. An update that changes the rule measures again.
