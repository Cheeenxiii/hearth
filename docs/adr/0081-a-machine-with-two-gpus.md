# 0081: On a machine with two GPUs, each game takes the one that suits it

Status: accepted (2026-12-24). Amends [0048](0048-what-a-machine-can-run.md), which left the choice open and has the compositor name one GPU for as long as it runs, and [0043](0043-cores-that-draw-with-vulkan.md): the host's GPU is no longer always the compositor's. Nothing of it is built yet.

## Context
Many laptops have a GPU in the processor and a faster card beside it, and so do many computers under a television. Hearth takes them as they come: it may name no machine, and the player should neither know nor choose.

Today, by the code:

- The compositor opens one GPU, the one the firmware started the screen with if it has connectors, else the first that has some, and lights only its displays. A television plugged into a connector of the other GPU stays dark, as the HDMI connector of some laptops would.
- The shell and `hearth-emu` draw on the GPU that the compositor names to its clients, so an emulated game never uses the faster card of a laptop.
- A Windows game takes a card of its own when there is one, whatever the console does: DXVK [sorts discrete GPUs first](https://github.com/doitsujin/dxvk/blob/master/src/dxvk/dxvk_instance.cpp). Its first size is worked out from the power of the compositor's GPU, which on a laptop is the other one, then corrected by what is measured.

What a second GPU costs:

- **Moving a picture.** One of 3840x2160 has 33 MB, so 60 a second are 2 GB/s, and 0.5 GB/s at 1920x1080. A card on four lanes of PCI Express 3.0 has 3.9 GB/s each way, one on eight lanes of 4.0 has 15.8. A 4K picture thus takes about 8 ms on the first and 2 ms on the second, often on a queue of the card made for copies. It delays the picture, and does not halve the frame rate. These are the figures of the bus, not measurements.
- **Waking the card.** The kernel [suspends a device](https://docs.kernel.org/power/runtime_pm.html) that its driver finds idle, and resumes it at its next use. How long that takes, and what the card draws during a light game, depends on the machine and is unverified. The power is wasted for a game that the other GPU already draws at its best.

## Decision
### Displays
- **The compositor lights the displays of every GPU** whose driver draws. Which one a player plugged the television into does not matter. The others are left alone, displays included: a card without a working driver must not take the screen from the GPU that has one.
- **Each display is drawn by the GPU it is plugged into**, so that a game drawn by the card of the television never leaves it. Smithay's [`MultiRenderer`](https://smithay.github.io/smithay/smithay/backend/renderer/multigpu/index.html) copies the buffers that come from another GPU. Where the two drivers share no format, it falls back to a copy by the processor and only traces it: the compositor logs it as a warning, once, and shows the picture all the same, since the alternative is a dark display. This is the one exception to the rule against such copies, and how often it happens is unverified.
- **Clients are told of the GPU that drives the main display**, as the one to draw with unless told otherwise. The shell draws there. After a change of main display, the clients that start later are told of the new one. Those that run keep theirs, and their picture may cross twice until they start again: a game played on the panel by the card, then moved to a television on the card, does.
- **A GPU can come and go**, in a case plugged into a laptop. `hearth-machine` makes its report again when one does. A game drawn by a GPU that goes ends as one whose driver is lost ([0040](0040-cores-that-draw-with-the-gpu.md)). The displays of the other GPU stay lit, and the main display is chosen among them.

### Games
- **A Windows game takes the card**, the most powerful if there are several, because DXVK does, and a game sees the real machine. `hearth-pc` works its size out from that GPU, and reads the counters of that one.
- **An emulated game takes the GPU of the main display when that is enough, and the card otherwise.** It is enough when its known power allows the richest level that the display can show, and as long as the game did not have to go down a level there, nor was found slow. A game for the Game Boy then never wakes the card, and one for the Nintendo 3DS does only where it gains from it. An engine without levels stays on the GPU of the display.
- **A GPU is a candidate only if its driver offers what the engine needs**, by the report. One whose power is unknown is never preferred to one whose power is known, because its games would start at the smallest size again.
- **What is remembered is kept for each GPU**, as today: a game that changes GPU starts from what the drivers say of the new one, unless it was played there before.
- **Battery or mains makes no difference.** The size of a game would jump with the charger, and nothing says how much a card saves by staying off while a game that needs it runs.
- **Mesa carries the choice for an emulated game**, through [`DRI_PRIME`](https://docs.mesa3d.org/envvars.html) with the address of the card on its bus, for OpenGL ES and for Vulkan. The unit of the game sets it. Mesa then hands the compositor pictures that the other GPU can read.
- **`hearth-machine` reports every GPU**: its address, its name, its power, whether it is a card of its own, and what its driver offers.
- **No setting.** The measurements correct a wrong choice at the next start.

### NVIDIA
The image has the kernel's open driver, `nouveau`, and Mesa's for OpenGL, but neither the firmware nor the Vulkan driver of these cards. What happens today on a computer whose screen is started by such a card is unverified. By the rules above it lights nothing unless its driver draws, and no Windows game takes it without Vulkan. The milestone ["NVIDIA graphics"](../../ARCHITECTURE.md#milestones) decides which driver comes. The open one reports no power. NVIDIA's own has [variables of its own](https://download.nvidia.com/XFree86/Linux-x86_64/580.119.02/README/primerenderoffload.html) in place of `DRI_PRIME`: if it is chosen, its ADR says how the unit of the game sets them.

## Proof without a machine
- Level 1: the choice is a function of the report and of the display, tested on reports of two GPUs: a laptop, a computer whose card has the television, a card weaker than the processor's GPU, one without a power, a game that was slow on the first GPU.
- Level 3: a VM with two display devices lights a display on each, and shows the same game after the television moves from one to the other. Both draw with the software renderer, so it shows the displays and not the choice for a game.
- The sharing of a picture between two real drivers, its cost, the sleep of a card that the compositor has open, and whether a sleeping card reports a display plugged into it, stay unverified until a rented or a real machine has two GPUs.

## Alternatives rejected
- **Everything on the card.** The simplest rule, but the interface and the lightest game would keep it awake, and a laptop warm.
- **Everything on the GPU of the display.** What an emulated game has today: a laptop would play worse than the machine allows, with nothing to tell the player why.
- **A setting, or a question at the first start.** The player cannot judge it, and [0048](0048-what-a-machine-can-run.md) refuses settings the console can work out.
- **`switcheroo-control`**, the service that desktops use to list GPUs. It says which GPU is the default and which variables select another, and nothing of their power or displays. `hearth-machine` already asks the drivers.
- **Moving a running game to another GPU.** Neither Vulkan nor OpenGL ES can.
- **Telling Windows games which GPU to take.** `DRI_PRIME` can order the GPUs for Vulkan, but DXVK sorts them again, and hiding the others would no longer show the game the real machine.

## Consequences
- Until it is built, a machine with two GPUs works as described under Context. Only the displays of one GPU light up, so a player whose television stays dark has to use another connector.
- The work belongs to the milestone "NVIDIA graphics", which brings the card that most of these laptops have. It has two parts that do not need each other: the displays of every GPU, in the compositor, and the choice for games, in `hearth-machine`, the shell and the engines.
- An engine says when a game went down a level, which the shell does not learn today.
- The format of the machine's report changes, with one entry for each GPU.
