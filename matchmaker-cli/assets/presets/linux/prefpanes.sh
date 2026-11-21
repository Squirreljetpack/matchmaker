#!/usr/bin/env bash
# Emit the rows of the linux/prefpanes preset: name, comment, exec line and icon
# file, tab separated. The icon column is empty when the entry's `Icon=` is not
# installed.
set -uo pipefail

here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=icons.sh
source "$here/icons.sh"

current_de=${XDG_CURRENT_DESKTOP:-}

# Whether the semicolon separated list of desktops in $2 names one that $1
# matches.
de_listed() {
    local de
    local IFS=';'
    for de in $2; do
        [[ -n $de && $1 == *"$de"* ]] && return 0
    done
    return 1
}

search_paths=(
    /usr/share/applications
    /usr/local/share/applications
    "$HOME/.local/share/applications"
)

# 1. Find every .desktop file in the Settings category
# 2. Filter by desktop environment (OnlyShowIn / NotShowIn)
# 3. Report the name, the comment, the exec line and the icon
find "${search_paths[@]}" -name '*.desktop' \
    -exec grep -l 'Categories=.*Settings' {} + 2>/dev/null |
    while IFS= read -r file; do
        if [[ -n $current_de ]]; then
            only_show=$(grep -m1 '^OnlyShowIn=' "$file" | cut -d= -f2-)
            [[ -n $only_show ]] && ! de_listed "$current_de" "$only_show" && continue

            not_show=$(grep -m1 '^NotShowIn=' "$file" | cut -d= -f2-)
            [[ -n $not_show ]] && de_listed "$current_de" "$not_show" && continue
        fi

        name=$(grep -m1 '^Name=' "$file" | cut -d= -f2-)
        comment=$(grep -m1 '^Comment=' "$file" | cut -d= -f2-)
        exec=$(grep -m1 '^Exec=' "$file" | cut -d= -f2- | sed 's/ %.*//')
        icon=$(grep -m1 '^Icon=' "$file" | cut -d= -f2-)

        [[ -z $name || -z $exec ]] && continue

        resolve_icon "$icon"

        printf '%s\t%s\t%s\t%s\n' "$name" "${comment:-Settings}" "$exec" "$REPLY"
    done | sort -t $'\t' -k1,1
