#!/usr/bin/env bash
# Atlas des icônes de l'interface : cases de 96 px, 10 par ligne, blanc sur
# transparent (teinté par l'interface). Sortie : crates/render/assets/ui/icons.png
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../.."
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
python3 "$here/make_icons.py" "$work/svg"
mkdir -p "$work/png"
for f in "$work"/svg/*.svg; do
  # 84 px de dessin centrés dans 96 : marge pour l'anticrénelage.
  rsvg-convert -w 84 -h 84 "$f" -o "$work/png/tmp.png"
  magick "$work/png/tmp.png" -background none -gravity center -extent 96x96 "$work/png/$(basename "${f%.svg}").png"
done
rm "$work/png/tmp.png"
magick montage "$work"/png/*.png -background none -tile 10x -geometry 96x96+0+0 PNG32:"$root/crates/render/assets/ui/icons.png"
cp "$work/svg/names.txt" "$root/crates/render/assets/ui/icons.txt"
echo "atlas : $(magick identify -format '%wx%h' "$root/crates/render/assets/ui/icons.png")"
