# 0048: What a machine can run is read from its drivers, then measured in play

Status: accepted (2026-12-24). Amends [0022](0022-libretro-cores.md), whose manifests fixed every option of a core for the Steam Deck, and [0032](0032-windows-games-through-proton.md) and the compositor contract, for the size of display a Windows game is shown. Extends to every engine what [0024](0024-original-screen.md) does for the original screen. It is the plan of M24; [what is built](#built) is at the end.

## Context
Hearth runs on any Linux machine, from an ARM handheld to a desktop PC, and does not adapt games to it yet:

- The manifest of PPSSPP draws every PSP game at 1440x816, three times the console's size, on a handheld's 800-line panel as on a 4K television. That of Azahar sets no size, so the core's default holds: the Nintendo 3DS's own 400x240, everywhere. The rule behind both is that of [0022](0022-libretro-cores.md), one fixed value for each option, chosen for the Steam Deck. No record gives a reason for either size, and neither was measured on a real GPU.
- A Windows game sees the display as it is. Many choose its full size at their first start, so a small machine on a 4K television starts them at a size it cannot draw in time (how many do is unverified).
- An engine whose GPU lacks what it needs ends with status 4, after the player pressed Play. `hearth-emu` needs OpenGL ES 3, and Azahar 3.2. Mesa gives [3.1 on a Mali-G31](https://docs.mesa3d.org/drivers/panfrost.html) and [2.0 on the GPU of a Raspberry Pi 3](https://docs.mesa3d.org/drivers/vc4.html). Version 3 of DXVK, which draws Direct3D 8 to 11, [asks for Vulkan 1.4](https://github.com/doitsujin/dxvk/wiki/Driver-support), and vkd3d-proton, which draws Direct3D 12, [for 1.3 and more](https://github.com/HansKristian-Work/vkd3d-proton#drivers).

Only "Original screen" adapts: the game host times its own shaders on the GPU, keeps the richest level that fits and remembers it. That works because the cost of a shader is known before the game starts. The exact cost of a 3D game is known only while it is played, but a console whose first game stutters has failed its player, so the first start needs an answer too.

## Decision
Three rules hold everywhere:

- **Facts may refuse a game and give its first start, measurements adjust it, and nothing else decides.** A driver without a feature is a fact. So are the units and the clock of a GPU, from which a first start is worked out. The speed of a game is a measurement, made while it is played.
- **No machine, GPU or game is named**, in code or in data. The same rule applies to all, and what is remembered of a game is what was measured, on this console.
- **The player sets nothing and sees no level, score or technical word.** Everything works without a network, and no measurement leaves the console.

### Facts
- **An engine says what it needs.** Its manifest gains `[requires]`: a version of OpenGL ES, or the features and extensions of Vulkan that the engine cannot do without. A version of Vulkan alone refuses nothing, since DXVK still runs on some drivers below the one it asks for. A processor that lacks an instruction set the engine was compiled for is the same kind of fact.
- **A program of its own asks the drivers**, each time the compositor starts, and writes the answer in the session's runtime directory. It is a process apart because a driver can crash the program that loads it. It opens a render node alone, as a game unit does, that of the GPU `hearth-emu` draws with. The compositor names that GPU to its clients, as the main device of `linux-dmabuf`, and keeps it until it starts again. The shell compares the answer with the manifests. Displays stay the compositor's to know, and the battery UPower's.
- **When the program fails**, nothing is refused: the engine's own status 4 remains the last word.
- **A system that this console cannot run is said before the player tries.** Import marks its games, not selected, and a game already in the library, brought by a drive or another console, says it on its page in place of Play. The words are those of the design documents, and speak of the game and the console only.
- **Windows games are refused only when nothing can draw them.** Proton draws Direct3D with Vulkan, and has another way for versions 8 to 11, WineD3D, with OpenGL. The first trial of M24 says whether that way is good enough to be the rule on a GPU too old for DXVK, or whether Hearth asks for Vulkan; the need in the manifest follows. The libraries a program names in its file hint at the version it uses, but many load it later, so that hint refuses nothing.

### The first start
- **It is worked out from what the driver reports**, by the program above: the number of compute units and their highest clock. Their product, with the operations a unit does per cycle, is the raw power of the GPU. No program is run to test the machine.
- **Hearth knows what a unit is for each driver, not for each chip.** Where its width changes within a driver, it is read too: `xe` reports it, and Mali's Vulkan driver gives the rates of a core (`VK_ARM_shader_core_properties`). A width that is not reported counts as missing. The kernel's drivers count different things: a compute unit for [`amdgpu`](https://github.com/torvalds/linux/blob/master/include/uapi/drm/amdgpu_drm.h), an execution unit for `i915` and `xe`, a shader core for `panfrost` and `panthor`. Each needs its own reading, which holds that one definition. All of them answer on a render node, except the clocks of Intel and Mali, which are in `/sys` (Mali's is unverified).
- **Each 3D system has one number: the power that a pixel of its picture needs.** The first start takes the richest level whose need leaves a wide margin, and never more than the display shows. The number is data of the engine manifest, to be set by measurements on a real GPU. Until then it is an estimate, with a wider margin. The same number for Windows games, for a display of 1920x1080, is set by the trial of M24 and stays unverified until a real GPU.
- **The margin covers what the drivers do not say.** The same raw power is not the same speed from one generation to the next: a card of 6.17 teraflops [is about as fast](https://www.engadget.com/nvidia-rtx-3090-3080-3070-cuda-core-int32-fp32-210059544.html) as a later one of 5.2. A handheld short of watts does not hold its highest clock. From two to three times a console's size takes 2.25 times the pixels, and from three to four 1.8 times, so an error of half costs one level, or two at the larger sizes, which the measurements below correct. That errors stay near that is unverified.
- **When something is missing, a game starts at its console's own size**, and a Windows game on the smaller of the real display and 1280x720. This is the case of Adreno GPUs, whose driver gives a model and a clock but no number of units, and of NVIDIA's with the open driver, for which no highest clock was found. The next level is tried by the rule below, so these machines are not held there.
- **The processor decides nothing at the start.** It can be what limits a game, as [Dolphin](https://dolphin-emu.org/docs/faq/) and [PCSX2](https://pcsx2.net/docs/setup/requirements) say of theirs, but no level makes up for it.

### Emulated games
- **A manifest may list levels** for a system, from the lightest to the richest: core options that replace those of `exec`. A level changes the size at which the core draws, or another cost that only the picture shows. It never changes the speed, the timing or the content of a game: no skipped frame, no option that trades accuracy for speed.
- **The display sets the ceiling**: the smallest level that covers the drawn picture. A richer one would not show.
- **The engine measures the game as it is played**: the frames that were not ready when due, the CPU time of the core, and its GPU time. Pauses, loading a level for the first time and the first seconds are left out.
- **It goes down for late frames and up for spare time.** Late frames that last, over minutes of play and not one scene, take one level away when the GPU is what is late. A GPU time that would still fit at the next level, by the number of pixels, gives one more. A GPU that is not pressed lowers its clocks and looks slower than it is, so the way up errs on the low side.
- **A level never tried is tried once** after a few games played without late frames, even when the timings say that it would not fit, since the clocks can mislead them.
- **A level that failed is tried again, less and less often**: after a few games played without late frames, then twice as many each time it fails, up to a limit. A hot day or a low battery therefore does not lower a game for good, and a game does not go back and forth between two levels.
- **Without GPU timings** ([0024](0024-original-screen.md) says when they cannot be trusted), late frames lower the level when the CPU time of the core fits its frame, and nothing raises it but the trials above: this is how a machine that reports too little goes up.
- **What Hearth does itself does not count**: frames late during an import or an update are left out.
- **A change waits until the picture is not seen**: the next start or, to go down and if the core allows it, the return from home or quick access. A level never goes up while a game is open, since the host's framebuffer has the size declared at its start ([0040](0040-cores-that-draw-with-the-gpu.md)). A look that changes in the middle of play is a seam ([0024](0024-original-screen.md)).
- **A game that is badly late is the exception.** When it falls far behind for a few seconds and the GPU is what is late, it goes down at once if the core can: a picture that softens once is a smaller seam than a slow game and broken sound. It never goes up this way.
- **Once games of a system were played**, what they sustained corrects the first start of the next ones.
- **The result is kept in the engine's cache**, per game, under a key made of the GPU, its driver, the size of the drawn picture and the version of the engine. Losing it only measures again.

### Windows games
- **A game sees the real machine**: GPU, memory, processor. Its own detection then works as on a computer, and Hearth changes none of its settings.
- **Hearth chooses the display it is shown.** The current size of that display is at first the smallest of the real one, 1920x1080 and what the reported power allows, then what this console sustained. Valve shows its Steam Machine's games [1080p by default](https://gamersnexus.net/pre-built-pc/valve-steam-machine-review-gpu-cpu-benchmarks-steamos-test-thermals-noise-and-price) so that they run well from the start, and is criticised for a limit the player has to find. The larger sizes stay in the list, so a player can choose one in the game, and the compositor scales the picture to the real display.
- **The offer is for that game alone.** The shell gives it to the compositor when it starts the game, and the compositor shows this client an output of that size, in `wl_output`, `xdg-output` and the size it configures. Every other client, `hearth-emu` included, keeps seeing the real one.
- **The larger sizes are modes that are not current**, which Wayland calls deprecated and Wine's driver still reads. If the trial shows that games do not get them, only the offered size is shown.
- **The shell decides and the library keeps the result**, per game, beside its play time. The shell gets both measurements: the rate of the game's new frames from the compositor, through `hearth_shell_v1`, and the GPU time of the game's processes from `hearth-pc`, the only one that sees them, through `org.hearth.Game1`. `hearth-pc` reads it from the [usage counters](https://docs.kernel.org/gpu/drm-usage-stats.html) of the kernel's drivers. A rate alone cannot tell a slow machine from a game that limits itself, so it is never used alone.
- **The size follows the rules of a level**, from one start to the next. It goes down when the game gives under 30 new frames a second with a GPU that is always busy, and up when the GPU's time would still fit at the next size, by the number of pixels. A size never tried, or that failed, gets the same trials, after a few games played at 30 new frames a second or more.
- **Without these counters, two sizes are compared.** Under 30 frames a second, the smaller size is tried and kept only if the game is faster with it. The next larger one is tried as above and kept if the game still gives 60, or as many as before. This is the case of the open driver for NVIDIA (unverified).
- **The size is offered, not imposed.** A game that saved its own resolution keeps it.
- **A build of DXVK for older GPUs**, dxvk-sarek, is in CachyOS's Proton, for Vulkan 1.1 and 1.2, and [0037](0037-the-engine-for-windows-games.md) leaves it out of the image. The same trial compares it with WineD3D. Whichever is kept is chosen by what the driver offers, never by game.

### A game the machine cannot keep up with
When no setting helps, the page of the game says that it runs slower than it should on this console. It never says so before the game was played, and Play stays.

- **An emulated game** is slow when it misses its own frame rate at the lightest level, or when the CPU is what is late.
- **A Windows game** has no rate it should reach. It is slow under 30 new frames a second at the smallest size offered, with a GPU that is always busy. Nothing is said of one that kept a size of its own, or that waits for the CPU, since Hearth cannot tell why.
- **It takes several games played, and one good one removes it.** The engine tells the shell through a property of `org.hearth.Game1` while the game runs, and the library keeps it, so that it survives the end of the game and the loss of the cache.

### Proof without a machine
- Level 1: the choices are functions of a report and of measurements. They are tested on reports written from the public specifications of real GPUs, one for each driver and one with something missing, and on series of frame times: a steady game, a heavy scene, a throttled GPU, a game that limits itself.
- Level 2: with the software renderer, a test game far too heavy goes down, and one remembered as far too light goes up. Only the direction is checked, and the way up is not measured, because the speed of the machine that runs the test varies.
- Level 3: the exit criterion of M24.
- No VM has the counters of a GPU, so for Windows games it proves the size offered and not its adjustment.
- The thresholds, the counters of real drivers and the behaviour of real games stay [unproven](../../ARCHITECTURE.md#unproven-until-real-hardware) until a real or rented GPU.

## Alternatives rejected
- **Programs that test the machine during the first boot.** The better first start, since they would run the emulators themselves, but one demanding program to write and keep for each 3D system, for a mere starting point. The project owner refused them as crude.
- **Nothing before the first game**, the measurements alone: the project owner refused a bad first start.
- **A table of machines, of GPUs or of games**: what most others do, and a machine it does not know is badly served. The [open data on GPUs](https://github.com/DarkStark9000/gpu-specs) is incomplete or of unclear origin, and ages on a console without a network. Refused too by [0009](0009-inputplumber-and-standard-hardware-knowledge.md) and [0037](0037-the-engine-for-windows-games.md).
- **Estimates from other players.** Valve [tests one](https://www.tomshardware.com/video-games/pc-gaming/steam-starts-gathering-fps-data-with-latest-client-update-company-to-estimate-framerates-based-on-your-hardware-beta-feature-to-focus-on-steamos-devices). It needs a network, a service and data sent from consoles. What a store publishes about its games may be shown with M9.
- **Quality or performance as a setting.** The player would judge what the console can measure.
- **A resolution that changes all the time.** A visible seam, and cores may rebuild their targets for it.
- **Editing the settings files of Windows games**: a rule for each game.

## Consequences
- The engine manifest gains `[requires]` and levels, `org.hearth.Game1` and `hearth_shell_v1` the measurements and the offered size, the library what it keeps of them, and the import and the game page a state each.
- A first start is often plainer than it could be, and the next ones are finer. A game far heavier than most can still be late for a few seconds.
- A Windows game that saves the size of its first start keeps it, even when Hearth later offers a larger one. The player can still choose it in the game.
- A new kernel driver needs its reading before its GPUs start above the lightest level.
- M24 opens with a trial, on which the part for Windows games rests: WineD3D and dxvk-sarek on old GPUs, and whether Wine's Wayland driver, under Hearth's compositor, takes the offered size as the desktop's and still lets a game use a larger one.
- A machine with two GPUs needs a choice that this record does not make. A core draws on the host's GPU ([0043](0043-cores-that-draw-with-vulkan.md)).
- Limits on the frame rate and on power, to make less heat, belong to [#225](https://github.com/hearth-console/hearth/issues/225), which can use the same measurements.

## What would change it
Measurements on real GPUs that do not predict the next start of a game; Wine ignoring the size it is offered; a standard way for a game to say what it needs.

## Built
- **The first start of the PSP and the Nintendo 3DS.** `hearth-machine` reads the power of a GPU from `amdgpu`, `i915` and `xe`, and `hearth-emu` picks the level. The windows are created before the core loads, because a core takes its size as it loads its game and the picture's is known only from them.
- **The need of a pixel is an estimate** in both manifests: 130 thousand operations a second for the PSP, twice that for the Nintendo 3DS. A level must need at most a quarter of the GPU's power. A Steam Deck then starts a PSP game at three times the console's size on its panel, as the fixed option did, and at four on a television of 1920x1080. All of it is unverified on a real GPU.
- **The adjustment of emulated games from one start to the next.** `hearth-emu` judges stretches of 15 seconds: late when more than 5 % of the frames were not shown, and because of the GPU when the frames took it three quarters of their time, on average or for the slower quarter of them. The first ten seconds, two after a pause or a change of level, and what comes before two seconds without a frame are left out. Two minutes of late stretches, a quarter of the last ten, take one level away. Five minutes, nearly all with room for the next level in 60 % of a frame, give one more. The room is judged by the heavier frames, those that 95 % of the others stay under. All these numbers are chosen, not measured, and unverified on a real GPU.
- **A level goes down in play** when a game that would start lower comes back from a pause, and at once when the GPU makes it miss 40 % of its frames for three seconds, in which a frame takes it longer on average than the game gives it. A GPU without a timer never does it at once. PPSSPP and Azahar both take the change at their next picture.
- **The trials of a level** come after three starts of at least two minutes in time, where one stretch in nine may be late, then 6, 12, 24 and 48 after each failure. Three such starts at a level forget its failures. A level counts as failed from just before the core is given the GPU until a first stretch is measured or the game ends in order, so one that crashes the driver or the core is not tried again at once. Such a failure tells nothing of other games. One whose picture is larger than the GPU can draw is never tried.
- **A first start follows the last eight games of its system**, at the least level that they settled at: lower than the report says as soon as one of them went down, higher once three are known to do better.
- **The time the processor gives the core cannot be told apart on a core with threads of its own**, so where the GPU has no timer, what counts is the busiest thread of the process: over 90 % of the time, the processor is what is late.
- **Mali has no reading yet**: the width of its cores comes from its Vulkan driver, which `hearth-machine` will load once it answers `[requires]`. Until then its games start at the console's own size.
- **Not built yet**: leaving out what is late during an import or an update, `[requires]`, what the page of a game says of a slow one, and the part for Windows games.
- **Unverified on a real GPU**: that its timer counts a core's work alone. A driver may count the time it waits for the processor between two parts of a frame, and a game that the processor slows would then look slowed by the GPU.
