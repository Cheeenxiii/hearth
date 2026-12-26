# 0043: Cores may draw with Vulkan, and the host copies their picture into its own texture

Status: accepted (2026-12-23), amends [0040](0040-cores-that-draw-with-the-gpu.md). Amended by [0081](0081-a-machine-with-two-gpus.md): on a machine with two GPUs, the host's is the one chosen for the game.

## Context
[0040](0040-cores-that-draw-with-the-gpu.md) gives a core that draws with the GPU a context of OpenGL ES, and left Vulkan to the consoles that need it (More consoles). The sources of the cores, read on 2026-12-23, show that OpenGL ES costs something before that:

- **Logic operations.** The PSP, the Nintendo 3DS and the GameCube can combine a pixel with the one below it by a bitwise operation. OpenGL ES has no such operation. PPSSPP approximates it, and with more operations where the driver has `GL_EXT_shader_framebuffer_fetch`, which Mesa's driver for AMD does not list. Azahar draws five of the sixteen and reports the others as not implemented. Dolphin switches its support off. With Vulkan all three use the GPU's own operation, where the device has the `logicOp` feature. Which games show the difference is unverified.
- **Cores without a renderer for OpenGL ES.** ParaLLEl-RDP (Nintendo 64) draws with Vulkan only. Cemu (Wii U) has Vulkan and OpenGL 4.5, and its libretro port says that the latter shows a black picture on Wayland.
- **Every core planned has one for Vulkan**: PPSSPP, Azahar, Dolphin, ParaLLEl-RDP, Cemu, Flycast and LRPS2.

No reliable measurement of the speed of either was found for Mesa on AMD or Intel, so speed is no reason for this record.

The host, the compositor and the shell draw with OpenGL ES or OpenGL, and gain nothing from a change: Smithay offers its compositors a renderer for OpenGL ES and none for Vulkan that was found, and the shell's prototype was no faster with Vulkan, on a software driver ([0010](0010-ui-toolkit-by-prototype.md)).

## Decision
- **The core draws with Vulkan, the host with OpenGL ES.** The host accepts a request for a Vulkan context beside those of 0040. What it does with a picture once it has it (screens, scaling, [original screen](0024-original-screen.md)) does not change.
- **One device, the host's GPU.** The host creates an instance of Vulkan 1.1 or of the version the core names if it is higher, and picks the physical device whose device and driver UUIDs are those of its OpenGL ES context (`GL_EXT_memory_object`), without which the two may not share memory. It checks that this device has the extensions the sharing needs, then the core creates the logical device through version 1 of libretro's negotiation interface, which the cores above implement. The host creates it for a core that does not negotiate or that declines, as libretro specifies. No matching device, a missing extension, or a core that chose another GPU ends the game with status 4, as a failure of EGL does.
- **The host copies the picture on the GPU.** A core hands over an image it allocated itself, which cannot be shared after the fact. The host blits it, which converts its format (PPSSPP's is `B8G8R8A8`), into an `R8G8B8A8` image of its own, as large as the largest size the core declares, whose memory it exported (`VK_KHR_external_memory_fd`) and imported as a texture (`GL_EXT_memory_object_fd`). That texture then takes the place of the core's framebuffer of 0040, with the same copy of each screen after it. Its first row is the top one: the core's `bottom_left_origin` speaks of OpenGL, and is ignored. No picture passes through the CPU.
- **The core's side of the frame** is that of `libretro_vulkan.h`: the host leaves the core's image in the layout it came in, waits for the semaphores given with it, submits the command buffers given instead of a submission, and signals the semaphore asked for. A frame without a new image shows the last picture again and copies nothing.
- **Semaphores between the two APIs.** The copy signals a semaphore the host's context waits for, and the host's reads signal one the next copy waits for, except the first (`VK_KHR_external_semaphore_fd`, `GL_EXT_semaphore_fd`), so handing over a picture never blocks the CPU. Mesa has them for AMD and Intel. Its software drivers, on which the assembled product is judged in the cloud, do not have both: there the host waits on the CPU for a fence of the same work.
- **Two frames in flight.** `get_sync_index` alternates between two values, and `wait_sync_index` blocks the CPU until the copy of the frame that last had the current one has ended, which keeps the core at most one frame ahead of the GPU. A picture is shown at the refresh that emulated it, as with OpenGL ES.
- **The queue is shared under a lock**, because a core may submit work from threads of its own (`lock_queue`).
- **One renderer per console, fixed by its engine manifest.** The player is offered no choice. The Nintendo 3DS and the PSP move to Vulkan if, with it, they pass the acceptance test of [0022](0022-libretro-cores.md) and a test game that uses logic operations is drawn as the console does. The context of OpenGL ES is removed once no core shipped uses it.
- **Lifetime** is that of 0040: the context is created once the game is loaded, and the core goes before it. A lost device that the host sees ends the game with status 4 and its save written. One that the core sees first may crash it (Azahar stops the process), which is a crash like any other: the last committed save remains.

## Tried
A small program had Vulkan clear an exported image of 640x480 to a new colour 20 times and OpenGL ES read it back each time, with Mesa 25.2.8 on Ubuntu 24.04. The UUIDs matched, the import succeeded and the pixel read in the middle had the colour of its frame each time, with llvmpipe and with Zink, both beside Mesa's software Vulkan driver. Neither had the semaphores, so the wait was the CPU's. The path with semaphores, and any real GPU, are unverified.

## Alternatives rejected
- **The host draws with Vulkan too.** One API in the process and no copy between two, but the renderer, its shaders and those of the original screen would be written again for no visible gain, and cores for OpenGL ES would need the same sharing in the other direction.
- **The core's image goes to the compositor as it is.** It would lose the host's scaling, its screens and the original screen.
- **Sharing by dma-buf** (`VK_EXT_image_drm_format_modifier`, imported through EGL): made for two processes or two GPUs. It brings formats and modifiers to negotiate; both contexts here are of one Mesa build and one GPU.
- **An OpenGL context for Cemu and the others.** 0040 rejects sharing one with the host's, and it leaves the Nintendo 64 out.
- **Vulkan before the beta.** The PSP and the Nintendo 3DS would lose their approximations sooner, but the beta does not need it, and it would delay the milestones that lead there. Until then they draw with OpenGL ES.
- **Both renderers offered, or one chosen per game.** Twice the tests, and a setting the player cannot judge.

## Consequences
- The work opens "More consoles", after the beta: the host's side with a test core that draws with Vulkan, then the Nintendo 3DS and the PSP, then the new consoles. No code comes before.
- The image needs the Vulkan loader and the drivers for AMD and Intel, which Windows games bring ([0032](0032-windows-games-through-proton.md)). CI needs Mesa's software Vulkan driver.
- `hearth-emu` gains `ash`, the Rust bindings of Vulkan, and loads the loader at run time, for a core that asks for it only. A core that links against the loader is refused by `cargo xtask cores`, as today: libretro gives it the functions.
- The semaphores need a test in the cloud before a console moves to Vulkan. Zink over Mesa's software Vulkan driver has both from Mesa 25.3 on, by Mesa's own table (unverified by a run); CI's Ubuntu has 25.2. If no driver in the cloud can run them, the wait on the CPU becomes the only path, rather than one that ships untested.
- A core's shader and pipeline caches go to the cache directory of the unit, not among the saves.
- A GPU without a Vulkan driver cannot play the consoles that move to it.

## What would change it
A driver on supported hardware on which the two APIs cannot share memory, or a host that has to draw with Vulkan for a reason of its own.
