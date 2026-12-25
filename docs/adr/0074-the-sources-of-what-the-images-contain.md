# 0074: The sources of everything in the images are published in a container registry

Status: accepted (2026-12-25), completes [0045](0045-one-kernel-with-a-tracked-series.md), [0050](0050-an-image-for-64-bit-arm.md) and [0060](0060-releases-signed-outside-ci.md)

## Context
Hearth gives out programs that others wrote, many under the GPL or the LGPL, which ask whoever gives the program to give its source too: the exact one, with what builds it, for as long as the program is offered. Linking to Arch is not enough. Its recipes stay, but it keeps few of the sources they name, and those disappear: on the day this was written, five of the 288 recipes of the PC image named an address that no longer gave what they expect.

An image has about 290 source packages for PC and 330 for ARM, counting the container that builds the ARM one, which is public too; 242 are the same for both. Around them are the cores, InputPlumber, Proton and Hearth. From one version to the next, most do not change.

## Decision
**One archive for each component,** `.tar.zst`: a package with its recipe and its sources, a part of `parts.toml` at its commit, Hearth's repository, or its crates. Everything is covered, whatever its licence: the licence fields of packages are not reliable enough to leave some out, and those that would be are a small part.

**In a container registry,** as an artifact of `ghcr.io/hearth-console/hearth/sources`. A registry stores a file once, under its hash, however many versions name it. A version is a tag that lists its components, `main` is the newest list, and the next publication takes from it all that has not changed, without downloading it.

**`cargo xtask sources`** does it in two steps. `list` writes the packages, from mkosi's own configuration for the PC image and from the databases of the container for ARM. `publish` fetches what is missing:

- The recipe of a package is found from its name, its version and its date: the tag of that version at Arch, the last commit before the build at Arch Linux ARM, whose repository only has the recipes that it changes, and the commit that `image/proton/install.sh` names for Proton. Its version must be that of the package.
- `makepkg` reads the recipe, as a user without rights and without the environment, since a recipe is a script. No program that the command starts is given the password of the registry. Each source is then checked against the recipe's hash, in the way `makepkg` computes it.
- `sources.toml` has what no recipe says: where a source has moved, which submodules of Proton the image does without, and where the sources of the files that it takes already built are. The authors of these last ones give no hash for them.

**Each week, and for each release.** The weekly run on `main` takes the sources while they still exist, soon after a change of snapshot. A release publishes its list under its number before its draft appears, and stops if a source is missing or if the public cannot read the list.

## Alternatives rejected
- **GitHub releases**, beside the images: nothing is shared between versions, so each would send several GB again, in hundreds of files next to the few that players look for.
- **`makepkg --allsource`,** the tool made for this: it keeps the whole history of each Git repository, many GB, and downloads everything each time.
- **A written offer** to give the sources on request: it binds the project for years, and someone has to answer.
- **The sources of the copyleft packages only**: less to store, but it rests on reading 300 licences right at each change.
- **A bucket or a server**: an account, a bill and a key to look after.

## Consequences
- The first publication takes several GB and about an hour; the others take what changed, in minutes. Storage and traffic of public packages are free at GitHub (2026-12-25); if that ends, the same protocol works with another registry.
- **A package of the registry is private when it is created**, and only the project owner can make it public, once. Until then a release stops, and its error says so.
- A release depends on hundreds of servers only for what the weekly run has not taken yet.
- A new part in `parts.toml` is published by itself. A part that names no commit cannot be in an image.
- **Crates that the recipe of a distribution downloads during its build** are not taken: the recipe pins them by hash in the `Cargo.lock` of its source, and crates.io never removes a version. Those of Hearth and of the parts it builds are taken.
- The recipes of Arch Linux ARM cannot be proven: its builder changes them before it writes their hash in the package. The version and the date are what ties them.

## What would change it
- A registry that stops serving public packages for free, or a distribution that publishes complete sources for each snapshot: the list would then point to them.
