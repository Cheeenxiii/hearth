#!/bin/sh
# Puts the boot loader of a machine on its card, which holds the image already. Called by
# `cargo xtask card`: write.sh <loader> <card>
set -eu

# Where the chip looks, after the partition table and before the first partition.
dd if="$1" of="$2" bs=1K seek=128 conv=notrunc status=none
