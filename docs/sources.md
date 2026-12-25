# The sources of what Hearth contains

Each version of Hearth has the sources of everything its images hold: Hearth, the packages of Arch Linux and Arch Linux ARM with their recipes, the cores, InputPlumber and Proton. They are in one place for all versions, `ghcr.io/hearth-console/hearth/sources`, where each version has its number and `main` has the newest. [ADR 0074](adr/0074-the-sources-of-what-the-images-contain.md) says why.

## Get them

With [ORAS](https://oras.land), without an account:

```sh
oras manifest fetch --pretty ghcr.io/hearth-console/hearth/sources:1.2.0   # the names and the hashes
oras pull ghcr.io/hearth-console/hearth/sources:1.2.0                      # everything, several GB
oras blob fetch --output bash.tar.zst ghcr.io/hearth-console/hearth/sources@sha256:<hash>   # one component
```

| Directory | Content |
|---|---|
| `hearth/` | this repository at the commit of the version, and the crates its programs are built with |
| `arch/`, `arch-linux-arm/`, `cachyos/` | a package each: its recipe (`PKGBUILD`), and beside it the sources that the recipe names |
| `parts/` | a source that Hearth builds itself, before the patches, which are in `hearth/` |

## Publish them

The workflow `Sources` does it: each week on `main`, for each release before its draft, and by hand. It lists the packages of the two images, takes from `main` what is already published, and fetches the rest from where each recipe says, checked against the hash that the recipe gives. A rehearsal of a release, and a pull request that changes this, fetch what is new and publish nothing.

An archive is made again when what it is made from changes: its recipe, for Proton `[proton]` of `sources.toml`, or `METHOD` in `xtask/src/sources/mod.rs`, which every change to what the archives hold must raise.

To try a change without GitHub, start a registry with `crane registry serve --address localhost:5000`, on Arch Linux since recipes are read by `makepkg`, and give `--repository localhost:5000/sources`.

It publishes what it finds even when something is missing, then fails and names what is. A release does not go on until nothing is. For each one missing:

- **The server did not answer**: run it again; only what is missing is fetched.
- **The address is gone, or gives another file**: find the same version elsewhere (the project's other mirrors, `sources.archlinux.org/sources/packages`, Debian) and add it to `[moved]` in `sources.toml`.
- **A new part has no sources of its own**, such as a file taken as it is: give the reason in `[parts]` of the same file.
