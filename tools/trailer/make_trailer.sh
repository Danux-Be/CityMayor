#!/usr/bin/env bash
# Bande-annonce de CityMayor : enregistre les images (mode CITYMAYOR_TRAILER
# du viewer, 30 i/s à temps fixe), compose la musique, puis monte la vidéo.
#   tools/trailer/make_trailer.sh 0.0.3
set -euo pipefail
version="${1:?version, par exemple 0.0.3}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/target/trailer"
mkdir -p "$out/frames"
rm -f "$out"/frames/*.png
cargo build --release -p citymayor-app --features viewer --bin city-viewer
(cd "$out" && CITYMAYOR_TRAILER="$out/frames" "$root/target/release/city-viewer")
python3 -I "$root/tools/trailer/compose_music.py" "$out/music.wav"
frames=$(ls "$out/frames" | wc -l)
duration=$(python3 -c "print(round($frames / 30, 2))")
bold=/usr/share/fonts/noto/NotoSans-Bold.ttf
regular=/usr/share/fonts/noto/NotoSans-Regular.ttf
cd "$out"
printf 'CityMayor' > t1.txt
printf 'Build the city, run its services, move its people and goods' > t2.txt
printf 'CityMayor %s' "$version" > t3.txt
printf 'Buses, trams, trains, metro, ferries, planes and freight' > t4.txt
printf 'github.com/Danux-Be/CityMayor' > t5.txt
end_titles=$(python3 -c "print(round($duration - 7, 2))")
in_titles='if(lt(t\,0.8)\,0\,if(lt(t\,1.6)\,(t-0.8)/0.8\,if(lt(t\,4.2)\,1\,if(lt(t\,5.0)\,(5.0-t)/0.8\,0))))'
out_titles="if(lt(t\,${end_titles})\,0\,if(lt(t\,${end_titles}+1)\,(t-${end_titles})\,1))"
shadow='shadowcolor=black@0.65:shadowx=3:shadowy=3'
# Le HUD (barre du haut, outils du bas) est rogné, puis l'image remise en 1080p.
cat > graph.txt <<EOF
[0:v]crop=1600:900:160:52,scale=1920:1080:flags=lanczos,fade=t=in:st=0:d=0.8,
drawtext=fontfile=${bold}:textfile=t1.txt:fontsize=128:fontcolor=white:alpha=${in_titles}:x=(w-text_w)/2:y=(h-text_h)/2-50:${shadow},
drawtext=fontfile=${regular}:textfile=t2.txt:fontsize=40:fontcolor=white:alpha=${in_titles}:x=(w-text_w)/2:y=h/2+60:${shadow},
drawtext=fontfile=${bold}:textfile=t3.txt:fontsize=110:fontcolor=white:alpha=${out_titles}:x=(w-text_w)/2:y=(h-text_h)/2-60:${shadow},
drawtext=fontfile=${regular}:textfile=t4.txt:fontsize=40:fontcolor=white:alpha=${out_titles}:x=(w-text_w)/2:y=h/2+40:${shadow},
drawtext=fontfile=${regular}:textfile=t5.txt:fontsize=34:fontcolor=white:alpha=${out_titles}:x=(w-text_w)/2:y=h/2+100:${shadow},
fade=t=out:st=$(python3 -c "print($duration - 1.2)"):d=1.2[v];
[1:a]atrim=0:${duration},afade=t=out:st=$(python3 -c "print($duration - 3)"):d=3[a]
EOF
ffmpeg -hide_banner -loglevel error -y -framerate 30 -i frames/%05d.png -i music.wav -/filter_complex graph.txt \
  -map "[v]" -map "[a]" -c:v libx264 -preset slow -crf 20 -pix_fmt yuv420p -c:a aac -b:a 192k -movflags +faststart \
  "CityMayor-${version}-trailer.mp4"
echo "$out/CityMayor-${version}-trailer.mp4"
