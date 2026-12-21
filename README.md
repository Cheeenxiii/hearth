# Hearth

Hearth is a game-console operating system, in development, for retro emulation on any x86_64 PC that boots via UEFI and has a Mesa-supported GPU. It is designed to ship as an immutable, verified Arch-based image with its own Wayland compositor, a full-screen shell, and one process per game, each in its own systemd unit (libretro cores). Dual-screen systems are in scope for v1. The product works offline. Supported hardware is exercised in VMs through hardware twins, so no machine is required for development.

## Status

Milestone M1 (one game) is complete: in a VM, the image boots to the home screen, and with a gamepad alone a Game Boy Advance game starts, plays for ten minutes, goes to home and back, survives a crash of the shell and keeps its save when the console powers off. Sound is not checked in the VM yet, and Hearth has not run on real hardware.

Milestone M2 (installation and updates) is in progress: until it is done, Hearth cannot be installed.

Components, milestones and decisions are described in [ARCHITECTURE.md](ARCHITECTURE.md) and [docs/adr/](docs/adr/README.md); the interface is specified in [docs/design/](docs/design/README.md).

## Layout

```
crates/       compositor, shell, game host, game library
cores/        libretro cores, built from pinned sources
protocols/    interfaces between components (Wayland, D-Bus, engine manifest)
image/        mkosi definition of the system image
tests/        hardware twins, virtual gamepad and test game for the VM
xtask/        development tooling
docs/         design, decision records, hardware log
```

## Build and test

```sh
cargo test --workspace --locked   # logic, and the real binaries on a headless compositor
cargo xtask image                 # build the system image with mkosi
cargo xtask vm                    # boot it under QEMU and check a scenario
```

The image needs mkosi, and the VM needs QEMU and KVM; CI runs both on every change to the product. All checks and working rules are in [AGENTS.md](AGENTS.md).

## License

GPL-3.0-or-later. REUSE compliance is declared in `REUSE.toml`.
