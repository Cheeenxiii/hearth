#!/bin/sh
# Stands in for Proton's launch script: the environment it prepares, the
# libraries it copies there at every start, and the program it runs. Here a
# program is a shell script whose first line is `MZ=`.
set -eu
verb=$1
shift
prefix=$STEAM_COMPAT_DATA_PATH/pfx
case $verb in
waitforexitandrun)
    if [ ! -d "$prefix" ]; then
        mkdir -p "$prefix/drive_c/windows" "$prefix/drive_c/vrclient" "$prefix/drive_c/users"
        if [ -e "$HEARTH_TEST_LOG.slow" ]; then echo $$ > "$HEARTH_TEST_LOG.slow"; fi
        echo prepared >> "$HEARTH_TEST_LOG"
        while [ -e "$HEARTH_TEST_LOG.slow" ]; do sleep 0.02; done
    fi
    echo library > "$prefix/drive_c/windows/library.dll"
    if [ "$1" = reg ]; then
        cp "$3" "$prefix/system.reg"
        exit
    fi
    ;;
runinprefix)
    [ -d "$prefix" ]
    [ -z "${WAYLAND_DISPLAY-}" ]
    printf '%s\n' "$*" >> "$HEARTH_TEST_LOG"
    if [ "$1" = reg ]; then exit; fi
    if [ "$1" = msiexec ]; then shift 2; fi
    program=$(printf %s "${1#Z:}" | tr '\\' /)
    shift
    set -- "$program" "$@"
    ;;
esac
[ ! -e "$HEARTH_TEST_LOG.broken" ]
SERVER=/tmp/.wine-$(id -u)/$(printf 'server-%s-%x' $(stat --format='%D %i' "$prefix"))
export SERVER prefix
mkdir -p "$SERVER"
rm -f "$SERVER/socket"
: > "$SERVER/socket"
echo $$ > "$SERVER/programs"
exec sh "$@"
