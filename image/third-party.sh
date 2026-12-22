#!/bin/bash
# Builds the libretro cores (ADR 0022) and InputPlumber from their pinned
# sources, and installs them into the image. Called by mkosi.build.chroot.
#
# What it installs stays in the build directory, under a hash of everything it is
# built from, the Arch snapshot and the build packages of mkosi.conf included. As
# long as those stay the same, later builds install it without building again.
set -euo pipefail

cd "$SRCDIR"
hash=$(find cores xtask/src/cores image/inputplumber image/third-party.sh image/mkosi.conf \
    rust-toolchain.toml -type f -exec sha256sum {} + | LC_ALL=C sort | sha256sum | cut -d ' ' -f 1)
built="$BUILDDIR/third-party/$hash"

if [ ! -d "$built" ]; then
    rm -rf "$BUILDDIR/third-party"
    work="$BUILDDIR/third-party/work"
    mkdir -p "$work/root"
    cargo run --locked --target-dir "$BUILDDIR/target" --package xtask -- \
        cores build --destdir "$work/root" --build-dir "$work/cores"
    BUILDDIR="$work" DESTDIR="$work/root" image/inputplumber/build.sh
    # Renamed once complete, so that an interrupted build is not taken for a finished one.
    mv "$work/root" "$built"
    rm -rf "$work"
fi

cp -a "$built/." "$DESTDIR/"
