# 0005: Four-level cloud validation

Status: accepted (2026-12-21), amended (2026-12-21, 2026-12-22, 2026-12-23), also by [0033](0033-main-is-the-unstable-line.md) and [0050](0050-an-image-for-64-bit-arm.md) (level 3 on ARM), detailed by [0061](0061-a-drive-that-tests-a-machine.md) (level 4)

## Context
In the earlier project every check depended on a machine and a person. The first session on the Deck found five defects that green tests had missed, often because they did not run the assembled product (post-mortem of the previous prototype: `research/m5/DECK-TEST-POSTMORTEM.md` in the hearth-old repository, which is not public).

## Decision
1. Logic (unit, property), everywhere.
2. Assembled product: real binaries without a VM, Mesa software rendering, replayed input, screenshots and audio compared. Amended below.
3. Real image under QEMU in CI: uhid, one or two simulated screens, install, update, rollback; evidence as artifacts.
4. Real hardware: a self-test USB drive, used exceptionally, results in [`docs/hardware-log.md`](../hardware-log.md).

## Consequences
- Agent containers have no KVM, uinput or uhid: they run levels 1 and 2; level 3 runs in CI.
- Unverified at first: hardware virtualization on hosted runners; uhid replay of controllers.
- The cloud cannot prove absolute performance, real driver defects, real suspend, sound quality or Bluetooth.

## What would change it
A CI without usable virtualization (fall back to slower QEMU emulation); a real machine becoming available.

## Amended (2026-12-21)
The rule is unchanged: the judge is the assembled product. What each level runs changes with the in-house compositor ([0006](0006-in-house-smithay-compositor.md)).

1. Logic: adds fuzzing of the package reader (hostile input) and UI state driven by a virtual clock.
2. Assembled product: the compositor's headless engine replaces labwc. It provides virtual outputs of any size and orientation, hot-plug and unplug, and exact capture of every frame, inside an agent container. Dual screen is therefore tested without QEMU. The UI is captured with Mesa's software OpenGL (llvmpipe), pinned by the image snapshot (pixel stability across runs unverified; corrected 2026-12-23: the edges of text can differ by a few levels out of 255, between two runs of the same image and within one), because Qt Quick's software backend draws no shader effects ([0010](0010-ui-toolkit-by-prototype.md)).
3. Image in a VM: adds hardware twins and injected faults.
   - A twin is test data, one TOML file per machine under `tests/twins/`, reproducing what the software sees of the machine from public sources: QEMU presents its DMI strings, so hwdb rules and InputPlumber profiles match as on the real machine; an external controller is a USB gadget on the guest's dummy host controller (`dummy_hcd`), which presents the descriptors of a wired Xbox 360 controller so the kernel driver and InputPlumber attach to it, and recorded reports are replayed; the panel has its native size and orientation, in the VM and in the headless engine. (Corrected 2026-12-22: twins were planned as directories, and controllers as uhid devices.)
   - Injected faults: kill the shell during a game (the game continues); kill the game host (back to home with a message); kill the compositor (recovers within seconds); power off the VM at random instants during an update (it always boots again); remove the USB drive during an import.
   - Pictures (2026-12-22): they are part of the verdict, not evidence alone. An output that must be lit shows more than one colour, one that must be off is off, the test game is upright, and the game, quick access and home are different screens. In the `games` scenario the shell is masked, so every output must show the compositor's background alone. Exact comparison stays in level 2.
4. Real hardware: unchanged; results go in the hardware log, for any machine.

The harness acts from outside, by signals and systemd. Product binaries carry no test hooks.

Still unproven in the cloud: absolute performance, real GPU drivers, hardware suspend, speakers, Bluetooth. Software OpenGL without `/dev/dri` serves the headless engine and the shell; the Steam Deck's own controller is not emulated.

## Amended (2026-12-22)
Level 3 had grown to 22 scenarios in a row, 38 to 65 minutes on every PR. It becomes a pipeline of stages, as [continuous integration practice](https://martinfowler.com/articles/continuousIntegration.html) recommends: fast checks on every push, scenarios that a merge waits for, with ten minutes as the target, and longer ones after it.

GitHub's merge queue would run the second stage on the exact result of the merge, but a repository owned by a user cannot have one. Draft PRs, which GitHub does not merge, and a required check do the same but for changes merged in between, which the run on main covers.

- **On every push:** levels 1 and 2 without the shell captures.
- **Before the merge,** once a PR is no longer a draft, on its last commit: the shell captures, two displays at once, a hung compositor, USB drives and time zone, a shell killed during play, InputPlumber killed during play, fifty trips between the game and home, installation, update.
- **After the merge, on main:** ten minutes of play on one display and on two, power cuts during updates, rollback, factory reset, crashes, failed boots, a damaged system, the controller recording, the game unit checks that level 2 also runs.
- **Dropped:** the plain boots of the Steam Deck and of the 1080p TV, which other scenarios on the same twins decide as their first step, and that of a 720p TV, which only differed by a smaller 16:9 mode.

A regression that only the stage on main sees can reach main, but not a published image: publishing needs every scenario. Which PRs wait for the image, and what comes of a tested one, is decided in [0033](0033-main-is-the-unstable-line.md).

The scenarios that a merge waits for run in the job that built the image. Three parallel jobs were a few minutes faster when runners were free, and could be run again without building the image, but they queued again after the build, and the free plan's 20 concurrent jobs are often all taken.

## Amended (2026-12-23)
Levels 1 and 2 also run on GitHub's 64-bit ARM runners, free for public repositories: Hearth, its shell and its cores are compiled and tested there, natively, so that the code is still portable when the ARM image is built. They run once a PR is ready and on main, and no merge waits for them until they have proven stable. Level 3 does not: these runners have no `/dev/kvm`, and there is no ARM image to start.

## Amended (2026-12-23): a budget
Hearth must keep to small machines, and nothing measured what it takes. Each scenario of level 3 that ends with a power off now records, from the guest's journal, the highest memory use of the compositor, the shell and the game, and the time from the kernel's start to the first screen. It fails over a limit (`xtask/src/vm/budget.rs`): 384, 576 and 128 MiB, where the highest figures of the day were 320, 492 and 94, and 40 seconds, where the slowest start took 26. Ten minutes on two screens, a game on two discs and a Windows game have higher ones: the shell took up to 645 MiB with two screens, for a reason still to be found, and the Windows game 743, or 1,041 in the scenario without a shell, with Proton and the files it copies before the first start. The shell has 672 MiB in the scenario of the Windows game since the player answers there a game that asks before it installs (ADR 0056): the transfers, their dialog and the keyboard over the program took it from 436 to 582, and it is back at 392 after the restart that follows. The import scenario runs with 1 GB of memory.

The figures are those of the last boot. A program that a scenario restarts may lack the report of a run, which other scenarios make up for.

These figures only compare one build with another: the VM draws with its processor, and level 4 measures real machines. A limit is raised in the PR that needs it, which says what the player gets for it.
