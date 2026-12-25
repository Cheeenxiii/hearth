# 0061: A drive that tests a machine, and writes its report on itself

Status: accepted (2026-12-24); what is not built yet is at the [end](#built). Details level 4 of [0005](0005-four-level-cloud-validation.md). Extends [0028](0028-updates-and-installation-by-systemd.md) with a third profile of the kernel image, and gives a first form to the export of logs of [0008](0008-no-in-house-privileged-code.md). An exception to [0014](0014-no-splash-before-the-compositor.md): the text of the start is shown.

## Context
Level 4 of the tests is "a self-test USB drive", for the day a real machine exists, and nothing said more. The first tries will be on machines that nobody working on Hearth can reach, and the first ARM ones are expected to fail early: a dark screen, no USB, no Wi-Fi. Their owner has a controller and perhaps a camera, neither a terminal nor a network. A failure that leaves no trace costs a session and teaches nothing.

## Decision
**The drive starts the image itself**, through a profile of its kernel image, as the installation medium does. What is tested is the system that would be installed, byte for byte. `cargo xtask self-test` makes it from any image, for either processor.

**It changes nothing on the machine by itself.** The state is in memory, no partition is created or formatted, and the machine's own disks are mounted read-only at most. The units of systemd that leave something in the firmware or in the TPM are off: the token of the boot loader, the request of a factory reset, the record of a hibernated system, saved crash reports, keys. What the player asks for still applies: a time set in Settings goes to the machine's clock.

**The report is written without asking, from the start and beside the session.** `hearth-report`, a system unit that runs as the player's account, starts before the compositor and stops after it. It needs neither a screen, a controller nor the session, so a machine that shows nothing leaves a report too. Every five seconds it brings the drive up to date and has it write, so pulling the plug should lose a few seconds, or more while a core dump is copied (unverified).

**The report is a folder for each start**, on a FAT partition named `HEARTH` that any computer opens:

| File | Content |
|---|---|
| `report.toml` | The machine (firmware or device tree), the displays with their EDID, the input devices with what they can send, every device with its driver, those without one first; when each program of the session was up, and what `hearth-machine` learnt from the drivers ([0048](0048-what-a-machine-can-run.md)), and the verdicts of the tests |
| `journal.export` | The whole journal, kernel included, in the [Journal Export Format](https://systemd.io/JOURNAL_EXPORT_FORMATS/) |
| `crashes/` | The core dumps of the session, but one that would not leave room for the journal |

- Folders are numbered, because a machine without a battery for its clock does not know the date.
- It is what a [twin](../../tests/twins/README.md) and an entry of the [hardware log](../hardware-log.md) are made from.
- Nothing is sent anywhere. The report holds identifiers of the player's devices, such as the serial number in the EDID of a display and hardware addresses in the journal: whoever publishes one removes them first.

**The text of the start is on the screen**, unlike everywhere else ([0014](0014-no-splash-before-the-compositor.md)). A machine that stops before its USB drive answers cannot write a report, and a photograph of the last lines is then all there is. It does not restart either, as a console does, so the lines stay (unverified).

**The tests that need the player are a program of their own**, `hearth-self-test`, in the shell's place before the shell starts, as `hearth-recovery` is after it fails ([0015](0015-text-is-a-client-surface.md)); both use the crate `hearth-shell-client` for their windows and their input. It tests the picture, the sound of each speaker, the buttons, vibration, touch, the radios, sleep. They need a controller alone, and no network.

- Every test is in the report from the start, as "blocked", until it has an answer. A question that gets none in time stays so, never passed, and the next one follows; so do the tests that a crash cuts off.
- A sound plays on one side, then on the other, and the player tells where it is heard, which finds a dead speaker, two that are swapped, and one that plays both sides. It goes to the output in use, louder than the interface.
- The controller in the player's hand vibrates again and again, and the player tells whether they feel it, both motors together. The program asks the compositor for each vibration, which ends it, so that a program that crashes leaves no motor on. A controller whose motors no driver offers is not asked about: its vibration is "not-applicable", and the report lists what each input device can do.
- Buttons, triggers and sticks are read raw ([0023](0023-controllers-in-the-shell-protocol.md)), one asked for at a time, on the controller used last, which the report names. Which one can change: by pressing a button on another before the first answer, or after the one tested has gone, which is waited for.
- When another button answers, the same one is asked for again, and fails unless it then answers. A player who tries every button until one passes hides a button that acts as another, so the report keeps the wrong answers of a test that passed. Two buttons that answer to one press are a wrong answer too.
- A stick is pushed up, then turned clockwise, which tells swapped and reversed axes. One that does not go around, or a trigger that stops short, fails, with how far it went.
- The verdicts go in a file that outlives the session, which `hearth-report` copies at its next round. A session that starts again after a failure does not ask again. The test of sleep, which may be the last thing the machine does, has to wait for that round.
- The shell's unit is ordered after that of the tests, and does not require it. The tests end after nine minutes in any case, and in under four when nobody answers. A program that hangs ends itself after a minute, with a core dump for the report.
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
- The level 3 scenario `self-test` starts the drive beside a disk that holds Hearth. It reads the report back, compares the disk with what it was, byte for byte, and looks for the token of the boot loader in the firmware. Nobody answers there, so the tests have to come to their end with every one blocked, and the shell to start all the same. It starts a session and powers off as usual: that a report outlives a session that never starts, or the plug, is unverified.
- A program that writes logs to a drive exists. Exporting those of an installed console from developer mode can use it, once a player can choose the drive.

## Built
The drive, its report, the scenario, and the tests of the picture, of the left and right speakers, of vibration and of the controller's buttons, triggers and sticks, which `cargo xtask shell-screens` goes through with a stand-in for InputPlumber. The report does not name the output that the sounds went to. Not yet: the other speakers of a surround system, each motor by itself, touch, the radios and sleep. The drive speaks English, the language of a system that nobody has set up. Settings still offers a factory reset and updates, which cannot succeed there.

## What would change it
A first real machine: what its report lacked.
