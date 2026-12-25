#!/usr/bin/env bash
# Removes Daemon. With --purge, it also removes models, settings and memories
# without asking.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
# shellcheck source=scripts/locations.sh
source scripts/locations.sh

purge=false
case "${1:-}" in
"") ;;
--purge) purge=true ;;
*)
    echo "Uso: $0 [--purge]" >&2
    exit 1
    ;;
esac

systemctl --user disable --now --quiet daemond.service 2>/dev/null || true
systemctl --user stop daemon-orb.service 2>/dev/null || true
rm -f "$UNITS/daemond.service" "$UNITS/daemon-orb.service"
systemctl --user daemon-reload
systemctl --user reset-failed daemond.service daemon-orb.service 2>/dev/null || true
rm -f "$BIN/daemond" "$BIN/daemon-orb" "$DESKTOP" "$ICON"
if [[ -n "${XDG_RUNTIME_DIR:-}" ]]; then
    rm -rf "$XDG_RUNTIME_DIR/daemon"
fi
if grep -qs Daemon "$LAUNCHER/desktop-entries"; then
    rm -f "$LAUNCHER/desktop-entries" "$LAUNCHER/plugin.ron"
    rmdir --ignore-fail-on-non-empty "$LAUNCHER"
fi
refresh_icons
echo "Daemon removido."

if [[ -d "$DATA" || -d "$CONFIG" ]]; then
    if ! $purge && [[ -t 0 ]]; then
        echo "Ainda existem memórias, registro de ações, modelos de voz e configuração:"
        du -sh "$DATA" "$CONFIG" 2>/dev/null || true
        read -rp "Apagar tudo, sem volta? [s/N] " answer
        [[ "$answer" == [sS]* ]] && purge=true
    fi
    if $purge; then
        rm -rf "$DATA" "$CONFIG"
        echo "Dados apagados."
    else
        echo "Dados mantidos em $DATA e $CONFIG."
    fi
fi

echo "A IA do Ollama não foi removida. Para apagá-la: ollama rm qwen3:4b-instruct"
