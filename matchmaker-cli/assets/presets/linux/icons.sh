#!/usr/bin/env bash
# Resolve a freedesktop `Icon=` value to an icon file.
#
# Sourced by prefpanes.sh so that a whole listing resolves in one process
# (`resolve_icon NAME` sets REPLY); run directly to see what a name resolves to
# on this machine:
#
#   ./icons.sh cs-date-time org.gnome.Settings-about-symbolic
#
# Desktops disagree about where the icon theme is configured, so the theme name
# is read from each of the usual places: GSettings (GNOME, Cinnamon, MATE),
# kdeglobals (KDE/Plasma), xfconf (XFCE), lxqt.conf (LXQt) and desktop.conf
# (LXDE). Names that are not installed are skipped, so a stale setting cannot
# shadow the next one, and `hicolor` ends the chain as the spec requires. What a
# theme inherits is searched right after the theme itself.

# Icon directory bases: user themes first, then XDG_DATA_DIRS.
_icon_bases=()
# Themes to search, in order: configured themes, their inherits, hicolor.
_icon_themes=()

# The value of `key` in `section` of an INI file, when the file has one.
_ini_value() { # file key [section]
    [[ -f $1 && -n $2 ]] || return
    awk -v section="${3:+[$3]}" -v key="$2=" '
        section != "" && $0 == section { inside = 1; next }
        /^\[/ { inside = (section == "") }
        (section == "" || inside) && index($0, key) == 1 {
            sub(/^[^=]*=/, "")
            print
            exit
        }
    ' "$1"
}

# Theme names reported by GSettings, most specific desktop first.
_gsettings_themes() { # [XDG_CURRENT_DESKTOP]
    local schema value
    local schemas=()
    case ${1-} in
        *Cinnamon*) schemas+=(org.cinnamon.desktop.interface) ;;
        *MATE*) schemas+=(org.mate.interface) ;;
        *GNOME* | *Unity* | *Budgie* | *Pantheon*) schemas+=(org.gnome.desktop.interface) ;;
    esac
    for schema in org.gnome.desktop.interface org.cinnamon.desktop.interface \
        org.mate.interface; do
        [[ " ${schemas[*]-} " == *" $schema "* ]] || schemas+=("$schema")
    done

    for schema in "${schemas[@]}"; do
        value=$(gsettings get "$schema" icon-theme 2>/dev/null) || continue
        value=${value//\'/}
        [[ -n $value ]] && printf '%s\n' "$value"
    done
}

# KDE keeps the theme in kdeglobals and ships two readers for it.
_kde_theme() {
    local reader value
    for reader in kreadconfig6 kreadconfig5; do
        command -v "$reader" >/dev/null || continue
        value=$("$reader" --group Icons --key Theme 2>/dev/null)
        [[ -n $value ]] && {
            printf '%s\n' "$value"
            return
        }
    done
    _ini_value "${XDG_CONFIG_HOME:-$HOME/.config}/kdeglobals" Theme Icons
}

# The theme names to try, one per line, best first.
_icon_candidate_themes() {
    local config=${XDG_CONFIG_HOME:-$HOME/.config}
    local de=${XDG_CURRENT_DESKTOP:-}
    [[ -n ${ICON_THEME-} ]] && printf '%s\n' "$ICON_THEME"
    case $de in
        *KDE* | *Plasma*) _kde_theme ;;
        *XFCE*) xfconf-query -c xsettings -p /Net/IconThemeName 2>/dev/null ;;
        *LXQt*) _ini_value "$config/lxqt/lxqt.conf" icon_theme General ;;
        *LXDE*)
            _ini_value "$config/lxsession/LXDE/desktop.conf" sNet/IconThemeName GTK
            ;;
    esac
    _gsettings_themes "$de"
    _ini_value "$config/gtk-4.0/settings.ini" gtk-icon-theme-name
    _ini_value "$config/gtk-3.0/settings.ini" gtk-icon-theme-name
}

