#!/bin/bash
# Makes the repository that `LocalMirror=` of mkosi.conf.d/arm64 names, out of
# every package mkosi installs to build the image in $1: keep-packages.sh <image>.
# Called by the Containerfile.
set -euo pipefail

config=$1
repository=$(sed --quiet 's|^LocalMirror=file://||p' "$config/mkosi.conf.d/arm64/mkosi.conf")
databases=$(mktemp --directory)
trap 'rm --recursive "$databases"' EXIT

# Each image is resolved alone, as mkosi does, on a system where nothing is
# installed. The initrd is an image too.
mkdir --parents "$repository" "$databases/local"
cp --recursive /var/lib/pacman/sync "$databases/"
images=$(mkosi --directory "$config" --profile dev summary --json)
while read -r packages; do
    # shellcheck disable=SC2086 # One word per package.
    pacman --dbpath "$databases" --cachedir "$repository" --noconfirm --sync --downloadonly \
        filesystem $packages
done < <(jq --raw-output '.Images[] | .Packages + .BuildPackages | join(" ")' <<<"$images")

# The entries of Arch Linux ARM's own databases, which carry its signatures.
cd "$databases"
mkdir entries core
for database in sync/*.db; do
    tar --extract --file "$database" --directory entries
done
while read -r entry; do
    file=$(sed --quiet '/^%FILENAME%$/{n;p}' "$entry/desc")
    [ ! -f "$repository/$file" ] || mv "$entry" core/
done < <(find entries -mindepth 1 -maxdepth 1 -type d)
tar --create --gzip --file "$repository/core.db" --directory core .
