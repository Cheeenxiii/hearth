#!/bin/bash
# Builds the libretro cores (ADR 0022) and InputPlumber from their pinned
# sources, and installs them into the image, with Proton on x86-64 and U-Boot on
# ARM. Called by mkosi.build.chroot.
#
# Each build but U-Boot's stays in the build directory and is made again only when
# its own sources change, or what they are all built with: the date of the packages,
# which also fixes the version of every library, and the build packages of mkosi.conf.
set -euo pipefail

cd "$SRCDIR"
toolchain=$(sed -n -e '/^\[Distribution\]$/,/^\[/p' -e '/^BuildPackages=$/,/^[^ ]/p' \
    image/mkosi.conf "image/mkosi.conf.d/$ARCHITECTURE/mkosi.conf" | grep -v '^ *#')
if [[ $toolchain != *Snapshot=*BuildPackages=* ]]; then
    echo "no snapshot or build packages in image/mkosi.conf" >&2
    exit 1
fi

cargo build --locked --target-dir "$BUILDDIR/target" --package xtask
export XTASK="$BUILDDIR/target/debug/xtask"
"$XTASK" cores build --toolchain "$toolchain" --destdir "$DESTDIR" --build-dir "$BUILDDIR/cores"

hash=$({
    echo "$toolchain"
    find image/inputplumber image/third-party.sh rust-toolchain.toml xtask/src/licenses -type f -exec sha256sum {} + | LC_ALL=C sort
} | sha256sum | cut -d ' ' -f 1)
built="$BUILDDIR/inputplumber/$hash"

if [ ! -d "$built" ]; then
    rm -rf "$BUILDDIR/inputplumber"
    work="$BUILDDIR/inputplumber/work"
    mkdir -p "$work/root"
    BUILDDIR="$work" DESTDIR="$work/root" image/inputplumber/build.sh
    # Renamed once complete, so that an interrupted build is not taken for a finished one.
    mv "$work/root" "$built"
    rm -rf "$work"
fi

cp -a "$built/." "$DESTDIR/"

# Windows games need an x86-64 processor (ADR 0050).
case $ARCHITECTURE in
    x86-64) image/proton/install.sh ;;
    arm64)
        image/arm64/chromebook/build.sh
        image/arm64/chromebook/sound-profile.sh
        ;;
esac
