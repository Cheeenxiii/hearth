#!/bin/bash
# Installs Proton, which runs Windows games (ADR 0037), into the image, from the
# package that CachyOS publishes. Called by third-party.sh.
#
# The package and the licence texts stay in the build directory under their
# SHA-256. CachyOS keeps only the current version in its repository, and older
# ones in its archive. Raise the version together with the snapshot of
# mkosi.conf, which the package must have been built against.
set -euo pipefail

version=1:11.0.20261204-1
sha256=169718827d4bfd101de2c2f4612601594cf1ba4f970b85219546d55dc0a263a9

downloads="$BUILDDIR/proton"
if [ ! -f "$downloads/$sha256" ]; then
    rm -rf "$downloads"
fi
mkdir -p "$downloads"

# Prints the path of the file with this SHA-256, from the first address that has it.
fetch() {
    local file="$downloads/$1" address
    if [ ! -f "$file" ]; then
        for address in "${@:2}"; do
            curl --fail --silent --show-error --location --proto '=https' --retry 3 \
                --output "$file.part" "$address" && break
        done
        echo "$1  $file.part" | sha256sum --check --strict --quiet >&2
        mv "$file.part" "$file"
    fi
    echo "$file"
}

name="proton-cachyos-native-${version/:/%3A}-x86_64.pkg.tar.zst"
package=$(fetch "$sha256" \
    "https://mirror.cachyos.org/repo/x86_64/cachyos/$name" \
    "https://archive.cachyos.org/archive/cachyos/$name")

# Left out, and Proton's script does without them:
# - ZLUDA and the compute libraries of NVIDIA;
# - the alternative builds of DXVK and of vkd3d-proton;
# - the Vulkan layers, and the bridge to Discord;
# - xalia, which plays launchers with a controller under X11 only;
# - winetricks with its tools, which downloads what it installs, and zenity,
#   whose dialog would show before the game;
# - Steam Audio, which nothing loads.
proton="$DESTDIR/usr/lib/hearth/proton"
source=usr/share/steam/compatibilitytools.d/proton-cachyos-native
mkdir -p "$proton"
bsdtar --extract --file "$package" --directory "$proton" --strip-components 5 \
    --exclude "$source/files/lib/wine/zluda-libs" \
    --exclude "$source/files/lib/wine/nvidia-libs" \
    --exclude "$source/files/lib/wine/d7vk" \
    --exclude "$source/files/lib/wine/dxvk-low-latency" \
    --exclude "$source/files/lib/wine/dxvk-sarek" \
    --exclude "$source/files/lib/wine/vkd3d-low-latency" \
    --exclude "$source/files/lib/wine/discord-rpc-bridge" \
    --exclude "$source/files/lib/x86_64-linux-gnu/libVkLayer_*" \
    --exclude "$source/files/lib/x86_64-linux-gnu/libdxvk_nvapi_vkreflex_layer.so" \
    --exclude "$source/files/lib/x86_64-linux-gnu/libphonon.so" \
    --exclude "$source/files/share/dxvk-nvapi-vkreflex-layer" \
    --exclude "$source/files/share/low_latency_layer" \
    --exclude "$source/files/share/pyroveil" \
    --exclude "$source/files/share/vkbasalt" \
    --exclude "$source/files/share/xalia" \
    --exclude "$source/protonfixes/files" \
    "$source"

# The package's own texts leave out those of four components.
licenses="$DESTDIR/usr/share/licenses/proton"
mkdir -p "$licenses"
bsdtar --extract --file "$package" --directory "$licenses" --strip-components 4 \
    usr/share/licenses/proton-cachyos-native
install --mode=0644 image/proton/NOTICES "$licenses/NOTICES"
github=https://raw.githubusercontent.com
while read -r text sha256 address; do
    install --mode=0644 "$(fetch "$sha256" "$github/$address")" "$licenses/$text"
done <<'TEXTS'
dxvk-igdext 3ebe2418eb97fed183ace2b20578ec66da56a826ac4651e6c6ede2070efd946c GameTechDev/dxvk-igdext/a2aa5a2efc39c299dc95968e15786db0cef62acc/LICENSE.md
dxvk-nvapi 0f2092e013b5d234835ad2ac04e382fe67eca8810424ba157d527280e062f02c jp7677/dxvk-nvapi/v0.9.3/LICENSE
icu 7915b19db903070778581ae05d8bf4ea241b34a05deb51ca4f5cbb15ea1cbba3 unicode-org/icu/release-68-2/icu4c/LICENSE
umu-protonfixes bde13ba5b9f6b7dc5707a2175921e06933d0eeaf8e48a17ff58ce0ca58f8ed79 loathingKernel/umu-protonfixes/f346a31a540d1708bf26ee8f5c44519acfb03a29/LICENSE
TEXTS

install -D --mode=0644 image/proton/engine.toml "$DESTDIR/usr/share/hearth/engines/proton.toml"
