#!/bin/sh
# Fetches the game titles into the directory given, unless it holds them: the
# No-Intro catalogs of libretro-database (CC-BY-SA-4.0) and their licence, at a
# pinned commit, checked against their SHA-256 sums (ADR 0018).
set -eu

directory=$1
source=https://raw.githubusercontent.com/libretro/libretro-database/2e90a30e1d9c97d254d4a8cf1a73c0c92a33c6d8

mkdir -p "$directory"
cd "$directory"
check() {
    sha256sum --check --strict "$@" <<'SUMS'
6b54ff4f66f3ffdca0dd0dd4fc2bb855e016faf2dd58a5017db20c7b30171b06  gba.dat
521bba4ab57c5beeb0f4d836c95235163d0651b1483dfd9e1814f19e2ea44118  gb.dat
b035e7daa626e392f6147b3765ca748c48ce8b5f32873768a8fdd3d331073b36  gbc.dat
acfd36bc7805cd453a50ebcf92c9b19c8090fc2180bcbc0f414c11df26fce25e  nes.dat
c46a41df05343c66c0a4d40cb13570ea9806a8539318667656fcbc835ae1c568  snes.dat
00498033b0c67ba056861065020c0e6a139d46ef583e32b6d1f0ff949e692510  md.dat
bfb004f90ce3b949a44d5750e8c7aac693b20982551d98d7f45758c3d7a4e71a  sms.dat
002ae37c202eed0427b71755ac0f1df6c600a270c9852881a87a024d2d463276  gg.dat
6cb477b781dceb11fdef07fb5ee11ad9ff24da342271e323aeb26f7af20e85d2  nds.dat
23ee78c8bae49cf08ea2f0c84945c66b987ebe4520881fb51b3dad4fb43d07c2  LICENSE
SUMS
}
if check --status 2>/dev/null; then
    exit
fi

# Eight retries outlast an outage of four minutes: curl waits a second, then twice
# as long each time.
fetch() {
    curl --fail --silent --show-error --location --proto '=https' --retry 8 \
        --output "$1" "$source/$2"
}
fetch gba.dat "metadat/no-intro/Nintendo%20-%20Game%20Boy%20Advance.dat"
fetch gb.dat "metadat/no-intro/Nintendo%20-%20Game%20Boy.dat"
fetch gbc.dat "metadat/no-intro/Nintendo%20-%20Game%20Boy%20Color.dat"
fetch nes.dat "metadat/no-intro/Nintendo%20-%20Nintendo%20Entertainment%20System.dat"
fetch snes.dat "metadat/no-intro/Nintendo%20-%20Super%20Nintendo%20Entertainment%20System.dat"
fetch md.dat "metadat/no-intro/Sega%20-%20Mega%20Drive%20-%20Genesis.dat"
fetch sms.dat "metadat/no-intro/Sega%20-%20Master%20System%20-%20Mark%20III.dat"
fetch gg.dat "metadat/no-intro/Sega%20-%20Game%20Gear.dat"
fetch nds.dat "metadat/no-intro/Nintendo%20-%20Nintendo%20DS.dat"
fetch LICENSE LICENSE
check --quiet
