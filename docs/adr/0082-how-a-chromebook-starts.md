# 0082: A Chromebook with a Snapdragon 7c starts through U-Boot

Status: accepted (2026-12-24). Completes [0050](0050-an-image-for-64-bit-arm.md) for its first family. Not tried on a machine.

## Context
The firmware of a Chromebook starts neither UEFI programs nor files: it looks for a partition of the type "ChromeOS kernel", checks the image in it, and starts it with the device tree that fits the machine. [#237](https://github.com/hearth-console/hearth/issues/237) left two ways open: U-Boot in that partition, which then gives UEFI, or Hearth's own kernel there, with the partition's counters doing the work of systemd-boot.

U-Boot was missing the drivers when the issue was written. Since August 2026 its main branch has most of those of the Snapdragon 7c (`sc7180`).

## Decision
**U-Boot goes in a ChromeOS kernel partition**, after the boot partition of the medium and of an installed disk: 16 MiB, about 6 MiB used. Everything after it is what 0050 describes, the same on every machine: systemd-boot, one kernel image per version, two slots, three attempts. Other machines ignore the partition, so there is still one image.

- **`image/arm64/chromebook/build.sh` builds it** from pinned commits of U-Boot and of ChromeOS's `futility`, which packs it. It is signed with the public keys of that repository.
- **Four patches of U-Boot**: the place in memory that its header asks for, which the firmware would refuse; the clock of the internal storage, without which it is not found; a check in the driver of the power domains, which read past the end of an empty table; and the supply of the USB hub, which the device tree now keeps on. Linux switches it off after 30 seconds unless it has a driver that the kernel of Arch Linux ARM leaves out, and every port is behind that hub. They are to be sent to U-Boot, and go once a release has them.
- **U-Boot reads the USB drive at USB 2 speed**: it has no driver for the USB 3 circuit of this chip, and then uses the other one. Linux has both.
- **USB first, then the internal storage**, so that the installer starts on a console that already has Hearth. A drive without a boot loader is passed over.
- **The device tree is the one the firmware chose and completed**, not one in the kernel image. The firmware adds what only it knows, such as the Bluetooth and Wi-Fi addresses, which a tree chosen later by systemd-stub would lose. The trees of all the family, 47 of them, are therefore in the partition, from U-Boot's copy of Linux's.
- **An update does not touch the partition**, as 0050 says of every boot loader. A new kernel must accept the device trees of the version that was installed, which Linux promises.

## What was tried
- The image of the partition passes the check of `futility`, which holds the code of the firmware, and is found by `cgpt` with its priority on a disk made by systemd-repart.
- By [the firmware's source](https://chromium.googlesource.com/chromiumos/platform/depthcharge/+/refs/heads/firmware-trogdor-13577.B/src/arch/arm/boot64.c), U-Boot is accepted as a kernel: it has the header of one, and the address computed from it is the start of the memory. The build checks that field.
- In a VM, U-Boot built for that VM with the same start-up commands starts Linux from the USB drive before the disk, and from the disk when the drive holds no boot loader, on disks with this partition.
- Every clock, reset and pin that the device trees give to USB 2 and to the storage has a driver in this U-Boot. It sets neither the supplies of the two nor their power domain, and relies on the firmware to leave them on.
- In the kernel of the image, every device of these machines that storage, USB and the display need has a driver, built in or in the initrd, but for the USB hub, whose supply the patch keeps on.

**Nothing of it has run on a Chromebook.** U-Boot's drivers for this chip are only compiled and compared with those of Linux, by reading.

## Alternatives rejected
- **Hearth's kernel image in the partition.** The path every other system takes on these machines, and the one to return to if U-Boot fails there. It needs its own partitions, update and confirmation of a version, for one family.
- **Waiting for the [series for `trogdor`](https://www.mail-archive.com/u-boot@lists.denx.de/msg548403.html)**, last seen in 2025. Most of it lets U-Boot replace a part of the firmware; started as a kernel, it gets the memory map and the device tree from the firmware.
- **Replacing the firmware**, which needs the machine to be opened.

## Consequences
- **The machine has to be in developer mode**, with starting from USB allowed (`crossystem dev_boot_usb=1`). That is done once in ChromeOS, with the keyboard, before Hearth exists on the machine, and erases it. At each start the firmware shows its own warning, for 30 seconds unless a key is pressed. Both are outside what a controller can do, and Hearth cannot change them.
- **Nothing is on the screen between the firmware and Hearth**: U-Boot has no driver for the display. If it finds nothing to start, the machine restarts.
- **In developer mode the firmware accepts a kernel signed by anyone.** dm-verity finds damage, not someone who holds the machine, as 0050 says.
- **Headphones take the sound** through a patch of the sound profile (`image/arm64/alsa-ucm-conf/0001-sc7180-headphones.patch`), to be sent to `alsa-ucm-conf`. Tried with the controls of these machines on a simulated card only.
- **Wi-Fi is expected not to work** until [#239](https://github.com/hearth-console/hearth/issues/239).
- **U-Boot is a release candidate** until v2027.01, the first release with these drivers.

## What would change it
- A machine where U-Boot finds neither USB nor the storage, and no small fix: Hearth's kernel image takes its place in the partition.
