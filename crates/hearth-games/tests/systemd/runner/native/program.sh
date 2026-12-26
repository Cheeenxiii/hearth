#!/bin/bash
# The program of a recipe: it writes what is wrong around it, then plays until
# it is told to end.
faults=()
[ "$*" = "--language=fr --player=-Zoé" ] || faults+=("the arguments are: $*")
[ "$PWD" = /run/hearth/program ] || faults+=("it starts in $PWD")
[ "$HOME" = /run/hearth/home ] || faults+=("its home is $HOME")
umount /run/hearth/home 2> /dev/null && faults+=("it can unmount its files")
interfaces=$(tail -n +3 /proc/net/dev | cut -d: -f1 | tr -d ' ')
[ "$interfaces" = lo ] || faults+=("it has the interfaces: $interfaces")
[ -S "$WAYLAND_DISPLAY" ] || faults+=("it has no display")

ls /proc/1/fd /proc/1/root/ > /dev/null 2>&1 && faults+=("it can look into its engine")
ls "$XDG_RUNTIME_DIR"/hearth-game-*/game.sock > /dev/null 2>&1 && faults+=("it sees the control socket")

# What a recipe may count on (protocols/recipe-offers.txt), on Hearth's image,
# where it also reads the drives.
if [ -e offers ]; then
    grep -q ' /run/hearth/drives ro[, ]' /proc/self/mountinfo ||
        faults+=("it has no drives, or can write to them")
    while read -r offer; do
        case $offer in
            /usr/lib/*)
                missing=$(ldd "$offer" 2>&1) || faults+=("$offer cannot be loaded: $missing")
                [[ $missing = *"not found"* ]] && faults+=("$offer lacks a library: $missing")
                ;;
            /usr/bin/*) [ -x "$offer" ] || faults+=("$offer is missing") ;;
            *) [ -s "$offer" ] || faults+=("$offer is missing") ;;
        esac
    done < offers
    for family in sans-serif monospace; do
        for language in en fr; do
            covered=$(fc-match --format '%{lang}' "$family:lang=$language")
            [[ "|$covered|" = *"|$language|"* ]] ||
                faults+=("$family has no font for the language $language")
        done
    done
fi

printf '%s\n' "${faults[@]}" > ~/found
mv ~/found ~/faults
while :; do
    echo >> played
    sleep 0.1
done
