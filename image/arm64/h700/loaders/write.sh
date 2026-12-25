#!/bin/sh
# Puts the boot loader of a machine on its card, which holds the image already. Called by
# `cargo xtask card`: write.sh <loaders> <machine> <card>
set -eu

loader=$1/$2.bin
if [ ! -f "$loader" ]; then
    echo "no machine is named $2" >&2
    exit 1
fi
# Where the chip looks, after the partition table and before the first partition.
dd if="$loader" of="$3" bs=1K seek=128 conv=notrunc status=none
