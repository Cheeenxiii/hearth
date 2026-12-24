# 0040: Cores that draw with the GPU get an OpenGL ES context of their own

Status: accepted (2026-12-22), amended by [0043](0043-cores-that-draw-with-vulkan.md): cores may draw with Vulkan too

## Context
The cores of the first systems draw with the CPU and hand the host a picture in memory. From the PSP and the Nintendo 3DS on, a system's own GPU is too much for that: the software renderers of PPSSPP and Azahar are the references their authors check against, not ones to play with (speed on real games unverified). libretro lets such a core ask for a rendering context (`SET_HW_RENDER`): the host creates the context and a framebuffer, and the core draws each frame into it.

`hearth-emu` draws with OpenGL ES 3 through EGL. The picture has to get from the core's context to the host's without passing through memory. EGL shares textures between two contexts only when both belong to the same client API: `eglCreateContext` with a `share_context` of another one is the error `EGL_BAD_CONTEXT` (EGL 1.5, 3.7.1), and OpenGL and OpenGL ES are two. Mesa accepts the pair all the same.

## Decision
- **OpenGL ES only.** The host accepts a request for OpenGL ES 3.x and refuses any other, so a core is built for OpenGL ES when it can be: PPSSPP with `USING_GLES2` and a patch, because it then asks for OpenGL ES 2 and a depth buffer, Azahar with `USING_GLES`, which asks for 3.2. A core that asks for a depth or stencil buffer in the host's framebuffer is refused until one that Hearth ships needs it.
- **One context per core, shared with the host's.** It uses the host's display and configuration, and no surface (`EGL_KHR_surfaceless_context`). Neither side sees the other's state; textures, and the fences below, are all they share. The host's context stays current except while the core runs a frame or is told of its context.
- **One framebuffer.** It has one colour texture of the largest size the core declares once its game is loaded, and does not grow: the host refuses a larger one declared later, and a larger frame is an error.
- **Fences both ways.** Leaving the core's context puts a fence after what the core drew, and the host's next commands wait for it on the GPU (`glWaitSync`); entering does the same for the host's last reads. The CPU never waits.
- **Each screen is copied out.** The host copies the region of each screen into a texture of its own, turned upright, and draws from that one: the core may draw into its framebuffer again at once, and the picture can be shown again while the game is paused.
- **Lifetime.** The context is created once the game is loaded and the host has a window, then the core's `context_reset` runs. From then on one owner holds the core and the windows, and drops the core first. `context_destroy` runs with the context current before the game is unloaded. The context is never lost in between: a failure of EGL, or a frame that does not fit, ends the game with status 4 and its save written.

## Alternatives rejected
- An OpenGL core context, which more cores support: sharing it with the host's works with Mesa today and is against the specification.
- Drawing the host with OpenGL as well: every surface of the console uses OpenGL ES, and nothing else would gain from it.
- Passing dma-bufs between the two contexts: specified across client APIs, but it brings formats, modifiers and explicit synchronisation to a single process that needs none of them.
- Letting the core draw in the host's context: each would have to restore the state the other expects, on every frame.
- Vulkan: a second graphics API for the host, while PPSSPP and Azahar support this one. The consoles of "More consoles" that need it bring it, with a record of their own.

## Consequences
- A core that supports only desktop OpenGL cannot enter without a build for OpenGL ES.
- The host's context needs no window, so a test can run such a core in its own process, as those of the controls do with the others ([0022](0022-libretro-cores.md), "Acceptance").
- The GPU must support the version the core asks for; Azahar's 3.2 is available on the Steam Deck's (unverified on the device).
- An upscaled resolution needs its option set before the core declares its largest size.

## What would change it
A core Hearth wants that has no OpenGL ES renderer, or an EGL extension that shares textures between client APIs.
