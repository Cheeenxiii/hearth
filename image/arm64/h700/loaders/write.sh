#!/bin/sh
# Puts the boot loader of a machine on its card, which holds the image already. Called by
# `cargo xtask card`: write.sh <loader> <card>
set -eu

# The second place where the H616 and the H700 look, after the partition table and before
# the first partition. The other chips of Allwinner look at 128 KiB (U-Boot,
# arch/arm/mach-sunxi/board.c).
dd if="$1" of="$2" bs=1K seek=256 conv=notrunc status=none
