# 0002: logind session, labwc and kanshi

Status: Superseded by [0006](0006-in-house-smithay-compositor.md) (2026-12-21). Display policy (layout, rotation, cursor, overlays) lived in a desktop window manager outside Hearth, which caused a rotation race with the first frame; the logind session opened with `PAMName=` is kept.

## Context
The earlier project started the session from a system service with a shared `XDG_RUNTIME_DIR`, a special polkit rule, supplementary groups and wait scripts.

## Decision
Autologin the `hearth` user on tty1 with `PAMName=`, giving a real logind session. PipeWire runs from its user units. The compositor is labwc (two independent outputs, small). kanshi sets output rotation and layout; overlays use wlr-layer-shell.

## Consequences
- `XDG_RUNTIME_DIR`, seat access and the right to power off come from logind with no code.
- Screen layout and rotation are configuration, not a script.
- Rejected alternatives: gamescope (single output, built around the Steam client, multi-screen status unverified); greetd (pointless without a login screen); a custom Smithay compositor (months before the first image).

## What would change it
A labwc defect with dual screens or hot-plug in "Breadth and dual screen"; the maturity of a custom compositor.
