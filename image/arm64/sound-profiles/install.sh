#!/bin/sh
# Corrects sound profiles that come with alsa-ucm-conf (BSD-3-Clause). Tried with the
# controls of these machines on a simulated card, or read only, unverified on a
# machine. Called by third-party.sh.
#
# - sc7180: on the Chromebooks with a Snapdragon 7c, plugged headphones take the sound
#   and give it back to the speakers.
# - sun4i-h616: on the machines with an Allwinner H616 or H700, the sound does not stay
#   20 dB under what the volume says.
#
# Each patch is dropped once a release of alsa-ucm-conf includes it.
set -eu

work="$BUILDDIR/sound-profiles"
rm -rf "$work"
git init --quiet "$work"
cp -a /usr/share/alsa/ucm2 "$work/"
git -C "$work" apply "$SRCDIR"/image/arm64/sound-profiles/*.patch

for profiles in Qualcomm/sc7180 conf.d/SC7180 Allwinner/sun4i-h616; do
    installed="$DESTDIR/usr/share/alsa/ucm2/$profiles"
    mkdir -p "$installed"
    cp -a "$work/ucm2/$profiles/." "$installed/"
done
