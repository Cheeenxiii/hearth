# 0004: Hardware profiles as data, selected by DMI

Status: Superseded by [0009](0009-inputplumber-and-standard-hardware-knowledge.md) (2026-12-21). The format duplicated kernel quirks, udev hwdb and InputPlumber profiles, and its kernel-parameter field cannot work because the command line is fixed before the file is read. The sourced facts (DMI strings, panel orientation, reserved buttons, with kernel source citations) are carried over into the hardware twins of the M0 image work; the original files are in git history at commit ad612c7 (`data/hardware/`).

## Context
The Steam Deck is unavailable; the target is any x86_64 PC. The earlier project spread Deck knowledge across scripts, modules and constants.

## Decision
One TOML file per machine in `data/hardware/`, installed to `/usr/share/hearth/hardware/` and selected at startup from the DMI identity (`sys_vendor`, `product_name`, `product_family`, `board_name`). A profile holds only deviations: panel orientation, reserved buttons, volume keys, kernel and module parameters. Without a profile, generic mode applies. A profile carries `verified_on_hardware`, false until a session is logged.

## Consequences
- Adding a machine is one file, with no recompilation.
- The Deck profiles are written from public sources (the Linux kernel) and remain unverified.
- The format does not carry all of DMI: the kernel's Deck quirk also requires `product_version = "1"`, which is ignored here.

## What would change it
A need for richer conditions (DMI version, PCI identifiers), or for profiles that would have to change code rather than data.
