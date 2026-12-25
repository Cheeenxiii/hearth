# 0061: A drive that tests a machine, and writes its report on itself

Status: accepted (2026-12-24); what is not built yet is at the [end](#built). Details level 4 of [0005](0005-four-level-cloud-validation.md). Extends [0028](0028-updates-and-installation-by-systemd.md) with a third profile of the kernel image, and gives a first form to the export of logs of [0008](0008-no-in-house-privileged-code.md). An exception to [0014](0014-no-splash-before-the-compositor.md): the text of the start is shown.

## Context
Level 4 of the tests is "a self-test USB drive", for the day a real machine exists, and nothing said more. The first tries will be on machines that nobody working on Hearth can reach, and the first ARM ones are expected to fail early: a dark screen, no USB, no Wi-Fi. Their owner has a controller and perhaps a camera, neither a terminal nor a network. A failure that leaves no trace costs a session and teaches nothing.

## Decision
**The drive starts the image itself**, through a profile of its kernel image, as the installation medium does. What is tested is the system that would be installed, byte for byte. `cargo xtask self-test` makes it from any image, for either processor. For a machine that starts from a card with its own boot loader, `cargo xtask card --self-test` makes the card ([0069](0069-a-family-with-a-kernel-of-its-own.md)).

**It changes nothing on the machine by itself.** The state is in memory, no partition is created or formatted, and the machine's own disks are mounted read-only at most. The units of systemd that leave something in the firmware or in the TPM are off: the token of the boot loader, the request of a factory reset, the record of a hibernated system, saved crash reports, keys. What the player asks for still applies: a time set in Settings goes to the machine's clock.

**The report is written without asking, from the start and beside the session.** `hearth-report`, a system unit that runs as the player's account, starts before the compositor and stops after it. It needs neither a screen, a controller nor the session, so a machine that shows nothing leaves a report too. Every five seconds it brings the drive up to date and has it write, so pulling the plug should lose a few seconds, or more while a core dump is copied (unverified).

**The report is a folder for each start**, on a FAT partition named `HEARTH` that any computer opens:

| File | Content |
|---|---|
| `report.toml` | The machine (firmware or device tree), the displays with their EDID, the input devices with what they can send, every device with its driver, those without one first; when each program of the session was up, and what `hearth-machine` learnt from the drivers ([0048](0048-what-a-machine-can-run.md)) |
| `journal.export` | The whole journal, kernel included, in the [Journal Export Format](https://systemd.io/JOURNAL_EXPORT_FORMATS/) |
| `crashes/` | The core dumps of the session, but one that would not leave room for the journal |

- Folders are numbered, because a machine without a battery for its clock does not know the date.
- It is what a [twin](../../tests/twins/README.md) and an entry of the [hardware log](../hardware-log.md) are made from.
- Nothing is sent anywhere. The report holds identifiers of the player's devices, such as the serial number in the EDID of a display and hardware addresses in the journal: whoever publishes one removes them first.

**The text of the start is on the screen**, unlike everywhere else ([0014](0014-no-splash-before-the-compositor.md)). A machine that stops before its USB drive answers cannot write a report, and a photograph of the last lines is then all there is. It does not restart either, as a console does, so the lines stay (unverified).

**The tests that need the player are a program of their own**, in the shell's place, as `hearth-recovery` is ([0015](0015-text-is-a-client-surface.md)): the picture, the sound of each speaker, the buttons, vibration, touch, the radios, sleep. They need a controller alone, and no network.

- A question that gets no answer in time counts as "blocked", never as passed, and the next one follows. A machine whose controller does not work still goes through all of them.
- Each verdict goes in the report at once: the test of sleep may be the last thing the machine does.
- At the end, Hearth itself starts from the drive, to be tried.

## Alternatives rejected
- **A test system of its own**, on another distribution or an image made for it: it would tell of other drivers and of another compositor.
- **The installation medium with one more choice.** The report has to be written before anyone can choose, and a medium that erases disks is not one to lend.
- **A mode of the shell**: test code in the product's largest program, and no test when the shell is what fails.
- **`systemd-journald` writing on the drive directly**: its files need a file system that Windows does not open, or lose more when the power is cut.
- **A report sent over the network**: the network is among what is tested, and the console sends nothing.

## Consequences
- Every installed system holds `hearth-report` and the profile. Both are idle there: only the drive's command line names the unit.
- The drive must come before the disk in the firmware's order, and on a Chromebook or a board its boot loader must find it ([0050](0050-an-image-for-64-bit-arm.md)).
- The level 3 scenario `self-test` starts the drive beside a disk that holds Hearth. It reads the report back, compares the disk with what it was, byte for byte, and looks for the token of the boot loader in the firmware. It starts a session and powers off as usual: that a report outlives a session that never starts, or the plug, is unverified.
- A program that writes logs to a drive exists. Exporting those of an installed console from developer mode can use it, once a player can choose the drive.

## Built
The drive, its report and the scenario. Until the tests with the player are, Hearth starts right after the report has begun. Its Settings still offer a factory reset and updates, which cannot succeed there.

## What would change it
A first real machine: what its report lacked.
