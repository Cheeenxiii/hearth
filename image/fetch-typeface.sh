#!/bin/sh
# Fetches the interface typeface, Manrope, and its licence into the directory
# given: a variable font, at a pinned commit of the Google Fonts repository,
# checked against its SHA-256 sum. Used by the image build and by CI, so that
# captures and image show the same file (docs/design/assets.md).
set -eu

directory=$1
source=https://raw.githubusercontent.com/google/fonts/ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9/ofl/manrope

mkdir -p "$directory"
cd "$directory"
fetch() {
    curl --fail --silent --show-error --location --proto '=https' --retry 3 \
        --output "$1" "$source/$2"
}
fetch Manrope.ttf "Manrope%5Bwght%5D.ttf"
fetch OFL.txt OFL.txt
sha256sum --check --strict --quiet <<'SUMS'
3ae11c49db0455a3cc33e37d380f20fdb8c7f8b41dc07625c177e3d87a9d6ae6  Manrope.ttf
58172e0c0fac2cda8a37b348164bb55e44b0e69051e557e92b1d3f6910141f7b  OFL.txt
SUMS
