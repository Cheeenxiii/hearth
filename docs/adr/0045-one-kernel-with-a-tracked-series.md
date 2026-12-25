# 0045: One kernel for every machine, Arch's with a short tracked series of patches

Status: accepted (2026-12-23), amends [0001](0001-mkosi-on-pinned-arch.md), which ships Arch's kernel as it is, and [0008](0008-no-in-house-privileged-code.md); amended by [0050](0050-an-image-for-64-bit-arm.md) (the kernel of the ARM image, until the series exists) and [0069](0069-a-family-with-a-kernel-of-its-own.md) (machines that need another kernel)

## Context
A machine must run as well under Hearth as under its maker's system. On the Steam Deck, SteamOS is still ahead, partly because of its kernel. Valve's 7.3.9-valve2 adds 642 commits to the 7.3.9 that Arch's is based on. Sorted by title and by the files they touch, so approximately:

| What for | Commits |
|---|---|
| Other machines, and graphics other than the Deck's | 340 |
| Build and test tooling | 65 |
| Graphics memory and speed, for heavy PC games | 45 |
| External screens | 35 |
| Sleep, hibernation, power | 30 |
| Colours of the screen | 30 |
| Wi-Fi and Bluetooth | 30 |
| Graphics hangs and recovery | 25 |
| Fan, charge limit, speakers, built-in panel | 20 |
| The rest | 20 |

About twenty of them touch something a player would notice on a Deck. They are of three kinds:

- **A driver the kernel lacks**, for the embedded controller of the console: fan and charge limit.
- **Fixes in drivers that other machines share**: Wi-Fi, Bluetooth, graphics, sound.
- **Workarounds**: a fixed delay of two seconds before a docked screen starts, a second detection of the screen after sleep whose author does not know why it works, a clock switched off and on against a hiss.

One fault shows that waiting for upstream is not enough: on the Deck LCD, a 5 GHz connection can stop carrying data and not recover ([#224](https://github.com/hearth-console/hearth/issues/224)). A first, partial fix was posted in October 2026. It is not in 7.3.9.

## Decision
**Hearth builds one kernel, for every machine: the package of Arch's snapshot, its configuration, and a short series of patches kept in this repository.**

- **The base stays Arch's**: its recipe of the `linux` package at the version of the snapshot, unchanged but for the series and the options a new driver needs.
- **A patch enters one at a time**, with the fault or missing function a player notices, an open issue, its origin, the licence of its files, and its submission upstream, made before or with it.
- **It fixes a cause that is understood.** A longer delay, a feature switched off or a register forced "because it helps" does not enter. It becomes an issue, to find the cause with the driver's developers. A limit on a wait that could last for ever is a fix, if what follows the limit is handled. So is recovery from a fault in firmware or hardware that we cannot change, if the sign it goes by is explained.
- **It is right for every machine that has the chip.** What only one machine needs is a driver that loads where the firmware declares the device, or an entry in a table of quirks that the driver has upstream.
- **System settings come first** where they do the same. systemd's `SuspendState=mem` avoids the fallback to `s2idle`, from which a Deck LCD never wakes according to Valve's commit `3b7595a52526`, without a patch.
- **At each kernel version every patch is read again**, even one that still applies, and leaves once the snapshot's kernel has it.
- **A security update waits at most one day for a patch.** The build stops on one that no longer applies. If it is not adapted within a day of the new snapshot, the change that updates the kernel takes it out, reopens its issue, and the release notes say what the player loses.
- **At most 20 patches.** Beyond, this record is made again.

**The first series has eight patches**: fan and charge limit (3), Wi-Fi of the Deck LCD (2) and OLED (2), and [Realtek's own recovery](https://patch.msgid.link/20261204072858.56688-2-pkshih@realtek.com) for the adapters of many laptops (1). The [issue of the kernel](https://github.com/hearth-console/hearth/issues/233) lists them, with the candidates and what each still lacks. Two need work of ours: the charge limit becomes the standard `charge_control_end_threshold`, and the check that completes the Wi-Fi fix, a debugging aid in Valve's kernel, is rewritten to be always on.

Memory of heavy games, variable refresh rate over HDMI and colour conversion in the display engine stay out. They are large series, only partly posted upstream, and arrive with a later kernel if they are merged.

## Ways compared

| | A. Arch's kernel, modules beside it | B. One kernel with a series | C. A second kernel for the Deck |
|---|---|---|---|
| Closes | The missing driver, cleanly. A fix in a shared driver only by shipping a second copy of it, up to all of `amdgpu`. Nothing in the built-in part | What the series holds | The same as B |
| Security updates | With the snapshot | With the snapshot, after our own build. The price is a patch dropped when it cannot follow | As B, for two kernels |
| Verified image | dm-verity covers the modules in `/usr` | The same. Hearth already signs the kernel image | A second kernel image to sign |
| Rollback | The other slot | The other slot, which holds the previous kernel | The same |
| Choice of the kernel | None to make | None to make | By the installer: no way for systemd-boot to choose by machine was found (unverified) |
| Tests in the cloud | Every scenario runs on the kernel that ships | The same. No scenario exercises the radios or the dock, in any of the three | All twice, or one kernel ships untested |
| Other machines | Untouched | They get the fixes of shared drivers, and the mistakes | Untouched, but builds and updates are larger |
| Work | Low, then high as copied drivers add up | A build of one to two hours on four cores at each new kernel (estimate), and patches to follow | Twice B's |

A is right for a lone driver. For fixes, it is a patched kernel that does not say so. C protects the others from our patches, but the image is no longer one, and what serves only the Deck is already a driver that others never load. The Wi-Fi fault of laptops ([#232](https://github.com/hearth-console/hearth/issues/232)) shows that the need is not the Deck's alone.

## Tried
On 2026-12-23, 18 commits of Valve's tree, six of the first series among them, were applied to 7.3.9 without a conflict. Realtek's patch applies too. With Arch's configuration, but Ubuntu's compiler and no debug information, the drivers they change compile; `amdgpu`, the largest, takes under four minutes on four cores. The whole kernel was not built to the end, so its time is an estimate. The two patches to rework were not written, and nothing was run on a machine.

## Consequences
- **The code comes in "Developer mode and polish".** Until then Hearth ships Arch's kernel.
- **0008 is amended**: it rules out code of Hearth's that runs as root, and a patch written here runs in the kernel. Such code is allowed only as a patch of this series, submitted upstream, where the driver's developers review it.
- **0001 is amended**: the kernel is Arch's with this series. Its threshold of about ten recipes and patches, past which NixOS would be the better base, is replaced: the repository already holds ten recipes and 38 patches, and the base has held. The signal is now the work they cost: patches or recipes that break at two of the last six snapshots.
- **The kernel is built in a job of its own**, only when its recipe, its series or the version changes. The result is kept for later builds, on a pull request too, so that a push that changes something else does not build it again.
- **Module signatures stay as in Arch's configuration**: made, not enforced. dm-verity is what protects the modules. The key made for each build is thrown away with it.
- **Out-of-tree modules**, such as NVIDIA's if that driver is chosen, are built against this kernel instead of taken from Arch.
- **The sources and the series are published** with each release, as the GPL asks.
- **The fan needs more than its driver**: a service has to drive it as root, and which one is not decided (#225).
- **The kernel does not close everything**: the firmware of the OLED's audio processor (#221), the tools for the firmware of the controller and the dock (#226), and the correction of each OLED panel (#231) depend on others.

## What would change it
- Two of the last six kernel versions on which a patch had to be dropped: back to the missing driver alone, as in A.
- An empty series: Arch's own package returns.