# The themes a theme's index.theme declares it inherits.
_icon_inherits() { # theme
    local base
    for base in "${_icon_bases[@]}"; do
        [[ -f $base/$1/index.theme ]] || continue
        sed -n 's/^Inherits=//p' "$base/$1/index.theme" |
            head -1 | tr -d ' ' | tr ',' '\n'
        return
    done
}

_icon_add_theme() {
    local theme=$1 inherited
    [[ -n $theme ]] || return
    [[ " ${_icon_themes[*]-} " == *" $theme "* ]] && return
    _icon_themes+=("$theme")
    for inherited in $(_icon_inherits "$theme"); do
        _icon_theme_installed "$inherited" && _icon_add_theme "$inherited"
    done
}

# Whether any icon base has a directory for the theme.
_icon_theme_installed() { # theme
    local base
    for base in "${_icon_bases[@]}"; do
        [[ -d $base/$1 ]] && return 0
    done
    return 1
}

# Compute the directory bases and the theme chain once per process.
_icon_setup() {
    [[ ${#_icon_themes[@]} -gt 0 ]] && return
    local base dir saved_ifs=$IFS
    for dir in "$HOME/.icons" "${XDG_DATA_HOME:-$HOME/.local/share}/icons"; do
        [[ -d $dir ]] && _icon_bases+=("$dir")
    done
    IFS=:
    for base in ${XDG_DATA_DIRS:-/usr/local/share:/usr/share}; do
        [[ -d $base/icons ]] && _icon_bases+=("$base/icons")
    done
    IFS=$saved_ifs

    # Only one theme is the desktop's: the first configured name that is
    # actually installed. Others come from lower-priority sources (a GTK key
    # while running another desktop), and must not shadow it.
    local theme=""
    while IFS= read -r candidate; do
        if _icon_theme_installed "$candidate"; then
            theme=$candidate
            break
        fi
    done < <(_icon_candidate_themes)
    _icon_add_theme "$theme"
    _icon_add_theme hicolor
}

# Set REPLY to the file for an `Icon=` value. An absolute path is used as is; a
# name is searched in the theme chain, scalables before rasters. Returns 1 when
# the icon is not installed, leaving REPLY empty.
resolve_icon() { # icon
    REPLY=""
    [[ -n $1 ]] || return 1
    [[ -f $1 ]] && {
        REPLY=$1
        return 0
    }
    _icon_setup

    # `foo-symbolic` is the monochrome twin of `foo`; the plain one is prettier.
    local names=("$1")
    [[ $1 == *-symbolic ]] && names=("${1%-symbolic}" "$1")

    local name theme base dir size file
    for name in "${names[@]}"; do
        for theme in "${_icon_themes[@]}"; do
            for base in "${_icon_bases[@]}"; do
                dir=$base/$theme
                # Themes order the size and the category differently, so both
                # `<size>/<category>/` and `<category>/<size>/` are searched at
                # each size, scalables first.
                for size in scalable 512x512 256x256 128x128 96x96 64x64 48x48 \
                    32x32 24x24 22x22 16x16; do
                    for file in "$dir/$size"/*/"$name".{svg,png,xpm} \
                        "$dir"/*/"$size"/"$name".{svg,png,xpm}; do
                        [[ -f $file ]] && {
                            REPLY=$file
                            return 0
                        }
                    done
                done
            done
        done
        # Un-sized icons sit in a category directory or in the theme root.
        for base in "${_icon_bases[@]}" /usr/share/pixmaps; do
            for file in "$base/$theme"/*/"$name".{svg,png,xpm} \
                "$base/$theme"/"$name".{svg,png,xpm} \
                "$base"/"$name".{svg,png,xpm}; do
                [[ -f $file ]] && {
                    REPLY=$file
                    return 0
                }
            done
        done
    done
    return 1
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
    status=0
    for icon in "$@"; do
        if resolve_icon "$icon"; then
            printf '%s\n' "$REPLY"
        else
            printf '%s: not found\n' "$icon" >&2
            status=1
        fi
    done
    exit "$status"
fi
