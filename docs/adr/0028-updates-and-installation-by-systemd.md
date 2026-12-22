# 0028: systemd-sysupdate and systemd-repart write the disk, the shell drives them

Status: accepted (2026-12-21), amends [0001](0001-mkosi-on-pinned-arch.md), settles two choices of [0008](0008-no-in-house-privileged-code.md). In the image; the shell's screens and the signatures are not built yet.

## Context
Milestone 2 brings updates from a USB drive with automatic rollback, and installation to the internal disk ([lifecycle.md](../design/lifecycle.md#update)). Record 0008 allows no privileged code of our own and left the choice between systemd's services and template units around its tools. Record 0001 noted that systemd-sysupdate verifies a signature only on a downloaded source. The pinned snapshot has systemd 262.

## Decision
**Updates.** Three transfers in `sysupdate.d`: the hash tree, `/usr`, then the unified kernel image, last, so that a new version can be started only once its system is complete. The kernel image is installed with three attempts, and the running version is protected from replacement.

- The source is a directory of files with a signed `SHA256SUMS`, read as a `url-file` source with a `file://` address. The signature is then checked before anything is written, and each file's hash before the new version can be started, by the same mechanism as a later download. A damaged update costs the content of the unused slot and nothing else. systemd 262 accepts `file://` there but calls its support unofficial in its source; its own test suite relies on it.
- The shell starts the update and follows its progress through `org.freedesktop.sysupdate1`, which systemd's own policy already grants to the active local session. systemd calls this interface experimental and has announced its removal in favour of a Varlink one, which in systemd 262 lists and checks versions but cannot install one. The pinned snapshot keeps the current interface until the shell can move.

**Interrupted and failed updates.** systemd-sysupdate takes neither an update that stopped part-way nor a version already installed, even one that failed its trial. `hearth-update-prepare.service` runs its `vacuum` and keeps only the running version. The shell starts it, with a polkit rule for this one unit, when a drive holds an update, before it asks which version is new; the next update would overwrite that slot anyway. The unit does nothing while a version has attempts left, so an update that waits for the restart is kept. It stops an update being written rather than run beside it, so the shell first asks `org.freedesktop.sysupdate1` for running jobs. It also runs before `systemd-factory-reset-request.service`, systemd's own unit, which the session may start too: systemd-repart does not know an unfinished slot (record 0027). `factory-reset.target`, systemd's usual entry, is not used: it also clears the TPM, which firmware asks to confirm, and restarts without logind.

**Confirming a version.** A oneshot system unit, run as the player's user and required by `boot-complete.target`, waits until `hearth-shell.service` is ready, which is its first frame. It restarts the machine if the shell fails first, even once, or 120 s pass. systemd-bless-boot pulls the target in only on a boot that is on trial, and marks the version good once the target is reached. After three attempts systemd-boot starts the previous version. The shell reports nothing itself and needs no permission. The boot loader is the one part both versions share: a version updates it only from the first boot after its trial.

**Presets.** Before the first update ships, the image disables presets and enables each unit it needs with a static link (record 0019), so that an update changes which units run.

**Installation.** `hearth-install@<disk>.service`, the template unit of record 0008, has [systemd-repart](https://www.freedesktop.org/software/systemd/man/latest/systemd-repart.html) erase the chosen disk and write all the partitions of record 0027: a boot partition with the boot loader and the running kernel image, block copies of the running `/usr` and its hash tree, the empty slot, and the state partition.

- The unit calls systemd-repart through its Varlink interface `io.systemd.Repart`, which answers root only, hence the unit. The progress it reports goes to `/run/hearth-install/progress`, a sequence of JSON texts that the shell reads.
- What the player chose on the medium, the language first, reaches the installed system as files: the shell writes them to `/run/hearth-install/state`, whose content systemd-repart copies to `/var/lib/hearth` in the new state partition.
- The shell takes the list of disks from udisks2. A polkit rule lets the player's session start the unit, which refuses to start outside the installer, or on a disk that a udev rule of ours does not list: whole disks, except the one the system runs from. A disk that already holds the same version has the medium's partition identifiers for it, so the kernel command line names `/usr` and its hash tree by links that a second udev rule makes on the disk that was booted only. systemd recognises that disk by the identifier of its boot partition, which is therefore new in each medium file and on each installed disk.

**Installation medium.** The same image, started from a second profile of its kernel image whose root is in memory: it neither creates slots on the USB drive nor keeps state there, so a small drive is enough. A factory reset requested before the medium started waits for the console's own disk; if that disk is installed instead, the new system erases its state at its first start, and the player chooses the language again. `cargo xtask installer` makes it by changing which profile the boot loader starts and the boot partition's identifier. An installed console's kernel image has that profile too; its boot menu, which needs a keyboard, can start it, and it then offers the other disks only.

## Alternatives rejected
- `hearth-update@.service` around the command-line tool (the fallback of record 0008): progress and errors would be read from text.
- [systemd-sysinstall](https://www.freedesktop.org/software/systemd/man/latest/systemd-sysinstall.html), which the session could call directly and which lists the disks itself: it installs the kernel image under a boot entry of its own making, not as the `EFI/Linux` file that systemd-sysupdate manages. The first version would never be counted, replaced or removed by updates.
- A local directory as the source of the transfers (`regular-file`): nothing checks the files before the version can be started, and a damaged update shows only as failed boots.
- [RAUC](https://rauc.io/): a second update stack with its own bundle format and boot loader integration, for what systemd already covers. It stays the way out if `file://` sources go away.
- A confirmation sent by the shell over D-Bus: a permission and a protocol for a fact the service manager already knows.

## Consequences
- An update needs a signing key for `SHA256SUMS` whose public half is in the image. The tests use a key made for the run; the release key is the project owner's.
- The installer writes no boot entry in the firmware: an installed disk starts through the default path `EFI/BOOT`, which a firmware that prefers another system's entry may pass over.
- The image needs `dosfstools` and `mtools`, which systemd-repart runs to fill the boot partition.
- The milestone is judged by updates interrupted at 100 random instants: the machine always starts again with its data ([ARCHITECTURE.md](../../ARCHITECTURE.md)). Each change to the image is tested with ten, and the `image` workflow started by hand with a hundred. The tests reset the machine, which keeps what the system had written: what a drive's own cache loses in a power cut is not simulated. The data they check is a file written before the update.
- The level 3 scenario `factory-reset` requests a reset while an update is being written, on a disk too small for a third slot: the same version starts again, without the player's data. Not tested (2026-12-22): a reset with no update under way, a reset after an update that a power cut interrupted, and a reset requested before the installation medium starts.

## What would change it
systemd-sysinstall able to install the kernel image where systemd-sysupdate looks for it: the shell could call it without a unit of ours. A snapshot whose systemd no longer has `org.freedesktop.sysupdate1`, and whose Varlink interface cannot install a version yet: a template unit running the command-line tool, as record 0008 foresaw. The end of `file://` sources: RAUC.
