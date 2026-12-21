# 0010: UI toolkit decided by prototype

Status: proposed (2026-12-21); decided at the end of M0b. Supersedes [0003](0003-femtovg-gpu-rendering.md).

## Context
A console UI needs flawless text in every script (Japanese titles in a library), cover grids that load without stutter, animations at a constant frame rate, focus navigation with a gamepad, and identical rendering from one run to the next for screenshot tests. An in-house toolkit means writing layout, complex text, animation and an image cache; the previous prototype, hearth-old, spent about 36,000 lines on it (crates `hearth-app`, `hearth-shell` and `hearth-ui`). Owning the compositor removes two objections to an existing toolkit: the shell needs no layer-shell (its windows are ordinary, and the compositor knows their role), and blur and dimming of the game under the overlay are done by the compositor.

## Decision
Candidate: [Slint](https://slint.dev) with its Skia renderer. Declarative language separate from logic, animations and states, Skia, femtovg and software renderers, GPLv3 licensing available, actively developed (1.17, June 2026). Its software renderer is expected to give pixel-identical captures in an agent container without a GPU (unverified).

Milestone M0b builds home and overlay in Slint, as clients of the compositor. Criteria:
1. Scrolling a grid of 500 covers without a dropped frame.
2. Japanese and Arabic titles rendered correctly.
3. Predictable gamepad focus.
4. Stable frame time.

If Slint fails one criterion, the fallback is Qt Quick. Returning to an in-house toolkit is excluded. The structure is independent of the toolkit: pure application state testable without rendering, one current-screen type, every visible action expressed as an effect run by the main loop.

## Alternatives rejected
- In-house toolkit on femtovg or Skia: the whole toolkit to write; femtovg is a minimal drawing engine.
- Godot: weight, a second language, the lifecycle of a game rather than a system service.

## Consequences
- Qt Quick, if chosen, has the highest ceiling (effects, video, text, embedded UIs) at the cost of C++ and QML next to Rust.
- Unverified: Slint's effects (limited to shadows and gradients, unverified) and gamepad navigation, which must be built on its keyboard events.

## What would change it
The prototype result, recorded in this ADR.
