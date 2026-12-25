#!/bin/sh
# Corrects the sound profiles of ARM machines, which come with alsa-ucm-conf
# (BSD-3-Clause), with the patches beside this script: each says what it is for.
# Tried with the controls of these machines on a simulated card, unverified on a
# machine. Called by third-party.sh.
#
# A patch is dropped once a release of alsa-ucm-conf includes it.
set -eu

work="$BUILDDIR/sound-profiles"
rm -rf "$work"
git init --quiet "$work"
cp -a /usr/share/alsa/ucm2 "$work/"
git -C "$work" apply "$SRCDIR"/image/arm64/alsa-ucm-conf/*.patch

mkdir -p "$DESTDIR/usr/share/alsa/ucm2"
cp -a "$work/ucm2/." "$DESTDIR/usr/share/alsa/ucm2/"
