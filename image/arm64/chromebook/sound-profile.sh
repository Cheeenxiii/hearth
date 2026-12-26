#!/bin/sh
# Corrects the sound profiles of the Chromebooks with a Snapdragon 7c, which come with
# alsa-ucm-conf (BSD-3-Clause), so that plugged headphones take the sound and give it
# back to the speakers. Tried with the controls of these machines on a simulated card,
# unverified on a machine. Called by third-party.sh.
#
# The patch is dropped once a release of alsa-ucm-conf includes it.
set -eu

work="$BUILDDIR/chromebook-sound"
rm -rf "$work"
git init --quiet "$work"
cp -a /usr/share/alsa/ucm2 "$work/"
git -C "$work" apply "$SRCDIR/image/arm64/alsa-ucm-conf/0001-sc7180-headphones.patch"

for profiles in Qualcomm/sc7180 conf.d/SC7180; do
    installed="$DESTDIR/usr/share/alsa/ucm2/$profiles"
    mkdir -p "$installed"
    cp -a "$work/ucm2/$profiles/." "$installed/"
done
