# 0069: A family of machines can have its own kernel, in an image of its own

Status: proposed (2026-12-25). Amends [0045](0045-one-kernel-with-a-tracked-series.md) (one kernel for every machine) and [0050](0050-an-image-for-64-bit-arm.md) (one image for every ARM machine), extends [0060](0060-releases-signed-outside-ci.md) (the files of a release). Nothing here has run on a machine.

## Context
Two families cannot use the kernel of the ARM image:

- **Handhelds with an Allwinner H700** ([#259](https://github.com/hearth-console/hearth/issues/259)). Linux 7.4 starts on them with a dark screen: their device trees describe neither the display engine nor the panel, and those of linux-next of 2026-12-21 do not either. [ROCKNIX](https://github.com/ROCKNIX/distribution) lights it with about thirty patches on an official kernel.
- **The Nintendo Switch** ([#261](https://github.com/hearth-console/hearth/issues/261)). Its kernel is a tree of its own, close to the official one, and its graphics driver in Mesa needs patches too.

Both series are longer than the 20 patches of 0045, and a fault in them would reach every ARM machine.

## Decision
**A family is a list of packages that replace those of the ARM image, and a boot loader.** The rest is the same commit, the same packages and the same build. After the boot loader, the start is that of 0050: systemd-boot, counted attempts, two slots (unverified for the Switch, whose U-Boot with UEFI handles one model so far).

- **The device trees come from the kernel image**, so an update brings them with the kernel. The boot loader says which machine it is by the first `compatible` of its own tree, and systemd-stub takes the kernel's tree of that name.
- **Packages, not files copied over the image.** Each one keeps the name and the layout of the package it replaces, `linux-aarch64` first. mkosi puts a local directory of packages before every repository, so the name alone chooses, and nothing else in the image knows. A package other than the kernel is replaced only if the machine does not work without it, with the reason beside its recipe.
- **One mkosi profile for each family**, `image/mkosi.profiles/<family>`: its packages, the modules and firmware its initrd needs, and the name of the image. Its recipes and patches are in `image/arm64/<family>/packages`, its boot loader in `loaders` beside it.
- **`cargo xtask image --family <family>` builds both before mkosi runs**, in the container of the ARM image, and again only when their recipes or the date of the packages change. `cargo xtask card <family> <machine>` then makes the image to write to a card: the disk image with the loader of that machine.
- **The kernel is recent and its source is pinned**: a release of Linux with a series kept in the repository or, if the family has a maintained tree, a commit of that tree. Never the old kernel of a manufacturer. Each patch keeps its author, origin and licence.
- **Which patches enter**: what the machine needs to start, show, sound, be played, sleep and connect. The limits of 0045 hold but for the number: a fault that is understood, no setting forced to please one program, no driver where the kernel's own drivers do the work.
- **The updates of a family are its own.** `ImageId=` is `hearth-<family>`, and the files of an update carry it, so a console never takes another's. `cargo xtask update --family <family>` makes one. One release and one signed list hold them all.
- **A family ends** when the kernel of the ARM image is enough: its last version takes the files of the ARM image.
- **A family that nobody has tried on a machine is not in a release.** Its image is built, and offered as a trial only.

## The H700
- **The kernel** is that of Arch Linux ARM, the same version and configuration, with the drivers it leaves out, without the processors of other makers, and with the series of `image/arm64/h700/packages`. The package also carries the commands that wake each panel, which its driver reads as firmware, from ROCKNIX.
- **The buttons and the sticks use the kernel's own drivers** (`gpio-keys`, `adc-joystick`), as in the official device trees. The range and the direction of the sticks are those of ROCKNIX's driver, which contradicts the official tree on the vertical axes (unverified). ROCKNIX replaces them with a driver of its own, which is left out. InputPlumber joins the two into one controller (unverified).
- **U-Boot is written 256 KiB into the card**, where this chip looks after 8 KiB, which the partition table covers. The other chips of Allwinner look at 128 KiB; U-Boot's source knows the difference. With UEFI and without display or network it takes 723 KB, so it ends before the first partition.
- **The model is chosen when the card is written.** Nothing the chip can read tells the models apart, nor the panels that one model got over time. There is one loader file for each model and panel, which differ only in the name U-Boot gives the machine. U-Boot also writes that name to the SMBIOS table, so that the hardware database tells the models apart as it does on a PC. In a VM whose U-Boot has each of the 18 names in turn, systemd-stub takes the kernel's tree of that machine and panel, and Linux reads the name. With a name that no tree has, Linux starts with U-Boot's own tree, which describes no screen. Whether a panel answers when the kernel asks for its identifier is to be tried on a machine: it would spare the player the choice of the panel. The memory differs too: the loader is for LPDDR4, and ROCKNIX has a second one for consoles with LPDDR3, which Hearth does not make yet.
- **The factory reset does not work yet.** systemd keeps the request in an EFI variable, and Linux cannot write one there: U-Boot keeps them in a file of the boot partition, which it no longer writes once Linux runs. Settings says that the reset failed, and nothing is erased (read in the code). The same is expected of a Chromebook ([0082](0082-how-a-chromebook-starts.md)). U-Boot can leave the writing of that file to the system (`CONFIG_EFI_RT_VOLATILE_STORE`), which kept a variable across a restart in a VM.
- **It runs from the card.** Hearth never writes to another card or to the system the console came with.

## What it costs
| | At each kernel version | All the time |
|---|---|---|
| Series of the H700 | Apply about 25 patches, read them again, rewrite those that conflict | Follow their authors, and drop what Linux takes |
| Build | One compilation, kept until the series, the configuration or the version changes | An ARM image more to build at night and at each release |
| Tests | The scenarios on the image, with the screen of a VM | Screen, buttons, sound and sleep need the machine: no VM has them |
| Release | | One more set of files, about 2 GB |

A first measure: of ROCKNIX's 24 patches for 7.3.5 that this series would take, 23 apply to 7.4 as they are, and one needed four lines changed.

**A security fix of the kernel** reaches a family when its series applies. If it does not within a week, the family's release waits and says so; the other machines do not wait.

## Alternatives rejected
- **The series in the kernel of every ARM machine**: past the limit of 0045, and its risk for all.
- **Two kernels in the ARM image**: the installer or the boot loader would choose, and every machine would download both.
- **The kernel of ROCKNIX as it is built**: with it comes a configuration without what Hearth's image needs, dm-verity among others (unverified), and no control of when it changes.
- **Waiting for Linux**: the display series has been on the mailing lists since 2024.

## What would change it
- The display of the H700 in an official kernel: the family goes back to the ARM image, or keeps a series short enough for 0045.
- A third family: the time they take together is counted before it is added.
