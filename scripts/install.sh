#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
source scripts/locations.sh

if ((EUID == 0)); then
    echo "erro: execute sem sudo; o Daemon é instalado só para o seu usuário" >&2
    exit 1
fi

light=()
case "${1:-}" in
    "") ;;
    --light) light=(--light) ;;
    *)
        echo "uso: $0 [--light]" >&2
        exit 2
        ;;
esac

setting() {
    local file value
    for file in "$CONFIG/daemon.toml" config/daemon.toml; do
        [[ -f "$file" ]] || continue
        value="$(sed -n "/^\[$1\]/,/^\[/s/^$2 *= *\"\([^\"]*\)\".*/\1/p" "$file")"
        if [[ -n "$value" ]]; then
            echo "$value"
            return
        fi
    done
}

if ((${#light[@]} == 0)) && [[ "$(setting stt main_model)" == small-q5_1 ]]; then
    light=(--light)
fi

missing=()
needs() {
    command -v "$1" >/dev/null || missing+=("$1")
}
programs="target/release"
if [[ -x bin/daemond && -x bin/daemon-orb ]]; then
    programs="bin"
else
    for program in cargo cmake clang glslc pkg-config; do needs "$program"; done
fi
needs curl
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

if [[ "$programs" != bin ]]; then
    echo "==> Compilando (a primeira vez leva vários minutos)"
    memory="$(awk '/^MemAvailable/ { print int($2 / 1024 / 1024) }' /proc/meminfo)"
    jobs=$((memory > 1 ? memory : 1))
    ((jobs > $(nproc))) && jobs="$(nproc)"
    CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$jobs}" \
        cargo build --release --locked --package daemond --package daemon-orb
fi

echo "==> Verificando os modelos de voz (cerca de 1,8 GB na primeira vez)"
./scripts/download-models.sh "${light[@]}"

if [[ "${1:-}" == --light ]]; then
    echo "==> Escolhendo os modelos leves"
    "$programs/daemond" set stt.main_model small-q5_1
    "$programs/daemond" set llm.model qwen2.5:1.5b
fi

echo "==> Verificando a configuração"
"$programs/daemond" check-config

if [[ -t 0 && ! -e "$CONFIG/daemon.toml" ]]; then
    read -rp "Como o Daemon deve chamar você? Por exemplo, senhora Ana (Enter para pular): " title
    [[ -z "$title" ]] || "$programs/daemond" set assistant.address_user_as "$title"
fi

echo "==> Instalando"
install -Dm755 -t "$BIN" "$programs/daemond" "$programs/daemon-orb"
install -Dm644 -t "$UNITS" packaging/daemond.service packaging/daemon-orb.service
install -Dm644 packaging/daemon.svg "$ICON"
mkdir -p "$(dirname "$DESKTOP")"
sed "s|@BIN@|$BIN|" packaging/daemon.desktop >"$DESKTOP"
refresh_icons
if [[ -x "$COSMIC_LAUNCHER/desktop-entries" && -f "$COSMIC_LAUNCHER/plugin.ron" ]] &&
    { [[ ! -e "$LAUNCHER" ]] || grep -qs Daemon "$LAUNCHER/desktop-entries"; }; then
    install -Dm755 -t "$LAUNCHER" packaging/launcher/desktop-entries
    install -Dm644 -t "$LAUNCHER" "$COSMIC_LAUNCHER/plugin.ron"
fi

model="$(setting llm model)"
if ! command -v ollama >/dev/null || ! ollama list >/dev/null 2>&1; then
    echo "aviso: o Ollama não está em execução. Os comandos diretos funcionam sem ele;"
    echo "       para conversar, inicie-o e execute: ollama pull $model"
elif ! ollama show "$model" >/dev/null 2>&1; then
    echo "==> Baixando a IA $model (de 1 a 3,4 GB)"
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
  Configuração:  $CONFIG/daemon.toml (opcional; veja docs/configuration.md)
  Registros:     journalctl --user -u daemond
  Remover:       ./scripts/uninstall.sh
END
