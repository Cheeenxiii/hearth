# 0007: Games as transient systemd units, two-phase pause

Status: accepted (2026-12-21), amended by [0063](0063-games-of-a-computer.md) (a game that runs elsewhere is closed there first)

## Context
The previous plan ran the game as a child of the UI and froze it with SIGSTOP. The game died with the UI, and SIGSTOP stops a process in the middle of a frame and an audio buffer (the earlier project recorded sound persisting after suspend). A console's HOME button pauses any game the same way, cooperative or not.

## Decision
Each game runs in a transient systemd unit started through the systemd D-Bus API. A game is a Wayland client in a unit that, when cooperative, exposes the game-host D-Bus interface ([`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml)). A data manifest describes each engine ([engines and game units](../../protocols/engine-manifest.md)). In v1 there is one engine, `hearth-emu`, a libretro host with one process per game.

Pause has two phases:
1. Cooperative: the shell requests a pause; the host finishes the frame, corks and discards its audio, writes the save and acknowledges.
2. Guaranteed: the unit's cgroup is frozen, which releases the CPU and also works for an engine that does not cooperate.

## Alternatives rejected
- Child of the UI with SIGSTOP: game bound to the UI's lifetime, abrupt freeze, no resource limits, mixed logs.
- An in-house launch service: re-implements systemd.

## Consequences
- The game survives a shell crash; the restarted shell finds it again.
- Memory limits and scheduling priority per game; journal and core dumps attributed to the game; all its processes are guaranteed to stop.
- A Vulkan core or a standalone emulator (as an opaque engine: frozen by cgroup, input withdrawn by the compositor, [0011](0011-input-focus-in-the-compositor.md)) fits without an architecture change.
- Depends on the systemd D-Bus API, which is stable.

## What would change it
Nothing foreseeable for v1.
