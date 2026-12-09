#!/usr/bin/env bash
# Vignettes des services pour le sous-menu : photographiées dans le jeu
# (défilé des services, sans HUD), recadrées en 160 px, assemblées en
# atlas de 8 colonnes. Sortie : crates/render/assets/ui/services.jpg (+ .txt).
# Prérequis : city-viewer compilé en release.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../.."
viewer="$root/target/release/city-viewer"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
(cd "$work" && CITYMAYOR_HOUR=11 CITYMAYOR_TOUR=1 CITYMAYOR_SERVICES=1 CITYMAYOR_DISABLE=hud "$viewer" >/dev/null 2>&1)
mkdir -p "$work/crop"
for f in "$work"/citymayor-tour-*.png; do
  slug="$(basename "$f" .png | sed -E 's/^citymayor-tour-[0-9]+-//')"
  magick "$f" -gravity center -crop 620x620+0+20 +repage -resize 160x160 "$work/crop/$slug.png"
done
(cd "$work/crop" && ls *.png | sort) > "$work/list.txt"
(cd "$work/crop" && magick montage $(cat "$work/list.txt") -background none -tile 8x -geometry 160x160+0+0 PNG24:"$work/atlas.png")
magick "$work/atlas.png" -quality 86 "$root/crates/render/assets/ui/services.jpg"
sed 's/\.png$//' "$work/list.txt" > "$root/crates/render/assets/ui/services.txt"
echo "$(wc -l < "$work/list.txt") vignettes"
