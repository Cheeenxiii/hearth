# Hearth

Hearth is a game-console operating system, in development, for retro emulation on any x86_64 PC that boots via UEFI and has a Mesa-supported GPU. It is designed to ship as an immutable, verified Arch-based image with its own Wayland compositor, a full-screen shell, and one process per game, each in its own systemd unit (libretro cores). Dual-screen systems are in scope for v1. The product works offline. No machine is required for development: supported hardware is exercised in VMs through hardware twins (M0).

## Status

Milestone M0 (foundation) is in progress. The repository holds documentation and licensing only; no product code is merged and no game is playable yet. Progress is tracked in the forge's issues and milestones. Components, milestones and decisions are described in [ARCHITECTURE.md](ARCHITECTURE.md) and [docs/adr/](docs/adr/README.md).

## Layout

The repository currently holds licensing, documentation and CI. Items marked (M0) arrive with milestone M0.

```
protocols/                interfaces between components (Wayland, D-Bus, engine manifest)
docs/adr/                 architecture decision records
docs/hardware-log.md      log of sessions on real hardware
.github/workflows/        CI: REUSE compliance; Rust jobs (M0)
LICENSE, LICENSES/        license texts; REUSE.toml declares licensing for every file
crates/hearth-compositor/ Smithay compositor, DRM/KMS and headless engines (M0)
crates/hearth-games/      game units under systemd (M1)
crates/hearth-library/    game library and USB import (M3)
xtask/                    development tooling: image and VM entry points (M0)
image/                    mkosi image definition (M0)
tests/twins/              hardware twins for the VM harness (M0)
```

## Build and test

Today the only check is license compliance:

```sh
reuse lint
```

From M0:

```sh
cargo test --workspace    # levels 1 and 2 (compositor headless engine)
cargo xtask image         # build the OS image with mkosi
cargo xtask vm            # boot the image under QEMU (level 3)
```

`cargo xtask image` and `cargo xtask vm` need mkosi, QEMU and KVM and run in CI. Agent containers have no KVM, uinput or uhid and run levels 1 and 2 only. Working rules are in [AGENTS.md](AGENTS.md).

## License

GPL-3.0-or-later. REUSE compliance is declared in `REUSE.toml`.
