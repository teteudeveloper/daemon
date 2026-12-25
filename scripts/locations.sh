# Where everything is installed. Used by install.sh and uninstall.sh.
# shellcheck shell=bash disable=SC2034

readonly SHARE="${XDG_DATA_HOME:-$HOME/.local/share}"
# The units look for the programs here.
readonly BIN="$HOME/.local/bin"
readonly UNITS="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
readonly DESKTOP="$SHARE/applications/daemon.desktop"
readonly ICON="$SHARE/icons/hicolor/scalable/apps/daemon.svg"
readonly CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}/daemon"
readonly DATA="$SHARE/daemon"

# Takes the place of the plugin of COSMIC that lists the applications.
readonly LAUNCHER="$HOME/.local/share/pop-launcher/plugins/desktop_entries"
readonly COSMIC_LAUNCHER="/usr/lib/pop-launcher/plugins/desktop_entries"

# Only when there is already a cache: a new one would be left behind.
refresh_icons() {
    if [[ -f "$SHARE/icons/hicolor/icon-theme.cache" ]]; then
        gtk-update-icon-cache -qtf "$SHARE/icons/hicolor" 2>/dev/null || true
    fi
}
