# 0003: GPU rendering with femtovg instead of Skia

Status: Superseded by [0010](0010-ui-toolkit-by-prototype.md) (2026-12-21). It chose a drawing engine to suit a restriction of the development environment rather than of the product, while the real question was whether to write a UI toolkit at all.

## Context
The plan called for Skia on an OpenGL ES surface. New fact as of 2026-12-21: Skia cannot be built in agent containers, because its prebuilt binaries (rust-skia) are hosted on GitHub, which those containers cannot reach. Agents must be able to compile and run level 2.

## Decision
The first UI uses femtovg, a pure-Rust OpenGL ES vector renderer. Rendering stays GPU end to end. UI state does not depend on the drawing engine.

## Consequences
- Cost: fewer features than Skia (text, effects, typographic quality), to be measured with the first game; drawing code written for Skia in the earlier project cannot be reused as is.
- No external download during the build.
- A later engine change stays local to the rendering layer.

## What would change it
Return to Skia if the network allows access to the rust-skia binaries, or if a feature missing from femtovg becomes necessary.
