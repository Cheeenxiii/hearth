#!/bin/sh
# Builds the package that the image of the handhelds with an H700 takes in place of Arch
# Linux ARM's: the kernel (ADR 0069). Called by `cargo xtask image` with a new directory
# to work in and the one for the package: build.sh <work> <output>
set -eu

here=$(dirname "$(realpath "$0")")
work=$(realpath "$1")
output=$(realpath "$2")
repository=$(sed --quiet 's|^LocalMirror=file://||p' "$here/../../../mkosi.conf.d/arm64/mkosi.conf")

version=$(sed --quiet 's/^pkgver=//p' "$here/linux/PKGBUILD")
replaced=$(find "$repository" -name "linux-aarch64-$version-*.pkg.tar.*" ! -name '*.sig')
if [ -z "$replaced" ]; then
    echo "$repository does not hold Linux $version, which the patches are for" >&2
    exit 1
fi

cp --recursive "$here/linux" "$work/linux"
tar --extract --to-stdout --file "$replaced" boot/Image > "$work/linux/Image.arch"

# makepkg refuses to run as root, which a container builds as.
as_builder=
if [ "$(id --user)" = 0 ]; then
    chown --recursive nobody "$work/linux" "$output"
    as_builder='runuser --user nobody --'
fi
cd "$work/linux"
# shellcheck disable=SC2086 # One word per argument, or none.
$as_builder env MAKEFLAGS="--jobs=$(nproc)" PKGDEST="$output" makepkg --nodeps --noconfirm
