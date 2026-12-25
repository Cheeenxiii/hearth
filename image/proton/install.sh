#!/bin/bash
# Installs Proton, which runs Windows games (ADR 0037), into the image, from the
# package that CachyOS publishes. Called by third-party.sh.
#
# The package, the module of Wine built from its sources and the licence texts
# stay in the build directory. CachyOS keeps only the current version in its
# repository, and older ones in its archive. Raise the version together with the
# snapshot of mkosi.conf, which the package must have been built against.
set -euo pipefail

version=1:11.0.20261204-1
sha256=169718827d4bfd101de2c2f4612601594cf1ba4f970b85219546d55dc0a263a9
# The sources it was built from.
tag=cachyos-11.0-20261204-native
commit=7b4cfd8844c7997491950e79653208462776c75e
wine_commit=deb9b85fce70bf6198128499891cea28a2641978
# The recipe of the package, in CachyOS/CachyOS-PKGBUILDS: cargo xtask sources reads it.
# shellcheck disable=SC2034
recipe_commit=25f044d520cfe6e652f08a804bcecd719d54dcf3

downloads="$BUILDDIR/proton/$sha256"
package="$downloads/package"
if [ ! -d "$downloads" ]; then
    rm -rf "$BUILDDIR/proton"
    mkdir -p "$downloads"
fi
if [ ! -f "$package" ]; then
    name="proton-cachyos-native-${version/:/%3A}-x86_64.pkg.tar.zst"
    for repository in \
        https://mirror.cachyos.org/repo/x86_64/cachyos \
        https://archive.cachyos.org/archive/cachyos; do
        curl --fail --silent --show-error --location --proto '=https' --retry 3 \
            --output "$package.part" "$repository/$name" && break
    done
    sha256sum --check --strict --quiet <<<"$sha256  $package.part"
    mv "$package.part" "$package"
fi

# Left out, and Proton's script does without them:
# - ZLUDA and the compute libraries of NVIDIA;
# - the alternative builds of DXVK and of vkd3d-proton, but dxvk-sarek, which its
#   script takes when the GPU has no Vulkan 1.3 (ADR 0048);
# - the Vulkan layers, and the bridge to Discord;
# - xalia, which plays launchers with a controller under X11 only;
# - winetricks with its tools, which downloads what it installs, and zenity,
#   whose dialog would show before the game;
# - Steam Audio, for the spatial sound that Proton leaves off.
proton="$DESTDIR/usr/lib/hearth/proton"
source=usr/share/steam/compatibilitytools.d/proton-cachyos-native
mkdir -p "$proton"
bsdtar --extract --file "$package" --directory "$proton" --strip-components 5 \
    --exclude "$source/files/lib/wine/zluda-libs" \
    --exclude "$source/files/lib/wine/nvidia-libs" \
    --exclude "$source/files/lib/wine/d7vk" \
    --exclude "$source/files/lib/wine/dxvk-low-latency" \
    --exclude "$source/files/lib/wine/vkd3d-low-latency" \
    --exclude "$source/files/lib/wine/discord-rpc-bridge" \
    --exclude "$source/files/lib/x86_64-linux-gnu/libVkLayer_*" \
    --exclude "$source/files/lib/x86_64-linux-gnu/libdxvk_nvapi_vkreflex_layer.so" \
    --exclude "$source/files/lib/x86_64-linux-gnu/libphonon.so" \
    --exclude "$source/files/lib/x86_64-linux-gnu/libvkbasalt.so" \
    --exclude "$source/files/share/dxvk-nvapi-vkreflex-layer" \
    --exclude "$source/files/share/low_latency_layer" \
    --exclude "$source/files/share/pyroveil" \
    --exclude "$source/files/share/vkbasalt" \
    --exclude "$source/files/share/xalia" \
    --exclude "$source/protonfixes/files" \
    --exclude "$source/protonfixes/winetricks" \
    "$source"

# Wine's driver host with the patches of Hearth, in place of the package's. Built
# again for each package, and so for each snapshot.
wine="$downloads/wine-$({ echo "$wine_commit"; cat image/proton/wine.sh image/proton/patches/*; } | sha256sum | cut -c 1-16)"
if [ ! -d "$wine" ]; then
    rm -rf "$wine.part"
    image/proton/wine.sh "$commit" "$wine_commit" "$wine.part"
    mv "$wine.part" "$wine"
fi
install --mode=0644 "$wine/ntoskrnl.exe" "$proton/files/lib/wine/x86_64-windows/ntoskrnl.exe"

# The package's own texts leave out several components.
texts="$downloads/licenses-$(sha256sum image/proton/licenses.sh | cut -c 1-16)"
if [ ! -d "$texts" ]; then
    rm -rf "$texts.part"
    image/proton/licenses.sh "$tag" "$commit" "$texts.part"
    mv "$texts.part" "$texts"
fi
licenses="$DESTDIR/usr/share/licenses/proton"
mkdir -p "$licenses"
cp -a "$texts" "$licenses/components"
bsdtar --extract --file "$package" --directory "$licenses" --strip-components 4 \
    usr/share/licenses/proton-cachyos-native

install -D --mode=0644 image/proton/engine.toml "$DESTDIR/usr/share/hearth/engines/proton.toml"
