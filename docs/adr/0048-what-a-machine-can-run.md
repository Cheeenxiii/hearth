# 0048: What a machine can run is read or measured, never guessed

Status: accepted (2026-12-24). Amends [0022](0022-libretro-cores.md), whose manifests fixed every option of a core for the Steam Deck, [0032](0032-windows-games-through-proton.md) and the compositor contract for the size of display a Windows game is shown, and [0037](0037-the-engine-for-windows-games.md) for the moment the shared environment is prepared. Extends to every engine what [0024](0024-original-screen.md) does for the original screen. Nothing of it is built: it is the plan of M24.

## Context
Hearth runs on any Linux machine, from an ARM handheld to a desktop PC, and does not adapt games to it yet:

- The manifest of PPSSPP draws every PSP game at 1440x816, three times the console's size, on a handheld's 800-line panel as on a 4K television. That of Azahar sets no size, so the core's default holds: the Nintendo 3DS's own 400x240, everywhere. The rule behind both is that of [0022](0022-libretro-cores.md), one fixed value for each option, chosen for the Steam Deck. No record gives a reason for either size, and neither was measured on a real GPU.
- A Windows game sees the display as it is. Many choose its full size at their first start, so a small machine on a 4K television starts them at a size it cannot draw in time (how many do is unverified).
- An engine whose GPU lacks what it needs ends with status 4, after the player pressed Play. `hearth-emu` needs OpenGL ES 3, and Azahar 3.2. Mesa gives [3.1 on a Mali-G31](https://docs.mesa3d.org/drivers/panfrost.html) and [2.0 on the GPU of a Raspberry Pi 3](https://docs.mesa3d.org/drivers/vc4.html). Version 3 of DXVK, which draws Direct3D 8 to 11, [asks for Vulkan 1.4](https://github.com/doitsujin/dxvk/wiki/Driver-support), and vkd3d-proton, which draws Direct3D 12, [for 1.3 and more](https://github.com/HansKristian-Work/vkd3d-proton#drivers).

Only "Original screen" adapts: the game host times its own shaders on the GPU, keeps the richest level that fits and remembers it. That works because the cost of a shader is known before the game starts. The exact cost of a 3D game is known only while it is played, but a console whose first game stutters has failed its player, so the first start needs an answer too.

## Decision
Three rules hold everywhere:

- **A fact may refuse, a measurement may adjust, and nothing else decides.** A driver without a feature is a fact. The speed of the machine is a measurement, made before the first game, and that of a game another, made while it is played.
- **No machine, GPU or game is named**, in code or in data. The same rule applies to all, and what is remembered of a game is what was measured, on this console.
- **The player sets nothing and sees no level, score or technical word.** Everything works without a network, and no measurement leaves the console.

### Facts
- **An engine says what it needs.** Its manifest gains `[requires]`: a version of OpenGL ES, or a version of Vulkan with the features and extensions the engine cannot do without. A processor that lacks an instruction set the engine was compiled for is the same kind of fact.
- **A program of its own asks the drivers**, once per boot and again when a GPU comes or goes, and writes the answer in the session's runtime directory. It is a process apart because a driver can crash the program that loads it. It runs with the devices a game unit has, the render nodes alone, and asks about the GPU `hearth-emu` draws with: a session program could open more, and report a driver no game gets. The shell compares the answer with the manifests. Displays stay the compositor's to know, and the battery UPower's.
- **When the program fails**, nothing is refused: the engine's own status 4 remains the last word.
- **A system that this console cannot run is said before the player tries.** Import marks its games, not selected, and a game already in the library, brought by a drive or another console, says it on its page in place of Play. The words are those of the design documents, and speak of the game and the console only.
- **Windows games are refused only when nothing can draw them.** Proton draws Direct3D with Vulkan, and has another way for versions 8 to 11, WineD3D, with OpenGL. The first trial of M24 says whether that way is good enough to be the rule on a GPU too old for DXVK, or whether Hearth asks for Vulkan; the need in the manifest follows. The libraries a program names in its file hint at the version it uses, but many load it later, so that hint refuses nothing.

### The first start
- **The console measures itself during the first boot**, while the player goes through its steps: no screen, no wait and no word about it. A few seconds for each 3D system (unverified).
- **It runs what a game runs.** For an emulated system, its own core in the engine's sandbox, without a window, plays a small program written by Hearth, as those of the core tests are, that draws like a demanding game: textured triangles, blending, several layers. The processor and the GPU are measured together, at each level. For Windows games, a small Direct3D program of Hearth's runs through Proton, once the environment they share is prepared, which then no longer delays the first game.
- **It is a mode of the engine, not a game.** The engine draws off screen, in a unit with the sandbox of a game but a name of its own, so that a shell that restarts never takes it for one, and with a save directory thrown away at the end. The Windows program needs a window: the compositor never stages it.
- **It lasts until the clocks have risen**: frames run without a pause for a minimum time, then until the timings are stable, up to a limit. Steady timings alone would also come from a GPU that never left its low clocks.
- **It climbs from the lightest level and stops at the first that does not fit**, as [0024](0024-original-screen.md) does, so a weak GPU is not kept busy under the first boot. Timings taken while the shell was drawing are left out.
- **A first start is careful.** It takes the richest level at which the processor and the GPU each leave half of the frame free, because some games ask for more than the program does. For a Windows game, the size offered comes from the same rule. The half is to be set by measurements on real GPUs.
- **Any system without a result is measured at home**, one at a time: after an update that changed the driver or the engine, another GPU, a lost cache, or a first boot too short. Starting a game, an import or a power off stops the measurement, and only a complete one is kept. One made on low power is made again once on normal power. The medium that installs Hearth never measures.
- **A game started before its system was measured waits for that one measurement**, with the spinner of any launch, for a few seconds at most.
- **When it fails or takes too long**, a first start takes the lightest level, and a Windows game the smaller of the real display and 1280x720. The measurement is tried again at home, and the next level is tried by the rule below, so a console is never held at the lightest by a failure.

### Emulated games
- **A manifest may list levels** for a system, from the lightest to the richest: core options that replace those of `exec`. A level changes the size at which the core draws, or another cost that only the picture shows. It never changes the speed, the timing or the content of a game: no skipped frame, no option that trades accuracy for speed.
- **The display sets the ceiling**: the smallest level that covers the drawn picture. A richer one would not show.
- **The engine measures the game as it is played**: the frames that were not ready when due, the CPU time of the core, and its GPU time. Pauses, loading a level for the first time and the first seconds are left out.
- **It goes down for late frames and up for spare time.** Late frames that last, over minutes of play and not one scene, take one level away when the GPU is what is late. A GPU time that would still fit at the next level, by the number of pixels, gives one more. A GPU that is not pressed lowers its clocks and looks slower than it is, so the way up errs on the low side.
- **A level that failed is tried again, less and less often**: after a few games played without late frames, then twice as many each time it fails. A hot day or a low battery therefore does not lower a game for good, and a game does not go back and forth between two levels.
- **Without GPU timings** ([0024](0024-original-screen.md) says when they cannot be trusted), late frames lower the level when the CPU time of the core fits its frame, and nothing raises it but the trials above, which a level never tried gets too.
- **What Hearth does itself does not count**: frames late during an import or an update are left out.
- **A change waits until the picture is not seen**: the next start or, to go down and if the core allows it, the return from home or quick access. A level never goes up while a game is open, since the host's framebuffer has the size declared at its start ([0040](0040-cores-that-draw-with-the-gpu.md)). A look that changes in the middle of play is a seam ([0024](0024-original-screen.md)).
- **A game that is badly late is the exception.** When it falls far behind for a few seconds, it goes down at once if the core can: a picture that softens once is a smaller seam than a slow game and broken sound. It never goes up this way.
- **Once games of a system were played**, what they sustained corrects the first start of the next ones.
- **The result is kept in the engine's cache**, per game, under a key made of the GPU, its driver, the size of the drawn picture and the version of the engine. Losing it only measures again.

### Windows games
- **A game sees the real machine**: GPU, memory, processor. Its own detection then works as on a computer, and Hearth changes none of its settings.
- **Hearth chooses the display it is shown.** The current size of that display is the one that the measurement of the first boot gives, never above the real one, then what this console sustained. The larger sizes stay in the list, so a player can choose one in the game, and the compositor scales the picture to the real display.
- **The offer is for that game alone.** The shell gives it to the compositor when it starts the game, and the compositor shows this client an output of that size, in `wl_output`, `xdg-output` and the size it configures. Every other client, `hearth-emu` included, keeps seeing the real one.
- **The larger sizes are modes that are not current**, which Wayland calls deprecated and Wine's driver still reads. If the trial shows that games do not get them, only the offered size is shown.
- **The shell decides and the library keeps the result**, per game, beside its play time. The shell gets both measurements: the rate of the game's new frames from the compositor, through `hearth_shell_v1`, and the GPU time of the game's processes from `hearth-pc`, the only one that sees them, through `org.hearth.Game1`. `hearth-pc` reads it from the [usage counters](https://docs.kernel.org/gpu/drm-usage-stats.html) of the kernel's drivers. A rate alone cannot tell a slow machine from a game that limits itself, so without these counters the size stays that of the first measurement.
- **The size is offered, not imposed.** A game that saved its own resolution keeps it.
- **A build of DXVK for older GPUs**, dxvk-sarek, is in CachyOS's Proton, for Vulkan 1.1 and 1.2, and [0037](0037-the-engine-for-windows-games.md) leaves it out of the image. The same trial compares it with WineD3D. Whichever is kept is chosen by what the driver offers, never by game.

### A game the machine cannot keep up with
When no setting helps, the page of the game says that it runs slower than it should on this console. It never says so before the game was played, and Play stays.

- **An emulated game** is slow when it misses its own frame rate at the lightest level, or when the CPU is what is late.
- **A Windows game** has no rate it should reach. It is slow under 30 new frames a second at the smallest size offered, with a GPU that is always busy. Nothing is said of one that kept a size of its own, or that waits for the CPU, since Hearth cannot tell why.
- **It takes several games played, and one good one removes it.** The engine tells the shell through a property of `org.hearth.Game1` while the game runs, and the library keeps it, so that it survives the end of the game and the loss of the cache.

### Proof without a machine
- The measurement of the first boot runs in the VM as on a console: it must complete, and the first start must use the level that the rule gives for its timings, both read in the journal. Whether a level holds is tested at level 1, since the speed of the VM varies.
- Level 1: the choices are functions of a report and of measurements. They are tested on reports written from public ones, such as those of [gpuinfo.org](https://vulkan.gpuinfo.org/), and on series of frame times: a steady game, a heavy scene, a throttled GPU, a game that limits itself.
- Level 2: with the software renderer, a test game far too heavy goes down, and one far too light goes up. Only the direction is checked, because the speed of the machine that runs the test varies.
- Level 3: the exit criterion of M24.
- No VM has the counters of a GPU, so for Windows games it proves the size offered and not its adjustment.
- The thresholds, the counters of real drivers and the behaviour of real games stay [unproven](../../ARCHITECTURE.md#unproven-until-real-hardware) until a real or rented GPU.

## Alternatives rejected
- **No measurement before the first game**, the first form of this plan: the project owner refused a bad first start.
- **A general benchmark that gives the machine a score.** Turning a score into a size needs a table of machines. Playing the system's own core at each level gives the answer itself.
- **A step of the first boot that shows the measurement**: a wait, and a technical matter, for nothing the player can decide.
- **A table of machines or of games**, as compatibility lists are: never complete, wrong after each update of a driver, and refused by [0009](0009-inputplumber-and-standard-hardware-knowledge.md) and [0037](0037-the-engine-for-windows-games.md).
- **Estimates from other players.** Valve [tests one](https://www.tomshardware.com/video-games/pc-gaming/steam-starts-gathering-fps-data-with-latest-client-update-company-to-estimate-framerates-based-on-your-hardware-beta-feature-to-focus-on-steamos-devices). It needs a network, a service and data sent from consoles. What a store publishes about its games may be shown with M9.
- **Quality or performance as a setting.** The player would judge what the console can measure.
- **A resolution that changes all the time.** A visible seam, and most cores rebuild their targets for it.
- **Editing the settings files of Windows games**: a rule for each game.

## Consequences
- The engine manifest gains `[requires]` and levels, `org.hearth.Game1` and `hearth_shell_v1` the measurements and the offered size, the library what it keeps of them, and the import and the game page a state each.
- A first start is often plainer than it could be, and the next ones are finer. A game far heavier than the program of the measurement can still be late for a few seconds.
- The image carries the programs of the measurement, one for each 3D system and one for Windows games.
- M24 opens with a trial, on which the part for Windows games rests: WineD3D and dxvk-sarek on old GPUs, and whether Wine's Wayland driver, under Hearth's compositor, takes the offered size as the desktop's and still lets a game use a larger one.
- A machine with two GPUs needs a choice that this record does not make. A core draws on the host's GPU ([0043](0043-cores-that-draw-with-vulkan.md)).
- Limits on the frame rate and on power, to make less heat, belong to [#225](https://github.com/hearth-console/hearth/issues/225), which can use the same measurements.

## What would change it
Measurements on real GPUs that do not predict the next start of a game; Wine ignoring the size it is offered; a standard way for a game to say what it needs.
