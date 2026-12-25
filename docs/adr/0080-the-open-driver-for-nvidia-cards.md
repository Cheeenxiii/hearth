# 0080: NVIDIA's cards are drawn by the open driver, from Turing on

Status: accepted (2026-12-25). Opens the milestone "NVIDIA graphics". Amends [0014](0014-no-splash-before-the-compositor.md), whose GPU drivers all load in the initrd, and [0048](0048-what-a-machine-can-run.md), which found no power for these cards. No NVIDIA card has run Hearth: everything about one is unverified.

## Context
Two drivers exist, each a pair of a kernel part and a part for games. Read on 2026-12-25:

| | Open | NVIDIA's |
|---|---|---|
| Kernel | `nouveau`, in the kernel that Hearth ships | Modules of its own, open source, for Turing and later; built again for each kernel |
| Games | NVK for Vulkan and Zink over it for OpenGL, in Mesa 26.3 | Closed libraries |
| Cards | [Kepler (2012) and later](https://docs.mesa3d.org/drivers/nvk.html). The firmware raises the clock from Turing on (GeForce GTX 16 and RTX 20, 2018) | Turing and later. Older ones need the 580 series, [the last for them](https://forums.developer.nvidia.com/t/unix-graphics-feature-deprecation-schedule/60588) |
| Speed | [From 40 to 72 %](https://www.phoronix.com/review/linux-70-nouveau/2) of NVIDIA's in early 2026, on a GeForce RTX 5080. In December, [about 90 % in one game](https://hwbusters.com/news/steamos-on-nvidia-hits-160-fps-with-built-in-drivers-but-installing-it-took-a-second-pc/) on an RTX 4060, by a player who puts it at 70 to 90 % in general | The reference |
| Sleep, of the machine and of an idle card | ["Notoriously flakey"](https://lkml.iu.edu/2607.3/06008.html) by its developers in July, with fixes that work "the vast majority of the time"; the player above still reports it in December | [Failures reported](https://forums.developer.nvidia.com/t/suspend-resume-freeze-gsp-panic-xid-120-with-rtx-a5000-mobile-ampere-on-nvidia-open-dkms-590-48-01-595/371746) too |
| Size in the image | 69 MiB, nearly all of it firmware | About 400 MiB, or 316 without what games never load (both measured by compressing the packages with zstd) |
| Licence | MIT and GPL. The firmware may be passed on unmodified, with its text, for an open source system | [The same terms](https://www.nvidia.com/en-us/drivers/nvidia-license/linux/) for the whole driver, and no GeForce in a data centre |

- **Valve takes the open one.** The previews of SteamOS 3.10 run games on a GeForce with `nouveau` and NVK, without official support yet.
- **`nova`**, the driver that is to replace `nouveau` from Turing on, says of itself in the kernel 7.3 that it "may not be functional". Arch does not build it.
- **Room.** `/usr` takes 2.1 GiB of a slot of 8, so both fit there. The files of a release are the limit: GitHub refuses one of 2 GiB, and the installation medium had about 1.86 GB in the rehearsal of 2026-12-24. The open driver fits; NVIDIA's does not, even without what games never load.
- **Without firmware and NVK**, as until now, a card since Turing is not accelerated: Mesa draws OpenGL on these with Zink, which needs NVK.

## Decision
- **The image has the open driver**: the firmware of `linux-firmware-nvidia` and NVK. One stack, Mesa, draws on every GPU, so the paths that the virtual machines exercise in the compositor and the engines are those that these cards take.
- **Hearth supports cards from Turing on.** Earlier ones start with the same driver, but keep the low clock of their start: they show the interface, and games as they can. Nothing refuses them, and nothing is promised.
- **The driver is not in the initrd.** Its firmware would add about 65 MiB to the kernel image, which every machine reads at every start. It loads from `/usr`, and the firmware's picture stays until then.
- **The session waits for the driver of the card that shows the firmware's picture**, and takes for it neither the framebuffer of the firmware nor another card, as that of the processor. That framebuffer is a device with a connector, which disappears when the real driver loads. A compositor that had opened it was left without a display: this is reproduced in a VM. It concerns the GPUs of Intel driven by `xe` too, whose driver is not in the initrd either (unverified on one). The driver removes the framebuffer a moment before its card is ready, and another card that is ready just then ends the wait too early. A PC whose card has no driver, or one that fails, starts after the 20 seconds that the session gives the card, on the firmware's framebuffer if it is still there.
- **The compositor ends when it shows nothing and another GPU is the one to open**, so that a driver that comes after the wait still gets the displays. With a processor that has a GPU, this can take two of the three starts that systemd allows in 150 seconds. No scenario covers this; it was seen in a VM. systemd starts it again, and the shell and `hearth-machine` with it: programs that already run would keep drawing with the GPU that went.
- **The first start of a game** is worked out as for other GPUs ([0048](0048-what-a-machine-can-run.md)). `nouveau` gives the number of units, and the generation, which gives their width. It gives no clock, so Hearth takes 900 MHz, less than the highest clock of the slowest GeForce [listed since Turing](https://en.wikipedia.org/wiki/List_of_Nvidia_graphics_processing_units), 930 MHz. A GeForce RTX 4060 counts for a third of its power, which costs a level or two at the first start, corrected in play. Too low is a plainer picture; too high would be a slow game. Cards before Turing have no power, and start at the smallest size.
- **A fault of the driver is fixed in the driver**, by the series of patches of [0045](0045-one-kernel-with-a-tracked-series.md) for the kernel, and upstream. No variable or option works around one.

## Alternatives rejected
- **NVIDIA's driver.** It plays faster today, and is the first thing to come back to (below). It would bring a second stack beside Mesa, which no virtual machine can run and whose source nobody here can read or repair, modules to build in step with each kernel, and release files over GitHub's limit.
- **Both, chosen at the start.** All the costs of NVIDIA's, and twice the combinations to test, on cards that nobody here has.
- **NVIDIA's driver fetched from the network when a card is found.** Hearth works offline, and `/usr` is verified.
- **An image apart for these cards**, as other systems have. The player would have to know which one to take, and changing the card would mean installing again.

## Consequences
- Every image and update grows by about 70 MB, on machines without such a card too.
- The firmware for an older interface of the driver, 535, is left out: the kernel takes 570 where both exist.
- On a laptop with two GPUs, Windows games now take the NVIDIA card, since DXVK prefers a card of its own. The pictures then cross from one GPU to the other, which is unverified. The size of the game is still worked out from the other GPU.
- One GPU has displays: of a card and the processor's GPU, the one that the firmware started with, or the processor's if it has a display and the card's driver comes after the wait. A display plugged into the other stays dark. Lighting those of every GPU is the next part of the milestone.
- A driver that removes the firmware's framebuffer and then fails to start its card leaves the display on that card dark.
- `nouveau` does not count the work of a game, so a Windows game is measured without counters, as [0048](0048-what-a-machine-can-run.md) says.
- A VM scenario starts the image on a card whose driver is not in the initrd and loads late.
- The slots keep their size.

## Unproven
All of it needs a card: that the driver starts one and lights its displays, the speed and the clock, sleep and wake, the sleep of a card that a laptop leaves idle, 4K at 120 Hz and variable refresh rate, two GPUs, the time that the firmware takes to start against the 20 seconds of the session. A rented machine can show the speed and the clock, without a display or sleep. Whether to rent one is the project owner's decision.

## What would change it
- On a real card, a console that does not wake reliably, or common games at less than two thirds of the speed of NVIDIA's driver, with no fix in sight: NVIDIA's own driver is then studied again, starting with where its files are published.
- `nova` ready in a kernel of the snapshot: it takes the place of `nouveau`, under the same Mesa.
