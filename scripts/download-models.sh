#!/usr/bin/env bash
set -euo pipefail

readonly KOKORO="https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231"
readonly POCKET="https://huggingface.co/marcosremar2/pocket-tts-erinome-pt/resolve/ac153f972d18f60c4c13e445bc955ea66ea9eb94/onnx"
readonly SUPERTONIC="https://huggingface.co/Supertone/supertonic-3/resolve/3cadd1ee6394adea1bd021217a0e650ede09a323"
readonly WHISPER="https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1"
readonly SILERO="https://raw.githubusercontent.com/snakers4/silero-vad/v6.3/src/silero_vad/data"
readonly SPEAKER="https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models"
readonly MODELS="${XDG_DATA_HOME:-$HOME/.local/share}/daemon/models"

light=false
case "${1:-}" in
    "") ;;
    --light) light=true ;;
    *)
        echo "uso: $0 [--light]" >&2
        exit 2
        ;;
esac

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
start() {
    fetch "$1" "$2" "$MODELS/$3" &
    pids+=("$!")
}

while read -r sha256 file; do
    start "$sha256" "$POCKET/$file" "pocket/$file"
done <<'POCKET_FILES'
3419f70cf742a92253a80b5eda4a49016c23493a0383af1458b0e6f19486e71e flow_lm.onnx
ab0ce7ffc3076c45f8dae7b2723a7588a9f0744ad7331a8c5b787db07160bf5d mimi_decoder.onnx
b33e269f7f042a763080d71ba087d74d2f6759674b238a723c028e436b1a25ab tokenizer.json
482d3c97ee187ccb60a23f3555b9a2d5562083926a0afed608b81b475e087213 voice.bin
POCKET_FILES

while read -r sha256 remote local; do
    start "$sha256" "$SUPERTONIC/$remote" "supertonic/$local"
done <<'FILES'
c3eb91414d5ff8a7a239b7fe9e34e7e2bf8a8140d8375ffb14718b1c639325db onnx/duration_predictor.onnx duration_predictor.onnx
c7befd5ea8c3119769e8a6c1486c4edc6a3bc8365c67621c881bbb774b9902ff onnx/text_encoder.onnx text_encoder.onnx
883ac868ea0275ef0e991524dc64f16b3c0376efd7c320af6b53f5b780d7c61c onnx/vector_estimator.onnx vector_estimator.onnx
085de76dd8e8d5836d6ca66826601f615939218f90e519f70ee8a36ed2a4c4ba onnx/vocoder.onnx vocoder.onnx
42078d3aef1cd43ab43021f3c54f47d2d75ceb4e75f627f118890128b06a0d09 onnx/tts.json tts.json
9bf7346e43883a81f8645c81224f786d43c5b57f3641f6e7671a7d6c493cb24f onnx/unicode_indexer.json unicode_indexer.json
bbdec6ee00231c2c742ad05483df5334cab3b52fda3ba38e6a07059c4563dbc2 voice_styles/F1.json voices/F1.json
7c722c6a72707b1a77f035d67f0d1351ba187738e06f7683e8c72b1df3477fc6 voice_styles/F2.json voices/F2.json
12f6ef2573baa2defa1128069cb59f203e3ab67c92af77b42df8a0e3a2f7c6ab voice_styles/F3.json voices/F3.json
c2fa764c1225a76dfc3e2c73e8aa4f70d9ee48793860eb34c295fff01c2e032b voice_styles/F4.json voices/F4.json
45966e73316415626cf41a7d1c6f3b4c70dbc1ba2bee5c1978ef0ce33244fc8d voice_styles/F5.json voices/F5.json
FILES

start 8fbea51ea711f2af382e88c833d9e288c6dc82ce5e98421ea61c058ce21a34cb "$KOKORO/onnx/model.onnx" kokoro/model.onnx
while read -r sha256 voice; do
    start "$sha256" "$KOKORO/voices/$voice.bin" "kokoro/voices/$voice.bin"
done <<'VOICES'
3da7b5b2d91847ebf5646f57631af6ececae3c29a89cd300f06edf9aa6cfe9ee pf_dora
d583ccff3cdca2f7fae535cb998ac07e9fcb90f09737b9a41fa2734ec44a8f0b af_heart
f66ec66bd295acb18372e37008533a9a3228483ccd294e7538d5d9294ac9a532 ef_dora
409b69248798fcdc2542330c76953d230710f19b057e59cb82fdc3c4cf71265c if_sara
0175c753f59c54e7fd5a995bedef0c5ff2fb67e0043dd3dcb2ae74ec2acbeb2a pm_alex
8b012db3185778afe2e45a62cbad69db73021774fe68dda634bcc748a982eede pm_santa
1d1f21dd8da39c30705cd4c75d039d265e9bc4a2a93ed09bc9e1b1225eb95ba1 am_michael
27809e9eafdcbcfff90a3016c697568676531de2a2c39cee29c96c7bd6b83e95 em_alex
bc578e510d52a96d6940d46f12e96d7b3df00905dbea075113226d100e6e1ab0 im_nicola
VOICES

start 60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe "$WHISPER/ggml-base.bin" whisper/ggml-base.bin
if [[ "$light" == true ]]; then
    start ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb "$WHISPER/ggml-small-q5_1.bin" whisper/ggml-small-q5_1.bin
else
    start 394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2 "$WHISPER/ggml-large-v3-turbo-q5_0.bin" whisper/ggml-large-v3-turbo-q5_0.bin
fi
start f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31 "$SILERO/silero_vad.onnx" silero/silero_vad.onnx
start 53cab20ba8f2eb2f6e2d89ecc18e88ef3222169b61b4419cbc13666744a4574b "$SPEAKER/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx" speaker/campplus.onnx

for pid in "${pids[@]}"; do
    wait "$pid"
done
echo "Modelos em $MODELS"
