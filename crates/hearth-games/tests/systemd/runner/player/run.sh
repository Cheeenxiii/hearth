#!/bin/sh
# The program of an engine that the player brought, which knows nothing of
# Hearth: it writes what is wrong around it, then plays until it is told to end.
data=${1#--data=}
save=$2
engine=${0%/bin/run}
fault() {
    echo "$1" >> "$save/found"
}
: > "$save/found"
[ "$(cat "$3")" = crash ] && kill -s SEGV $$
[ "$(cat /proc/1/comm)" = catatonit ] || fault "it has no init"
[ -S "$WAYLAND_DISPLAY" ] || fault "it has no display"
echo kept > "$data/kept" || fault "it cannot write to its data"
touch "$0" 2> /dev/null && fault "it can write to its own files"
[ "$(ls "${engine%/*}")" = runner ] || fault "it sees the other engines"
[ "$(ls "${data%/*}")" = runner ] || fault "it sees the data of the other engines"
console=${engine%/engines/*}
[ "$(LC_ALL=C ls "$console" | tr '\n' ' ')" = "engine-data engines ${save##*/} ${3##*/} " ] ||
    fault "it sees the library or the saves of other games: $(ls "$console")"
trap 'echo > "$save/told"; exit 3' TERM
mv "$save/found" "$save/faults"
while :; do
    echo >> "$save/played"
    sleep 0.1
done
