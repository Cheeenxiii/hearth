# 0008: No in-house privileged code

Status: accepted (2026-12-21). Amended by [0015](0015-text-is-a-client-surface.md): one Plymouth theme script, which can only draw, is interpreted by a root process. Updates and installation are detailed by [0028](0028-updates-and-installation-by-systemd.md). Amended by [0045](0045-one-kernel-with-a-tracked-series.md): patches of the kernel's series. Amended by [0047](0047-a-phone-as-second-screen.md): the service of the second screen talks to the compositor over Wayland.

## Context
The previous plan added `hearth-sysd`, an in-house root daemon with fixed verbs and a length-prefixed JSON protocol. Each of its verbs already exists in the system.

## Decision
Hearth ships no code that runs as root.

| Need | Mechanism |
|---|---|
| Mount a USB drive read-only | udisks2, mount options enforced by configuration |
| Power off, reboot, suspend | logind, already granted to the active local session |
| Apply an update | systemd-sysupdate through [`org.freedesktop.sysupdate1`](https://www.freedesktop.org/software/systemd/man/latest/org.freedesktop.sysupdate1.html) or a template unit |
| Install to the internal disk | template system unit `hearth-install@<disk>.service` running systemd-repart |
| Export logs and core dumps | template system unit |

Authorization goes through polkit. Validation of packages read from a USB drive stays in the user process.

All IPC except compositor to shell uses D-Bus, through one client library, zbus: shell to game host, and both to system services. Compositor to shell uses the private Wayland protocol ([0006](0006-in-house-smithay-compositor.md)).

## Alternatives rejected
- In-house root daemon with its own protocol: privileged code and a custom protocol to audit, for verbs the system already provides.

## Consequences
- No in-house framing format. The game-host interface is inspectable and testable with standard D-Bus tools.
- Security review of Hearth's own code covers user processes only.

## What would change it
An unstable sysupdate D-Bus service in the snapshot's systemd version: fall back to a template unit calling the command-line tool.
