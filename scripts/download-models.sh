#!/usr/bin/env bash
# Downloads the models Daemon uses and checks the integrity of each file.
# Safe to run again: intact files are not downloaded twice.
set -euo pipefail

readonly KOKORO="https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231"
readonly MODELS="${XDG_DATA_HOME:-$HOME/.local/share}/daemon/models"

is_intact() {
    [[ -f "$2" ]] && echo "$1  $2" | sha256sum --check --status
}

fetch() {
    local sha256="$1" url="$2" target="$3"
    if is_intact "$sha256" "$target"; then
        echo "ok      ${target##*/}"
        return
    fi
    mkdir -p "$(dirname "$target")"
    curl --fail --location --silent --show-error --retry 3 --output "$target.part" "$url"
    if ! is_intact "$sha256" "$target.part"; then
        rm -f "$target.part"
        echo "erro: ${target##*/} chegou corrompido" >&2
        return 1
    fi
    mv "$target.part" "$target"
    echo "baixado ${target##*/}"
}

pids=()
while read -r sha256 source name; do
    fetch "$sha256" "$KOKORO/$source" "$MODELS/kokoro/$name" &
    pids+=("$!")
done <<'FILES'
8fbea51ea711f2af382e88c833d9e288c6dc82ce5e98421ea61c058ce21a34cb onnx/model.onnx model.onnx
0175c753f59c54e7fd5a995bedef0c5ff2fb67e0043dd3dcb2ae74ec2acbeb2a voices/pm_alex.bin voices/pm_alex.bin
8b012db3185778afe2e45a62cbad69db73021774fe68dda634bcc748a982eede voices/pm_santa.bin voices/pm_santa.bin
1d1f21dd8da39c30705cd4c75d039d265e9bc4a2a93ed09bc9e1b1225eb95ba1 voices/am_michael.bin voices/am_michael.bin
27809e9eafdcbcfff90a3016c697568676531de2a2c39cee29c96c7bd6b83e95 voices/em_alex.bin voices/em_alex.bin
bc578e510d52a96d6940d46f12e96d7b3df00905dbea075113226d100e6e1ab0 voices/im_nicola.bin voices/im_nicola.bin
FILES

for pid in "${pids[@]}"; do
    wait "$pid"
done
echo "Modelos em $MODELS"
