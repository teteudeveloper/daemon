#!/usr/bin/env bash
# Installs Daemon for the current user, without root. Safe to run again: it
# also updates an existing installation.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
# shellcheck source=scripts/locations.sh
source scripts/locations.sh

if ((EUID == 0)); then
    echo "erro: execute sem sudo; o Daemon é instalado só para o seu usuário" >&2
    exit 1
fi

missing=()
needs() {
    command -v "$1" >/dev/null || missing+=("$1")
}
# To compile.
for program in cargo cmake clang glslc pkg-config curl; do needs "$program"; done
# To run.
for program in espeak-ng pipewire pw-record wpctl gio setpriv systemd-run notify-send xdg-open; do
    needs "$program"
done
if ((${#missing[@]})); then
    echo "Faltam programas: ${missing[*]}" >&2
    if command -v pacman >/dev/null; then
        echo "Instale com:" >&2
        echo "  sudo pacman -S --needed rustup espeak-ng cmake clang pkgconf curl vulkan-headers vulkan-icd-loader spirv-headers shaderc pipewire-audio wireplumber glib2 libnotify xdg-utils" >&2
        echo "  rustup default stable" >&2
    fi
    exit 1
fi

echo "==> Compilando (a primeira vez leva vários minutos)"
# Whisper uses a lot of memory to compile, so not every core is used.
memory="$(awk '/^MemAvailable/ { print int($2 / 1024 / 1024) }' /proc/meminfo)"
jobs=$((memory > 1 ? memory : 1))
((jobs > $(nproc))) && jobs="$(nproc)"
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$jobs}" \
    cargo build --release --locked --package daemond --package daemon-orb

echo "==> Verificando os modelos de voz (cerca de 1 GB na primeira vez)"
./scripts/download-models.sh

echo "==> Verificando a configuração"
target/release/daemond check-config

echo "==> Instalando"
install -Dm755 -t "$BIN" target/release/daemond target/release/daemon-orb
install -Dm644 -t "$UNITS" packaging/daemond.service packaging/daemon-orb.service
install -Dm644 packaging/daemon.svg "$ICON"
mkdir -p "$(dirname "$DESKTOP")"
sed "s|@BIN@|$BIN|" packaging/daemon.desktop >"$DESKTOP"
refresh_icons
# Only where COSMIC has the same plugin, and never over one the user made.
if [[ -x "$COSMIC_LAUNCHER/desktop-entries" && -f "$COSMIC_LAUNCHER/plugin.ron" ]] &&
    { [[ ! -e "$LAUNCHER" ]] || grep -qs Daemon "$LAUNCHER/desktop-entries"; }; then
    install -Dm755 -t "$LAUNCHER" packaging/launcher/desktop-entries
    install -Dm644 -t "$LAUNCHER" "$COSMIC_LAUNCHER/plugin.ron"
fi

model="$(sed -n '/^\[llm\]/,/^\[/s/^model *= *"\([^"]*\)".*/\1/p' config/daemon.toml)"
if ! command -v ollama >/dev/null || ! ollama list >/dev/null 2>&1; then
    echo "aviso: o Ollama não está em execução. Os comandos diretos funcionam sem ele;"
    echo "       para conversar, inicie-o e execute: ollama pull $model"
elif ! ollama show "$model" >/dev/null 2>&1; then
    echo "==> Baixando a IA $model (cerca de 2,5 GB)"
    ollama pull "$model"
fi

echo "==> Iniciando"
systemctl --user daemon-reload
systemctl --user enable --quiet daemond.service
systemctl --user reset-failed daemond.service daemon-orb.service 2>/dev/null || true
if ! systemctl --user restart daemond.service; then
    echo "erro: o serviço não iniciou; veja: journalctl --user -u daemond" >&2
    exit 1
fi

cat <<END

Pronto. O Daemon está aberto e vai iniciar junto com a sua sessão.
  Abrir:         procure "Daemon" no menu de aplicativos
  Configuração:  $CONFIG/daemon.toml (opcional; veja config/daemon.toml)
  Registros:     journalctl --user -u daemond
  Remover:       ./scripts/uninstall.sh
END
