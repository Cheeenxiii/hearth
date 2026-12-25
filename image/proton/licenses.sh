#!/bin/bash
# Collects the licence texts of the sources that a version of Proton is built
# from: licenses.sh <tag> <commit> <directory>. Called by install.sh.
#
# Proton's own list, the LICENSE of its package, leaves out several components.
# Every file named as a licence text is taken from the components Hearth
# installs, at the commits this version records. A commit fixes the texts, so
# nothing else pins them.
set -euo pipefail
shopt -s inherit_errexit

tag=$1
commit=$2
directory=$3

components=(OpenXR-SDK dav1d dxvk-igdext ffmpeg fonts/liberation-fonts graphene
    gst-orc gst-plugins-rs gstreamer libsoup openvr protonfixes vkd3d wine)
# Those whose build takes in other repositories, which they record in turn. The
# other components record only tests and tools.
composed=(dxvk dxvk-nvapi extras/dxvk-sarek vkd3d-proton)
names='(^|/)(licen[cs]es?|copying|copyrights?|notices?|patents|readme\.ijg)([.-][^/]*)?$'

work=$(mktemp --directory)
trap 'rm -rf "$work"' EXIT

# Fetches $2, a reference or a commit, of the repository $1, without its files,
# into the new directory $3, and copies its licence texts to $4.
collect() {
    git init --quiet "$3"
    git -C "$3" remote add origin "$1"
    git -C "$3" fetch --quiet --depth 1 --filter=blob:none origin "$2"
    git -C "$3" read-tree FETCH_HEAD
    if ! git -C "$3" ls-files | grep --extended-regexp --ignore-case "$names" > "$3/.git/texts"; then
        echo "no licence text in $1" >&2
        return 1
    fi
    git -C "$3" --literal-pathspecs checkout-index --stdin < "$3/.git/texts"
    mkdir -p "$4"
    (cd "$3" && xargs --delimiter='\n' cp --parents --target-directory="$4" < .git/texts)
}

# Collects the texts of the repositories that the one in $1 records, into $2:
# those at the paths named from $3 on, or all of them. Goes on with those that a
# composed component records.
collect_components() {
    local source=$1 target=$2 mode revision stage path name url
    shift 2
    [ -n "$(git -C "$source" ls-files .gitmodules)" ] || return 0
    git -C "$source" checkout-index --force .gitmodules
    git -C "$source" submodule --quiet init
    git -C "$source" ls-files --stage "$@" > "$source/.git/components"
    while read -r mode revision stage path; do
        [ "$mode" = 160000 ] || continue
        name=$(git -C "$source" config --file .gitmodules --name-only --get-regexp '\.path$' "^$path\$")
        url=$(git -C "$source" config "${name%.path}.url")
        collect "$url" "$revision" "$source/$path.git" "$target/$path"
        [[ " ${composed[*]} " != *" $path "* && $source = "$proton" ]] \
            || collect_components "$source/$path.git" "$target/$path"
    done < "$source/.git/components"
}

proton="$work/proton"
collect https://github.com/CachyOS/proton-cachyos.git "refs/tags/$tag" "$proton" "$directory"
test "$(git -C "$proton" rev-parse 'FETCH_HEAD^{commit}')" = "$commit"
collect_components "$proton" "$directory" "${components[@]}" "${composed[@]}"
