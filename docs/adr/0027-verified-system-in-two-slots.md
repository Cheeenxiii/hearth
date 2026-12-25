# 0027: The system is a verified image in one of two fixed slots

Status: accepted (2026-12-21), amends [0001](0001-mkosi-on-pinned-arch.md) and [0019](0019-usr-image-and-state-partition.md)

## Context
Records 0001 and 0019 settle that `/usr` is a read-only erofs image checked by dm-verity, whose root hash the signed kernel image carries, written to one of two slots, next to a root partition that takes the rest of the disk. They leave open how large the slots are, whether anything besides the kernel image is signed, and whether the state partition is encrypted. The slots must exist before the root partition does, so their size is settled once for the life of an installation.

## Decision
**Partitions**, in this order. The built image holds the first three, without the free space of their slot; in the initrd of the first boot, systemd-repart gives them their size and creates the others.

| Partition | Size | Label | Content |
|---|---|---|---|
| Boot (ESP) | 1 GiB | `esp` | systemd-boot, one unified kernel image per installed version |
| System hash tree, slot A | 128 MiB | `hearth_<version>_verity` | dm-verity |
| System, slot A | 8 GiB | `hearth_<version>` | `/usr`, erofs with zstd |
| System hash tree, slot B | 128 MiB | `_empty` | nothing until the first update |
| System, slot B | 8 GiB | `_empty` | nothing until the first update |
| State | the rest, at least 4 GiB | `root-x86-64`, `root-arm64` on ARM | `/etc`, `/var` |

- An unused slot is labelled `_empty`, which is how systemd-sysupdate recognises one ([sysupdate.d(5)](https://www.freedesktop.org/software/systemd/man/latest/sysupdate.d.html)).
- The system takes about 17.3 GiB, which leaves some 12 GiB of state on the smallest disk the installer accepts (32 GB, [lifecycle.md](../design/lifecycle.md#installation)). At the end of "One game", `/usr` was 2 GiB before compression and a kernel image 150 MB, so both have room to grow.
- **Root hash.** The kernel command line inside the unified kernel image carries the root hash of `/usr` (`usrhash=`). A kernel image therefore accepts exactly one `/usr`, whichever slot holds it, and no block of a slot that was cut short or altered is ever read as if it were good.
- **Signature.** One signature, on the unified kernel image, covers the kernel, the initrd, the command line and, through the root hash, `/usr`. There is no separate dm-verity signature partition. The boot loader has the same signature. `cargo xtask image` makes a key on first use, which stays in `out/` and signs test images only; the release key is the project owner's.
- **What it protects.** A machine refuses a boot loader, a kernel image or a `/usr` that was changed, if Secure Boot is on in its firmware and trusts Hearth's key and no other. It is not a barrier against someone who can write to the disk: systemd-boot adds the initrd files of any boot entry to a signed kernel image, mkosi signs the bare kernel inside the image too, and `/etc` is not signed (record 0019). Whoever holds the disk owns the console. So does whoever controls the firmware: systemd-stub appends the `io.systemd.stub.kernel-cmdline-extra` of its SMBIOS tables to the command line, and the service manager imports their `io.systemd.credential` entries, units included.
- **Trust.** The image enrols no key: one that replaces the keys of the maker can leave a machine without a picture, where a graphics card needs a driver that the maker's key signed. How a release reaches the firmware of a player's machine, by its own key or by a loader that Microsoft signs, is settled with the release key. The machine of `cargo xtask vm` trusts the test key alone, in every scenario.
- **State is not encrypted.** Saves and games are the player's own files. Binding them to the TPM would lose them with a replaced mainboard or a cleared TPM, on a console that has no keyboard to type a recovery key and no copy elsewhere. A secret, such as a store account, is encrypted on its own with systemd-creds when the first one appears.
- **Version.** `image/mkosi.version` holds the version of the system: `IMAGE_VERSION` in `os-release`, the partition labels, the name of the kernel image and what the player reads.

## Alternatives rejected
- A dm-verity signature partition per slot, as [ParticleOS](https://github.com/systemd/particleos) has: it lets one kernel start several images, which Hearth never does, and adds a partition per slot and a second signature to manage.
- Slots sized to the image: the first larger version would not fit, and moving partitions on a player's console is not an option.
- One slot, with the update written over the running system: a power cut leaves nothing to start.
- Keys that systemd-boot enrols by itself from the boot partition (`secure-boot-enroll force`), because of that risk.
- State encrypted and bound to the TPM: see above. The file in `/etc` that overrides `/usr` (record 0019) stays possible for someone who holds the disk, who owns the console.

## Consequences
- A disk smaller than 21.25 GiB is refused by systemd-repart; `cargo xtask vm` gives its machine 28 GiB, sparse.
- dm-verity checks a block when it is read. Damage that keeps `/usr` from being mounted restarts the machine, as every boot failure does, after systemd has waited 90 s for the partition; the level 3 scenario `damaged-system` covers this case. Damage elsewhere is a read error in the program that meets it.
- Damage to the state partition that the check at start finds is repaired without a question (`fsck.repair=yes`). By default `e2fsck` leaves the worst to a person, and systemd then ends the start, each time. The price is the files that the damage reached: they are lost, or lie in `lost+found`, where what was directly in a damaged directory has lost its name. If that was the root directory, the console starts as new. A block that could not be read is written again, so a read error that would have passed becomes a loss. The check passes over a file system that was closed properly, whose damage shows only when it is read. A partition whose file system is not recognised any more still restarts forever, until the console is installed again.
- An update that the firmware refuses, because it was built with another key, uses up its attempts like one that fails to start, and the previous version is back (the return is unverified). A version already confirmed that the firmware refuses leaves the player in the firmware's own menu. The level 3 scenario `altered-kernel` changes one digit of the kernel command line and checks that nothing starts.
- A version that already started once and can no longer be mounted restarts forever. The screen for a console that cannot start ([lifecycle.md](../design/lifecycle.md#unrecoverable-failure)) does not cover it, since nothing can be read to draw one.
- systemd-repart recognises a slot by its partition type, which systemd-sysupdate changes while it writes. After an interrupted update repart finds no slot B and no room for one: a boot goes on without it, but a factory reset would add a third slot in the space of the state partition, or, on a disk too small for one, erase the state partition and not create it again. [0028](0028-updates-and-installation-by-systemd.md) closes this before updates ship.
- The update scenarios of [0028](0028-updates-and-installation-by-systemd.md) prove the slots' creation at level 3: an update is written to the second slot and starts from it.

## What would change it
A `/usr` near 6 GiB, or a kernel image near 450 MB, before the first release would call for larger partitions. After it, the sizes are fixed.
