#!/bin/sh
# Builds what each machine of the file `machines` starts from its card, into
# <output>/<machine>.bin: Trusted Firmware-A (BSD-3-Clause) and U-Boot (GPL-2.0),
# which write.sh puts on the card (ADR 0069), with their notices in <output>/licenses.
# Called by `cargo xtask image` with a new directory to work in, and with XTASK, the
# program to call for the notices: build.sh <work> <output>
#
# The files differ only in the machine that U-Boot names: to systemd-stub by the
# `compatible` of its device tree, and to the system by the `model`, which U-Boot
# writes to the SMBIOS table as the name of the product.
#
# One model can have LPDDR3 or LPDDR4, which the patches make the loader find out
# when it starts, as the maker's does. They are dropped once U-Boot can do it.
#
# The sources come from their repositories at build time, checked by their commit
# hashes.
set -eu

here=$(dirname "$(realpath "$0")")
arm64=$(realpath "$here/../..")
work=$(realpath "$1")
output=$(realpath "$2")

# v2.12.0
commit=4ec2948fe3f65dba2f19e691e702f7de2949179c
git init --quiet "$work/trusted-firmware"
git -C "$work/trusted-firmware" fetch --quiet --depth 1 \
    https://github.com/TrustedFirmware-A/trusted-firmware-a.git "$commit"
git -C "$work/trusted-firmware" checkout --quiet FETCH_HEAD
test "$(git -C "$work/trusted-firmware" rev-parse HEAD)" = "$commit"
make --directory "$work/trusted-firmware" --jobs "$(nproc)" PLAT=sun50i_h616 bl31
export BL31="$work/trusted-firmware/build/sun50i_h616/release/bl31.bin"

"$arm64/fetch-u-boot.sh" "$work/u-boot"
cd "$work/u-boot"
git apply "$here"/patches/*.patch
cp "$here/u-boot.config" board/sunxi/hearth.config
cp "$here/u-boot.env" board/sunxi/hearth.env
make anbernic_rg35xx_h700_defconfig hearth.config

# write.sh puts it at 256 KiB, and the first partition starts at 1 MiB.
limit=$((1024 * 1024 - 256 * 1024))
tree=allwinner/hearth
sed -i "s|^CONFIG_DEFAULT_DEVICE_TREE=.*|CONFIG_DEFAULT_DEVICE_TREE=\"$tree\"|
    s|^CONFIG_OF_LIST=.*|CONFIG_OF_LIST=\"$tree\"|" .config
grep -v '^#' "$here/machines" | while read -r machine compatible; do
    cat > "dts/upstream/src/arm64/$tree.dts" <<DTS
#include "sun50i-h700-anbernic-rg35xx-2024.dts"

/ {
	model = "$machine";
	compatible = "$compatible", "allwinner,sun50i-h700";
};

/* 1.2 V for LPDDR3 and 1.1 V for LPDDR4: as the loader set it. */
&reg_dcdc3 {
	regulator-min-microvolt = <1100000>;
	regulator-max-microvolt = <1200000>;
};
DTS
    make --jobs "$(nproc)"
    test "$(stat --format %s u-boot-sunxi-with-spl.bin)" -le "$limit"
    cp u-boot-sunxi-with-spl.bin "$output/$machine.bin"
done

# The profile of the image takes them from here. The Chromebooks' U-Boot, which every ARM
# image holds, is not built from the same files.
"$XTASK" licenses u-boot --source "$work/u-boot" --trees hearth --output "$output/licenses/u-boot-h700"
"$XTASK" licenses trusted-firmware --source "$work/trusted-firmware" \
    --output "$output/licenses/trusted-firmware-a"
