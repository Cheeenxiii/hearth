# 0050: One image for 64-bit ARM, built like the other

Status: accepted (2026-12-24). Amends [0001](0001-mkosi-on-pinned-arch.md) (where the packages come from), [0005](0005-four-level-cloud-validation.md) (level 3 on ARM) and [0045](0045-one-kernel-with-a-tracked-series.md) (the kernel, until its series exists)

## Context
Hearth's code, its shell and its cores are compiled and tested on ARM, but there was no image to start. Three things were open: Arch has no official ARM port, most small ARM machines have no UEFI, and nobody had shown that the return to the previous version works without one.

## Decision
**One image for every ARM machine, from the same configuration.** `image/mkosi.conf` describes both. What the machines of one processor need is in `image/mkosi.conf.d/`. An image is built, updated and tested on a machine with its own processor: nothing is cross-compiled or emulated to build it.

**The packages are those of Arch Linux ARM, kept by us at a date.** On 2026-12-24 it has every package of the image under the same name, but for the kernel and Intel's microcode. It publishes neither dated snapshots nor a container, so `image/arm64/Containerfile` makes one container that is both: the tools, and a repository with every package that mkosi installs. The builds name it by its digest, which fixes both. Each package keeps the signature of Arch Linux ARM, which mkosi checks. Its packages are for any ARMv8 processor, Cortex-A53 included.

**A machine starts it through UEFI, its own or U-Boot's.** From there the chain of [0027](0027-verified-system-in-two-slots.md) and [0028](0028-updates-and-installation-by-systemd.md) is the same: systemd-boot, one kernel image per version, two slots, three attempts. U-Boot is made for a family of machines and lies outside the system partitions; updates do not touch it.

**The families**, in the order they are taken. Each comes with its boot loader and its device trees. The graphics drivers of all of them, and of the machines that need no boot loader of ours, are in the initrd, and their firmware in the image ([0014](0014-no-splash-before-the-compositor.md), [0059](0059-arm-machines-from-device-trees.md)):

| Family | How it starts | Play |
|---|---|---|
| Machines with UEFI | As a PC | What their graphics allow |
| Chromebooks with a Snapdragon 7c (`trogdor`) | ChromeOS firmware in developer mode, then U-Boot in a ChromeOS kernel partition ([0082](0082-how-a-chromebook-starts.md), not tried on a machine) | Every core: OpenGL ES 3.2 |
| Raspberry Pi 4 | U-Boot, as a file of the boot partition | All but the Nintendo 3DS: OpenGL ES 3.1 |
| Anbernic with an Allwinner H700 | U-Boot, 256 KiB into the card | All but the Nintendo 3DS. Its screen stays dark with the official kernel: the device trees of 7.4 still describe neither the display engine nor the panel ([#259](https://github.com/hearth-console/hearth/issues/259)) |

- **The Raspberry Pi 3 is not one of them.** Its graphics stop at [OpenGL ES 2.0](https://docs.mesa3d.org/drivers/vc4.html), and the game host needs 3.0: the interface may start, no game would. It can serve to try the start and the memory use on a small machine.
- What each machine plays is read in the documentation of Mesa and in [0040](0040-cores-that-draw-with-the-gpu.md), not tried.

**Windows games are left out.** Proton for ARM, with the translation of x86 programs, is a test version of Valve's. The image has no engine for them, so none is offered in the library.

**Nor are the programs of recipes there** ([0041](0041-recipes.md)): a recipe says nothing of the processor, and its programs are built for x86-64.

## What was tried
By hand, before the image was in the repository, in a VM of QEMU without KVM, with a Cortex-A53 or A72, U-Boot 2025.10 and systemd-boot 262:

- **The return to the previous version works through U-Boot.** A kernel image with three attempts that restarts at once was started three times, renamed each time, then the previous one started. The same with the usual UEFI firmware. U-Boot can rename a file since 2025, which the counting needs. The scenario `rollback` repeats it every night on the whole image, with a U-Boot built for the VM (`tests/u-boot`).
- **The variables that systemd-boot leaves for the system are there**, among them the disk that was booted and the file whose attempts are counted.
- **The image starts through both**, without Hearth's programs in it: slots and state partition made at the first boot, `/usr` checked by dm-verity, up to the session. With them, `image-arm64` shows the first screen through the usual firmware.
- **U-Boot refuses a boot partition with sectors of 4096 bytes**, which systemd-repart makes by default in an image file, on a disk with sectors of 512. The boot partition of the image has sectors of 512 (`FileSystemSectorSize=`), on both processors, as an installed disk already does.

## Alternatives rejected
- **Holo Core**, the port by Valve and Collabora: a dated snapshot, but a preview from November 2025 that holds part of Arch.
- **The packages of drzee.net**: for ARMv8.2, which leaves out the Cortex-A53.
- **Arch Linux ARM's mirrors at build time**: a commit would build another image every day, or none once a package is replaced. The archives kept by volunteers have disappeared, or did not answer.
- **A repository of packages in GitHub's releases**: the same content, next to what players download.
- **Building for ARM on x86-64**: installing the packages alone took minutes of emulation, and Hearth, Qt's tools and nine cores would follow.
- **An image per family**: as many to build, test and update. Only a kernel that must differ is worth one (#259).

## Consequences
- **The dates of the two images differ**, and so do some versions, the kernel first: 7.4 on ARM, 7.3.9 on x86-64. When Hearth builds its own kernel (0045), the same version and series serve both.
- **Raising the date** is a change of `LocalMirror=` to the date of the day, a run of the workflow `arm64-packages`, which refuses another date and one already published, the new digest in `image-arm64.yml`, and `cargo xtask machines` ([0059](0059-arm-machines-from-device-trees.md)). A package added to the image needs the same.
- **The packages are redistributed** with the container, as with any image of Hearth: the same duty to publish the sources applies to both, before the first release.
- **Level 3 is slow on ARM.** GitHub's ARM machines have no KVM, so the VM is emulated, and the time that systemd gives Hearth's programs to start and to answer is ten times longer in it. The limits inside the programs, such as the 2 seconds InputPlumber has to answer, stay the same: it runs out there, and the call is made again. The image is built and started every night, when what is specific to ARM changes, and by hand; no merge waits for it, so a change to what both images share may break the ARM one until the next night.
- **Secure Boot is not tested on ARM**: the firmware of the VM does not have it. On a Chromebook in developer mode and on the machines started by U-Boot, nothing checks the boot loader or the kernel image: dm-verity still finds damage, not someone who holds the machine.

## What would change it
- An official ARM port of Arch, or a complete Holo Core: its snapshots replace ours.
- A family whose kernel needs more patches than 0045 allows gets the image of its own that #259 describes.
