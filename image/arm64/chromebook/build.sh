#!/bin/sh
# Builds what the firmware of a Chromebook with a Snapdragon 7c starts, and
# installs it into the image: U-Boot (GPL-2.0) with the device trees of
# these machines, in the format of a ChromeOS kernel (ADR 0082). Called by
# third-party.sh.
#
# The firmware picks the device tree of the machine, completes it, and passes it
# on with U-Boot, which looks for Hearth's boot loader on a USB drive, then on
# the internal storage.
#
# The patches are dropped once a release of U-Boot includes them.
#
# The sources come from their repositories at build time, checked by their commit
# hashes.
set -eu

chromebook="$SRCDIR/image/arm64/chromebook"
work="$BUILDDIR/chromebook"
rm -rf "$work"
mkdir -p "$work"

"$SRCDIR/image/arm64/fetch-u-boot.sh" "$work/u-boot"

vboot=0fe62e79b8dd1f0154c743e3dc8c8cc137043524
git init --quiet "$work/vboot"
git -C "$work/vboot" fetch --quiet --depth 1 \
    https://chromium.googlesource.com/chromiumos/platform/vboot_reference "$vboot"
git -C "$work/vboot" checkout --quiet FETCH_HEAD
test "$(git -C "$work/vboot" rev-parse HEAD)" = "$vboot"

cd "$work/u-boot"
git apply "$chromebook"/patches/*.patch
cp "$chromebook/u-boot.config" board/qualcomm/hearth.config
cp "$chromebook/u-boot.env" board/qualcomm/hearth.env
make qcom_defconfig hearth.config
make --jobs "$(nproc)" DEVICE_TREE=qcom/sc7180-trogdor-lazor-r9
# The firmware adds this field of the header, the offset of a kernel from the start of
# the memory, and refuses an address out of it.
test "$(od --address-radix=n --format=u8 --skip-bytes=8 --read-bytes=8 u-boot-nodtb.bin)" -eq 0
for tree in dts/upstream/src/arm64/qcom/sc7180-trogdor-*.dtb; do
    set -- "$@" -b "$tree"
done
tools/mkimage -f auto -A arm64 -O linux -T kernel -C none -a 0 -e 0 -n U-Boot \
    -d u-boot-nodtb.bin "$@" "$work/u-boot.fit"

cd "$work/vboot"
# Its warnings are errors by default, and it calls functions that OpenSSL 3 deprecates.
make --jobs "$(nproc)" USE_FLASHROM=0 WERROR= futil
# The keys are public: in developer mode, the only one that starts Hearth, the
# firmware accepts any.
keys=tests/devkeys
kernel="$work/chromebook.kernel"
echo > "$work/command-line"
# A boot loader of the format, which only x86 machines run.
head --bytes 512 /dev/zero > "$work/stub"
build/futility/futility vbutil_kernel --pack "$kernel" --version 1 --arch aarch64 \
    --keyblock "$keys/kernel.keyblock" --signprivate "$keys/kernel_data_key.vbprivk" \
    --vmlinuz "$work/u-boot.fit" --config "$work/command-line" --bootloader "$work/stub"
build/futility/futility vbutil_kernel --verify "$kernel" --signpubkey "$keys/kernel_subkey.vbpubk"

usr="$DESTDIR/usr"
install -D --mode=0644 "$kernel" "$usr/lib/hearth/chromebook.kernel"
install -D --mode=0644 "$SRCDIR/image/mkosi.conf.d/arm64/mkosi.repart/05-chromebook.conf" \
    "$usr/lib/hearth/install.repart.d/05-chromebook.conf"
"$XTASK" licenses u-boot --source "$work/u-boot" --trees sc7180-trogdor- \
    --output "$usr/share/licenses/u-boot"
