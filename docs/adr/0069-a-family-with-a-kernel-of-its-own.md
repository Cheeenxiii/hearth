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
- **`cargo xtask image --family <family>` builds both before mkosi runs**, in the container of the ARM image, and again only when their recipes or the date of the packages change. `cargo xtask card <family> <machine>` then makes the image to write to a card: the disk image with the loader of that machine. With `--self-test` it is the drive of [0061](0061-a-drive-that-tests-a-machine.md), for the [first try](../first-try-h700.md) of a machine.
- **The kernel is recent and its source is pinned**: a release of Linux with a series kept in the repository or, if the family has a maintained tree, a commit of that tree. Never the old kernel of a manufacturer. Each patch keeps its author, origin and licence.
- **The notices are in the image** ([0039](0039-licence-notices-from-the-build.md)), those of the boot loader too, which is on the card and in no package. **The sources** of what a family replaces, and of its boot loader, are published with those of the other packages, before the first release ([0050](0050-an-image-for-64-bit-arm.md#consequences)). The recipes name each by its hash or its commit.
- **Which patches enter**: what the machine needs to start, show, sound, be played, sleep and connect. The limits of 0045 hold but for the number: a fault that is understood, no setting forced to please one program, no driver where the kernel's own drivers do the work.
- **The updates of a family are its own.** `ImageId=` is `hearth-<family>`, and the files of an update carry it, so a console never takes another's. `cargo xtask update --family <family>` makes one. One release and one signed list hold them all.
- **A family ends** when the kernel of the ARM image is enough: its last version takes the files of the ARM image.
- **A family that nobody has tried on a machine is not in a release.** Its image is built, and offered as a trial only.

## The H700
- **The kernel** is that of Arch Linux ARM, the same version and configuration, with the drivers it leaves out, without the processors of other makers, and with the series of `image/arm64/h700/packages`. The package also carries the commands that wake each panel, which its driver reads as firmware, from ROCKNIX.
- **The buttons and the sticks use the kernel's own drivers** (`gpio-keys`, `adc-joystick`), as the official device trees do. The range and the direction of the sticks are those of ROCKNIX's driver, which contradicts the official tree on the vertical axes (unverified). ROCKNIX replaces them with a driver of its own, which is left out. InputPlumber joins the two into one controller (unverified).
- **The vibration motor uses the kernel's `pwm-vibrator`**, and InputPlumber passes the rumble of the virtual controller to it: tried in a VM with a simulated motor, unverified on a machine. One patch corrects the kernel's rumble code, which could leave a motor running.
- **Sleep is that of the kernel alone** (`s2idle`): the firmware that Hearth builds has no deeper one. The power button, the lid and the USB plug wake it (unverified). ROCKNIX [sleeps deeper](https://github.com/ROCKNIX/distribution/pull/3316) with a patch to the firmware, for a battery that lasts little longer (2.5 to 3.3 % an hour against 3 to 4 %) but without the freezes that its users saw after many hours. In exchange, a console that loses its power while it sleeps [no longer starts](https://github.com/MagnominusGit/h700-suspend-stub/issues/1), even from its own system, until a computer repairs it over USB. Hearth does not take that risk.
- **The processor changes its speed with the load**, where Arch Linux ARM keeps it at the highest, and slows down from 90 °C (unverified). HDMI has a picture without sound: its driver is only in the maker's code.
- **U-Boot is written 256 KiB into the card**, where this chip looks after 8 KiB, which the partition table covers. The other chips of Allwinner look at 128 KiB; U-Boot's source knows the difference. With UEFI and without display or network it takes 714 KB, so it ends before the first partition.
- **The model is chosen when the card is written.** Nothing the chip can read tells the models apart, nor the panels that one model got over time. There is one loader file for each model and panel, which differ only in the name U-Boot gives the machine. U-Boot also writes that name to the SMBIOS table, so that the hardware database tells the models apart as it does on a PC. In a VM whose U-Boot has each of the names in turn, systemd-stub takes the kernel's tree of that machine and panel, and Linux reads the name. With a name that no tree has, Linux starts with U-Boot's own tree, which describes no screen. TetsuOS [read the identifier of a panel](https://github.com/iDentitY4/TetsuOS/pull/24) of an RG35XX SP through the lines that the kernel already drives. From the commands that wake them, the two panels of the RG34XX-SP, the RG35XX SP and the RG40XX have different controllers, so a driver could choose between them. The two of the RG35XX 2024, Plus and H may have the same one, and the player would still choose. That driver waits for the identifiers, read on machines: the kernel writes them to its log.
- **One loader starts both kinds of memory.** The same model can have LPDDR4 or LPDDR3, and nothing outside tells. As the maker's loader does, U-Boot reads one pin and sets the voltage, with patches [tried by their author](https://github.com/Jacob-Matthew-Cook/distribution/releases/tag/h700-dram-detect-20261006) on an RG35XX H and an RG SP (unverified in Hearth).
- **The factory reset does not work yet.** systemd keeps the request in an EFI variable, and Linux cannot write one there: U-Boot keeps them in a file of the boot partition, which it no longer writes once Linux runs. Settings says that the reset failed, and nothing is erased (read in the code). The same is expected of a Chromebook ([0082](0082-how-a-chromebook-starts.md)). U-Boot can leave the writing of that file to the system (`CONFIG_EFI_RT_VOLATILE_STORE`), which kept a variable across a restart in a VM.
- **It runs from the card.** Hearth never writes to another card or to the system the console came with.

## What it costs
| | At each kernel version | All the time |
|---|---|---|
| Series of the H700 | Apply about 35 patches, read them again, rewrite those that conflict | Follow their authors, and drop what Linux takes |
| Build | One compilation, kept until the series, the configuration or the version changes | An ARM image more to build at night and at each release |
| Tests | The scenarios on the image, with the screen of a VM | Screen, buttons, sound and sleep need the machine: no VM has them |
| Release | | One more set of files, about 2 GB |

A first measure: of the 24 patches that this series takes from ROCKNIX, made for 7.3.5, 22 apply to 7.4 as they are, one needed two lines changed, and one lost a part that Linux 7.4 has. Eleven more are ours, and a ninth is the tree of a console that ROCKNIX added since.

**A security fix of the kernel** reaches a family when its series applies. If it does not within a week, the family's release waits and says so; the other machines do not wait.

## Alternatives rejected
- **The series in the kernel of every ARM machine**: past the limit of 0045, and its risk for all.
- **Two kernels in the ARM image**: the installer or the boot loader would choose, and every machine would download both.
- **The kernel of ROCKNIX as it is built**: with it comes a configuration without what Hearth's image needs, dm-verity among others (unverified), and no control of when it changes.
- **Waiting for Linux**: the display series has been on the mailing lists since 2024.

## What would change it
- The display of the H700 in an official kernel: the family goes back to the ARM image, or keeps a series short enough for 0045.
- A third family: the time they take together is counted before it is added.
