#!/bin/sh
# Fetches U-Boot (GPL-2.0) into the new directory $1, from its repository, checked
# by its commit hash.
#
# v2027.01-rc5: the first release with the drivers of the Snapdragon 7c is v2027.01.
set -eu

commit=904d52b8cc8ae5e7983fc2a328a1fde200702c93

git init --quiet "$1"
git -C "$1" fetch --quiet --depth 1 https://github.com/u-boot/u-boot.git "$commit"
git -C "$1" checkout --quiet FETCH_HEAD
test "$(git -C "$1" rev-parse HEAD)" = "$commit"
