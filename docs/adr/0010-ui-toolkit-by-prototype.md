# 0010: UI toolkit decided by prototype

Status: accepted (2026-12-21): Qt Quick. Supersedes [0003](0003-femtovg-gpu-rendering.md). Amended by [0016](0016-game-host-draws-around-the-picture.md): the game under the overlay is dimmed, not blurred.

## Context
A console UI needs flawless text in every script (Japanese titles in a library), cover grids that load without stutter, animations at a constant frame rate, focus navigation with a gamepad, and identical rendering from one run to the next for screenshot tests. An in-house toolkit means writing layout, complex text, animation and an image cache; the previous prototype, hearth-old, spent about 36,000 lines on it (crates `hearth-app`, `hearth-shell` and `hearth-ui`). Owning the compositor removes two objections to an existing toolkit: the shell needs no layer-shell (its windows are ordinary, and the compositor knows their role), and blur and dimming of the game under the overlay are done by the compositor.

The candidate was [Slint](https://slint.dev), with Qt Quick as the fallback if Slint failed one of four criteria; this record holds the result:

1. Scrolling a grid of 500 covers without a dropped frame.
2. Japanese and Arabic titles rendered correctly.
3. Predictable gamepad focus.
4. Stable frame time.

## Prototype
The same home screen was built twice, in Slint 1.19 and in Qt Quick with a Rust host through cxx-qt 0.10: a grid of 500 games with covers decoded from PNG files off the UI thread, Latin, Japanese and Arabic titles, gamepad focus with scale and glow, animated scrolling, launch zoom, the HOME overlay over a running game, and an optional second window for a second output. Both render the same toolkit-independent Rust state and replay the same ten-second scenario, so differences come from the toolkit. The code is on the branch `claude/project-thread-awb2y6` under `prototypes/ui/` and is not merged.

Frame intervals were logged with each toolkit's own render notification; a frame is late above 20.8 ms (1.25 times the 60 Hz budget). There is no GPU in the cloud: OpenGL and Vulkan ran on Mesa's llvmpipe, a CPU rasteriser, so neither toolkit reaches zero late frames and the criteria were judged relative to each other. The Qt Quick figures come from a build using the Qt 5 compatibility effects (`Qt5Compat.GraphicalEffects`), the only effects available in the Qt 6.4 of the development container.

| Measure | Slint | Qt Quick |
|---|---|---|
| Late frames, same container, 4 interleaved runs, OpenGL | 12.5 to 20.8 % (femtovg) | 2.9 to 3.4 % |
| Late frames, GitHub Actions (noisy runners) | femtovg 30 to 70 %, Skia 28 to 93 % | OpenGL 8 %, Vulkan 13 % |
| Japanese and Arabic titles | Correct; Japanese ignores bold weight | Correct |
| Gamepad focus | Predictable, held in Rust state | Predictable, held in Rust state |

Slint fails criteria 1 and 4. Its renderers made no difference (Skia was no better than femtovg), and a manual run with the library reduced to 120 games changed nothing, so the cost is in rendering, not in the element count. The other gaps were met while building the prototype and are in Slint's design rather than in tuning: no virtualised grid (only the single-column `ListView` is; the prototype's grid instantiates all 500 tiles), an animation retargeted mid-flight restarts its easing so a held stick scrolls in jerks, and no rounded clipping of images without a wrapper element. No content blur or custom shader was found in Slint 1.19 (unverified beyond its documented properties).

## Decision
The shell uses Qt Quick, Qt 6.8 or later from the pinned Arch snapshot, with a Rust host through [cxx-qt](https://github.com/KDAB/cxx-qt).

- All state lives in Rust and is testable without rendering: focus, current screen, overlay, library. QML renders that state and animates between its values; it holds no application logic.
- Effects use Qt Quick's own `MultiEffect` and shaders, not the Qt 5 compatibility module. Unverified: the prototype ran with the compatibility module, and Qt 6.8 only in CI on X11.
- Blur and dimming of the game under the overlay stay in the compositor ([0006](0006-in-house-smithay-compositor.md)).

## Alternatives rejected
- Slint: fails two criteria; grid virtualisation, velocity-preserving animation and content effects are missing by design. It remains better at Rust integration and binary size (a self-contained 19 MB stripped binary in the prototype), and its software renderer drew every effect without a GPU, where Qt's draws none (pixel stability across runs unverified).
- In-house toolkit on femtovg or Skia: the whole toolkit to write; femtovg is a minimal drawing engine.
- Godot: weight, a second language, the lifecycle of a game rather than a system service.

## Consequences
- C++ and QML next to Rust, and a Qt installation in the image and in CI. Qt is LGPLv3; cxx-qt is MIT or Apache-2.0.
- cxx-qt has thin documentation and poor error messages, and no `QQuickWindow` wrapper: frame timing and window capture from Rust need a small C++ bridge. Qt Group's [Qt Bridge for Rust](https://www.qt.io/blog/rust-bindings-cxx-qt-vs-qt-bridge), built on cxx-qt, is a technology preview to reassess at 1.0.
- Level-2 pixel tests cannot use Qt's software backend, which draws no shader effects. They render with OpenGL on llvmpipe, whose version the image snapshot pins. In the prototype, Qt on llvmpipe ran as a Wayland client of a Pixman-rendering compositor (Weston) through shared-memory buffers; this is unverified against `hearth-compositor`, as is pixel stability across runs.
- The product renders on the GPU end to end; llvmpipe is used only by level-2 tests.
- Unverified: performance on a real GPU. The scenario is replayed on a cloud machine with an AMD GPU as soon as one is available; the result is recorded here. A better Slint result there would not by itself reopen the decision, because Slint's design gaps above do not depend on the GPU.

## What would change it
- A real-GPU run where Qt Quick drops frames on the prototype scenario.
- A Qt regression that blocks the shell on the compositor.
- Qt Bridge for Rust reaching 1.0: a change of bridge, not of toolkit.
