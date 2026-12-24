# 0060: A release is built and tested under its number, then signed outside CI

Status: accepted (2026-12-24), extends [0028](0028-updates-and-installation-by-systemd.md) and [0049](0049-updates-over-the-network.md), amends [0033](0033-main-is-the-unstable-line.md)

## Context
Consoles look for updates in the latest release of the repository (record 0049), and nothing makes one. Two signatures are needed: that of `SHA256SUMS`, which consoles check, and that of the boot loader and the kernel image, which the firmware checks. Both keys are the project owner's (records 0027 and 0028).

The version is inside `/usr`, whose root hash the signed kernel image carries: giving a number to an image already built builds another one. Record 0033 wanted a release to be a tested snapshot, not built again, while every snapshot is 0.1.0. A release also has to serve both processors, and the kernel image did not name its own.

## Decision
**A release has its own run of every scenario.** The workflow `release`, started by hand on `main` with a version number, has `image` and `image-arm64` build that version, play their scenarios on it, and hand over its files. The update scenarios bring it to a console and two install it; those that neither update nor install run on the 0.1.0 image of the same commit, which differs by its number and the update key it holds. What passed is what is published: only signatures change afterwards.

**A version is three numbers,** `1.2.0`, above every published one; the workflow refuses any other. The tag is `v1.2.0`. 0.1.0 stays the version of whatever is not a release, below them all.

**Signing happens outside CI.** The workflow leaves its files in a draft release, which only the maintainers of the repository see. Whoever holds the keys downloads them, runs `cargo xtask release sign`, sends them back and publishes the draft ([releasing.md](../releasing.md)). The command builds nothing:

- It first checks that each kernel image names the root hash of the system beside it. It also checks that each system holds the public half of the update key: a release with another key would never accept an update again.
- It takes the test signature off the kernel images, and off the boot loader and the kernel image on the installation mediums, and puts that of the boot key in its place. It refuses a medium whose kernel image is not that of the update. `/usr` is not touched, nor is the test signature that mkosi puts on the bare kernel inside the kernel image: the outer signature covers it.
- It writes one `SHA256SUMS` for the files of both processors and signs it.

The files it was given stay as they are, so a run that stops is started again.

**The public update key is in the repository,** in `image/release-key/update.pgp`, and only a release holds it: every other image accepts the test key of its own build tree. Until that file exists the workflow only rehearses.

**One release for both processors.** Every file names its own, as systemd writes it (`x86-64`, `arm64`):

| File | Content |
|---|---|
| `hearth_<version>.<processor>.efi` | the kernel image |
| `hearth_<version>.usr-<processor>-verity.<uuid>.raw.zst` | the hash tree of the system |
| `hearth_<version>.usr-<processor>.<uuid>.raw.zst` | the system |
| `hearth-installer_<version>.<processor>.raw.zst` | the installation medium |
| `SHA256SUMS`, `SHA256SUMS.gpg` | the list of the others, and its signature |

A console takes those that match its processor (`%a` in the transfers). systemd-sysupdate decompresses the partitions as it writes them. A player can copy them all to one USB drive.

**A rehearsal is the default.** It makes two keys, builds a version that holds one of them, signs its files and installs them on a machine that trusts the other alone. Then the keys are gone and nothing is published. A PR that changes the workflow `release` or the command rehearses once, when it is ready.

## Alternatives rejected
- **The keys as secrets of CI,** behind an approval of the project owner: a release would take one click and no computer. But every action and every tool the workflow runs could then take them, and a stolen key cannot be replaced on a console that only trusts that key. Signing outside protects the keys, not the build: whoever can change `main`, the workflow or the draft can still have a bad system signed. Record 0052 decided the same for the apps. Moving `release sign` into such a job would need nothing else, if signing by hand proves too heavy.
- **Promoting a snapshot, as record 0033 planned:** each snapshot would need a number of its own, and the release would carry one like `0.1.417`, chosen by a counter. Test builds still need such numbers, once they are published.
- **Dates as versions:** they say nothing about how much changes, and a repair of the same day needs an exception.
- **A signed list for each processor:** systemd-sysupdate reads `SHA256SUMS` at the address of the transfers, so each processor would need an address, hence a release, of its own.
- **`sbsign` and `sbattach`:** they warn that they compute the hash of the ARM kernel image, which has a gap between two sections, in a way the firmware may not share. The command uses `systemd-sbsign`, as mkosi does.

## Consequences
- The boot loader that `/usr` holds, from which an update replaces the installed one, keeps the test signature: `/usr` cannot change after the tests. Where Secure Boot is on, the console therefore keeps the boot loader it was installed with. Where it is off, updates replace the boot loader, and turning Secure Boot on later takes a new installation. Record 0027 leaves open how a player's firmware comes to trust a release at all; whoever settles it has to settle this too.
- Signing needs a Linux machine with systemd 257 or later, cryptsetup, OpenSSL, erofs-utils, mtools, GnuPG and zstd, and moves about 6 GB each way.
- GitHub takes files under 2 GiB: `release pack` refuses larger ones. The first rehearsal found `/usr` at 2.3 GB, which is why the partitions are compressed (zstd, level 10): 1.7 GB on 2026-12-24. `/usr` is compressed already, but in blocks of 4 KiB, each on its own.
- No scenario has the files of both processors on one drive. systemd-sysupdate of the pinned snapshot, run by hand on a signed release made of small files (2026-12-24), took those of its own.
- The scenario writes the boot loader's configuration on the medium again before it starts it, as for any image, so a fault of `release pack` there would not show.
- The rehearsal starts the signed medium on x86-64 only. The virtual ARM machine has no Secure Boot, so nothing checks the signatures of the ARM files there (unverified).
- The sources of the packages have to be published before the first release (record 0050). Nothing here does it.

## What would change it
Releases so frequent that signing by hand delays them, or a signing service that never shows its key: the command moves into a protected job.
