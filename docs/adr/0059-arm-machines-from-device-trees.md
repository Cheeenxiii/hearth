# 0059: The ARM machines are found in Linux's device trees

Status: accepted (2026-12-24). Amends [0050](0050-an-image-for-64-bit-arm.md): a family no longer brings its drivers. No machine tried yet.

## Context
0050 adds machines by families, each with its graphics drivers in the initrd and its firmware, chosen by hand. Most of that can be read: Linux publishes a device tree for each machine, which names every device and what it depends on, and a kernel lists the devices that its drivers are for. Support should grow with Linux, not with our own work ([#337](https://github.com/hearth-console/hearth/issues/337)).

## Decision
**`cargo xtask machines` reads the packages of the kernel and of its firmware.** For each device tree it takes the storage, the USB ports, the display and the GPU, follows what they need (bus, clocks, supplies, PHYs, power domains, pins, the other end of a video link, the devices that a driver creates for another), and looks for a driver of each. All of the display must have one, but a single working storage and USB port are enough. A GPU without OpenGL ES 3, or without the firmware that its device tree names, does not count.

It writes two files, kept in the repository:

- **The modules of the initrd**, `image/mkosi.conf.d/arm64/mkosi.conf.d/machines.conf`: all those that a covered machine needs, so the image is still one for all.
- **[The list of machines](../arm-machines.md)**, with what the others lack when it is a single thing, and how many are left out for want of a part.

`image-arm64` checks that both are those of the packages. At each new date, running the command and reading the difference tells which machines were gained or lost.

**A machine of the list is "expected to start", never "supported"**, until someone tries it. A driver that exists may not work.

**What stays by hand is how the machine starts.** One with UEFI, or with a U-Boot in its own memory, needs nothing from Hearth but, for the first, its device tree. The others need a boot loader, as in [0082](0082-how-a-chromebook-starts.md).

**The firmware of every GPU is in the image**: 7 MB for Qualcomm's, out of 593, and the package that holds that of Mali's, 49 MB, all before compression. The initrd holds only what the modules declare. `msm` declares nothing, and loads its firmware when a program first opens the GPU, by when `/usr` is there.

## What was tried
- **The command finds the list made by hand** for the Chromebooks with a Snapdragon 7c: `msm`, `qcom-refgen-regulator`, `parade-ps8640` and `panel-edp`, and nothing else.
- It reads the 1623 device trees of Linux 7.4 in a minute.
- It gives the Raspberry Pi 4 its three modules, and tells that the panel of the RG353P has no driver.

## What it gets wrong
- **It asks for a driver of each device in the way, not for a working one.** It misses what a device tree does not say, such as the USB hub of the Snapdragon 7c, which Linux switches off.
- **Some drivers do not declare their devices.** A device named in a module, or in the kernel itself, is then taken as driven by it.
- **A machine without a node for its storage is taken to have an NVMe drive** if it has a PCI Express bus: a device tree does not tell what is on it.
- **Parts are found by the name of their node**, which makers choose. The number of machines left out shows when a name is missed.
- **The firmware that a driver chooses by itself is not checked**, only the one that the device tree names.

## Alternatives rejected
- **Every module in the initrd**: 200 MB, loaded at each start and written with each update.
- **An initrd that finds the modules on the running machine**, as those of installed systems do: the image is built before the machine is known.
- **A list by family, written by hand**: what this replaces.

## Consequences
- **The initrd holds the graphics drivers of all these machines**, and grows with the list. Its size is read in the first image, and the start of the others must not suffer from it.
- **Options that the kernel lacks cost whole families**: they show as missing drivers, and are reasons for the kernel of [0045](0045-one-kernel-with-a-tracked-series.md).
