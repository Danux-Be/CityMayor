#!/usr/bin/env bash
# Régénère la musique et les ambiances du jeu (Ogg Vorbis) depuis
# `compose_audio.py`. Demande python3 (numpy, scipy) et ffmpeg (libvorbis).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="${here}/../../crates/render/assets/audio"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT
python3 "${here}/compose_audio.py" "${work}"
mkdir -p "${out}"
for wav in "${work}"/*.wav; do
    name="$(basename "${wav}" .wav)"
    quality=3
    [[ "${name}" == ambience_* ]] && quality=2
    ffmpeg -hide_banner -loglevel error -y -i "${wav}" -c:a libvorbis -q:a "${quality}" "${out}/${name}.ogg"
done
ls -la "${out}"
