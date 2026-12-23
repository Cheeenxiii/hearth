#!/bin/sh
# Stands in for Wine's server, which knows the programs of an environment.
set -eu
server=/tmp/.wine-$(id -u)/$(printf 'server-%s-%x' $(stat --format='%D %i' "$WINEPREFIX"))
echo "wineserver $1" >> "$HEARTH_TEST_LOG"
[ -e "$server/programs" ] || exit 0
while read -r program; do
    [ "$1" = -w ] || kill "$program" 2> /dev/null || :
    while kill -0 "$program" 2> /dev/null; do sleep 0.02; done
done < "$server/programs"
rm -r "$server"
