# 0039: The build writes the licence notices of the image

Status: accepted (2026-12-22), amends [0022](0022-libretro-cores.md)

## Context
Most licences of the code in the image ask that their text, or at least their copyright line, comes with the binaries. The image had those of the cores' `license_files`, InputPlumber, the fonts, the icons and the game catalogs. It lacked those of the Rust crates linked into Hearth's programs and into InputPlumber, of Rust's standard library, of the shaders compiled into `hearth-emu`, and of the code from other projects inside the cores, whose notices are only in comments of the sources. The texts of the common licences (GPL, LGPL, Apache), which Arch's packages name without including them, were missing too: they are in the package `licenses`, which nothing pulled in.

A list kept by hand is wrong at the first dependency bump that forgets it.

## Decision
The build derives the notices from what it builds, and fails when it cannot tell what a program contains or when a crate has no licence text. Everything goes under `/usr/share/licenses/`, which About reads ([content.md](../design/content.md#about)).

- **Crates.** `cargo xtask licenses` asks Cargo which crates each program links, with the lock file and the features of the build, and installs every licence and notice file of each crate under `crates/<name>-<version>/`. It covers Hearth's programs, which must be exactly those the image has, and InputPlumber's. A crate published without its text is listed in `image/licenses/crates.toml` or `image/inputplumber/licenses/crates.toml`, with a copy of the text and where it comes from. The command fails for a crate with neither, for an entry that is no longer needed, and for a licence that the rule of 0022 refuses. A crate may also rely on Unicode-3.0.
- **Cores.** The compiler writes beside each object a dependency file, which names the sources and headers it comes from: a recipe asks for it with `-MMD` where the core's build does not. The build collects the comments of those files that speak of copyright or of a licence into `<core>/NOTICES`, each once, under the names of the files that carry it. It fails for an object without a dependency file.
- **Hearth.** The files of Hearth's crates with a licence tag of their own, the shaders above all, go through the same collection into `hearth/NOTICES`, and the texts of `LICENSES/` are installed beside it.
- **Boot loaders.** U-Boot and Trusted Firmware-A go through the same collection, from the files in which their builds record what each object is made from. A loader that is on a card and in no package ([0069](0069-a-family-with-a-kernel-of-its-own.md)) has its notices in the image that the card starts, and beside the loader where it is built.
- **Rust's standard library.** The toolchain's own notice file, `rust/COPYRIGHT-library.html`.
- **Packages of the distribution.** Each installs its own texts, and the package `licenses` the common ones.

A component without a licence that lets Hearth distribute it is left out of the build by a patch: the target `deck` of InputPlumber, for the crate virtual-usb, and a font of BlastEm (0022).

## Alternatives rejected
- **cargo-about.** It picks one licence text per crate, so it leaves out the third-party notices some crates carry beside it, and it writes a text with a blank copyright line for a crate published without one instead of failing.
- **The licence files of the cores' sources alone.** Mesen has one file, the GPL, for the code of about ten projects.
- **Every notice of a core's source tree.** The trees hold code that is not built, some of it under licences the rule refuses: the notices would describe another program.

## Consequences
- CI checks the crates of Hearth on every change of the code; those of InputPlumber and the notices of the cores are checked where they are built.
- A crate's licence file is not read: one crate of InputPlumber, serialport, has only a pointer to the MPL-2.0, whose text comes with the package `licenses`.
- A file compiled into a core without any notice is not detected: `unverified` in the recipes stays a record kept by hand.
- Whether each package of the distribution is complete is left to the distribution.
- About can list the components by directory. It also needs the licence identifier of each, which the build knows and does not install yet.

## What would change this
- virtual-usb gets a licence compatible with the GPL-3.0: the patch of InputPlumber is dropped.
