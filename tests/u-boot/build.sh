#!/bin/sh
# Builds the U-Boot of QEMU's ARM machine into out/u-boot/flash.bin, for
# `cargo xtask vm --u-boot`: the virtual machine then starts as the ARM machines
# without UEFI firmware do (ADR 0050).
#
# The patch is dropped once a release of U-Boot includes it.
set -eu

here=$(dirname "$(realpath "$0")")
root=$(realpath "$here/../..")
out="$root/out/u-boot"
rm -rf "$out"
mkdir -p "$out"

"$root/image/arm64/fetch-u-boot.sh" "$out/source"
cd "$out/source"
git apply "$here"/patches/*.patch
cp "$here/u-boot.config" board/emulation/configs/hearth.config
cp "$here/u-boot.env" board/emulation/configs/hearth.env
make qemu_arm64_defconfig hearth.config
make --jobs "$(nproc)" u-boot.bin

cp u-boot.bin "$out/flash.bin"
truncate --size 64M "$out/flash.bin"
