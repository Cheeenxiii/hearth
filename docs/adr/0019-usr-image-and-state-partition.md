# 0019: The image carries /usr; state lives on a root partition created at first boot

Status: accepted (2026-12-21), amended (2026-12-22), amends [0001](0001-mkosi-on-pinned-arch.md), amended by [0027](0027-verified-system-in-two-slots.md)

## Context
The amendment to 0001 kept a read-only root file system, a separate `/var` partition created by systemd-repart, and an `/etc` with no state. These three cannot hold together:

- systemd-gpt-auto-generator mounts a `/var` partition only if its partition UUID is derived from the machine ID, so that one installation never mounts another's data ([systemd-gpt-auto-generator(8)](https://www.freedesktop.org/software/systemd/man/latest/systemd-gpt-auto-generator.html)).
- A read-only `/etc` cannot keep a machine ID. systemd then generates a new one at every boot, and systemd-repart, reading `/etc/machine-id` from the image, derives the UUID from a random seed. `/var` is never mounted.
- `systemd.machine_id=firmware` reads the system UUID only in virtual machines, so it is no answer on hardware.

## Decision
Use the layout systemd designs for image-based systems, as in [ParticleOS](https://github.com/systemd/particleos):

- The image holds the ESP and a read-only `/usr` partition. With updates, `/usr` becomes the erofs and dm-verity slot that systemd-sysupdate replaces.
- In the initrd, systemd-repart creates the root partition at first boot over the free space of the boot disk, from `/usr/lib/repart.d`. Root and `/usr` are found by their GPT types (`root=dissect mount.usr=dissect`).
- The root partition holds all state: `/etc` with the machine ID, and `/var`. Player data lives under `/var/lib/hearth/`.
- `/etc` is built from `/usr`. The image's `/etc` is shipped as `/usr/share/factory/etc`, and systemd-tmpfiles copies missing files into `/etc` at every boot. Users come from sysusers.d. Hearth enables its units with static links under `/usr/lib/systemd`, not presets, which systemd applies once at first boot. Hearth's own configuration goes to vendor directories under `/usr` wherever the program reads one.
- A factory reset formats the root partition again (`FactoryReset=yes`).

## Alternatives rejected
- Keep a separate `/var` partition and mount it by label or fixed UUID: any second disk carrying a Hearth image could be mounted as `/var`.
- Writable root file system shipped in the image: an update could not replace the operating system without merging it with local state.

## Consequences
- Wiping the root partition is a complete factory reset; nothing in `/usr` changes.
- Files copied from `/usr/share/factory/etc` are not replaced once they exist. A file that an update must change belongs in a vendor directory under `/usr`, not in `/etc`. They are written to the disk before the start continues, since a power cut soon after would otherwise leave them empty for good; one during the copy itself still can.
- First boot formats the root partition, which takes a few seconds once.
- The image disables presets (`disable *`) and lists every unit it needs as a static link, so that no enablement is frozen in `/etc` at first boot.
- The root partition takes all free space. The `/usr` B slot that systemd-sysupdate writes must exist before it, so the work on updates adds it, with fixed `/usr` slot sizes, to the first-boot repart definitions before any image ships.
- dm-verity protects `/usr` only. A unit or file placed in `/etc` from outside the running system overrides `/usr` and runs at the next boot; closing that requires the state partition to be encrypted and bound to the measured boot (`Encrypt=tpm2`), decided with the work on updates.

## Amended (2026-12-22)
The image ships none of Hearth's files in `/etc`. Where a program reads no vendor directory, its configuration is in `/usr/lib/hearth`: a drop-in of the service names the file (UPower), or systemd-tmpfiles links to it from `/etc` at every boot, in place of what is there (udisks2, BlueZ). A file of Hearth's that an earlier version copied to `/etc`, where it would hide the one in `/usr`, is removed by systemd-tmpfiles at boot (the PAM service of the session).

## What would change it
Distribution packages that only work with configuration in `/etc` that changes between releases would require merging `/etc` on update.
