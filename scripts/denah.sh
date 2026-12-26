#!/usr/bin/env bash
# Membuat denah siang dan malam dari gambar asli di konsep-uiux-workspace-gpui.html.
#   scripts/denah.sh [folder tujuan]        bawaannya assets/office
# Hanya cahaya dan warnanya yang berubah. Susunannya tetap, sehingga koordinat di studio.json tetap berlaku.
# Memerlukan ImageMagick 7 dan cwebp. Tidak dijalankan saat build.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-assets/office}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

python3 -I - "$work/asli.webp" <<'PY'
import base64, hashlib, re, sys
ASLI = "3fc63f53be4ff5c7123a183ee4223ec2e7496d314efec0bf3b3fefc7edfed1bd"
page = open("konsep-uiux-workspace-gpui.html", encoding="utf-8").read()
for found in re.findall(r"data:image/webp;base64,([A-Za-z0-9+/=]+)", page):
    image = base64.b64decode(found)
    if hashlib.sha256(image).hexdigest() == ASLI:
        open(sys.argv[1], "wb").write(image)
        break
else:
    sys.exit("GAGAL: gambar denah asli tidak ditemukan")
PY
magick "$work/asli.webp" -depth 8 "$work/asli.png"

# mask <nama> <blur> <perintah gambar>: topeng hitam putih. Dihitung seperempat ukuran bila bauran lebarnya cukup.
mask() {
  local scale=1
  if [ "$2" -ge 12 ]; then scale=4; fi
  magick -size 1672x941 xc:black -fill white -stroke none -draw "$3" -resize "$((100 / scale))%" \
    -blur "0x$(($2 / scale))" -resize '1672x941!' -depth 8 "$work/$1.png"
}
# light <nama> <topeng> <warna>: cahaya berwarna untuk dijumlahkan ke peta cahaya.
light() {
  magick "$work/$2.png" +level-colors "black,$3" -depth 8 "$work/$1.png"
}

# Jendela: kiri, atas, kanan, bawah.
windows=("90 60 202 122" "344 60 456 122" "655 60 736 122" "796 60 877 122" "937 60 1018 122"
  "1216 60 1328 122" "1469 60 1582 122" "90 588 202 644" "592 588 702 632")
panes="" shafts=""
for window in "${windows[@]}"; do
  read -r left top right bottom <<<"$window"
  panes+="rectangle $left,$top $right,$bottom "
  shafts+="polygon $((left + 26)),$((bottom + 48)) $((right + 26)),$((bottom + 48)) "
  shafts+="$((right + 112)),$((bottom + 250)) $((left + 92)),$((bottom + 250)) "
done
rooms="rectangle 34,166 484,398 rectangle 196,398 332,440 rectangle 601,166 1070,398 rectangle 766,398 906,440
  rectangle 1189,166 1639,398 rectangle 1338,398 1475,440 rectangle 34,684 738,908"
screens="rectangle 324,124 368,152 rectangle 382,128 418,154 rectangle 141,299 173,317 rectangle 48,230 55,288
  polygon 716,122 760,114 763,146 719,154 polygon 772,114 816,124 813,154 769,146
  polygon 859,122 903,114 906,146 862,154 polygon 915,114 959,124 956,154 912,146
  polygon 683,274 727,266 730,298 686,306 polygon 738,266 782,274 779,306 735,298
  polygon 889,274 933,266 936,298 892,306 polygon 944,266 988,274 985,306 941,298
  rectangle 1283,137 1305,161 rectangle 1313,137 1343,161 rectangle 1351,137 1374,161
  polygon 1455,126 1478,118 1478,148 1455,156 rectangle 1492,116 1538,148 polygon 1551,128 1572,136 1572,166 1551,156
  polygon 1461,282 1484,274 1484,304 1461,312 rectangle 1498,268 1545,302 polygon 1555,274 1579,284 1579,314 1555,304
  polygon 1202,248 1222,236 1222,262 1202,276 polygon 1201,296 1215,310 1215,334 1201,322
  polygon 498,746 512,756 512,774 498,768"

mask jendela 1 "$panes" &
mask ruang 1 "$rooms" &
mask sinar-luas 7 "$shafts" &
mask pijar 28 "$panes" &
# Bayangan di kaki dinding, dan di bawah dinding depan tiap ruang.
mask bayangan 8 "rectangle 33,166 484,180 rectangle 600,166 1071,180 rectangle 1188,166 1640,180
  rectangle 33,166 43,400 rectangle 600,166 610,400 rectangle 1188,166 1198,400
  rectangle 33,472 194,486 rectangle 333,472 496,486 rectangle 589,472 764,486 rectangle 908,472 1083,486
  rectangle 1177,472 1336,486 rectangle 1477,472 1640,486 rectangle 496,170 508,472 rectangle 1083,170 1095,472
  rectangle 33,682 740,694 rectangle 33,682 43,909 rectangle 934,676 1080,688 rectangle 1220,676 1640,688
  rectangle 750,560 762,909 rectangle 934,676 944,909" &
mask layar 1 "$screens" &
mask cahaya-layar 24 "$screens" &
wait
mask proyektor 40 "rectangle 334,590 464,656" &
mask mesin 24 "rectangle 1528,612 1570,672" &
mask lampu-meja 24 "circle 446,290 446,312" &
mask papan 1 "roundrectangle 197,478 329,518 6,6 roundrectangle 780,478 892,518 6,6
  roundrectangle 1360,478 1452,518 6,6 roundrectangle 588,854 717,894 6,6 roundrectangle 953,854 1152,894 6,6" &
# Lampu gantung: lingkaran cahaya di lantai tiap ruang dan sepanjang lorong.
mask lampu 48 "ellipse 262,262 170,125 0,360 ellipse 836,262 185,125 0,360 ellipse 1408,262 170,125 0,360
  ellipse 395,775 225,95 0,360 ellipse 1366,735 190,95 0,360 ellipse 1060,790 80,70 0,360" &
mask lorong 40 "ellipse 836,640 60,55 0,360 ellipse 836,830 60,55 0,360 ellipse 543,522 80,36 0,360
  ellipse 1130,522 80,36 0,360 ellipse 263,522 80,30 0,360 ellipse 1407,522 80,30 0,360 ellipse 836,522 80,36 0,360" &
wait
magick "$work/sinar-luas.png" "$work/ruang.png" -compose multiply -composite -depth 8 "$work/sinar.png"
magick "$work/bayangan.png" -negate +level-colors "#8f8ab8,white" -depth 8 "$work/teduh.png"

# Siang. Nilai tengah peta cahaya berarti gambarnya tidak berubah.
light siang-sinar sinar "#2a230f"
light siang-pijar pijar "#1c180d"
light siang-layar cahaya-layar "#08101c"
light siang-meja lampu-meja "#30240c"
magick -size 1672x941 radial-gradient:"#7e7b80"-"#66647a" \
  "$work/siang-sinar.png" -compose plus -composite "$work/siang-pijar.png" -compose plus -composite \
  "$work/siang-layar.png" -compose plus -composite "$work/siang-meja.png" -compose plus -composite \
  "$work/teduh.png" -compose multiply -composite -depth 8 "$work/cahaya-siang.png"
magick "$work/asli.png" -modulate 100,110 "$work/cahaya-siang.png" -compose multiply -composite \
  -evaluate multiply 2 -depth 8 "$work/siang.png" &

# Malam. Ruangannya hanya diterangi sisa cahaya biru, lampu, dan layar. Kacanya menjadi langit.
light malam-lampu lampu "#c4915a"
light malam-lorong lorong "#6a4a2c"
light malam-layar cahaya-layar "#3c78b4"
light malam-proyektor proyektor "#4a5a80"
light malam-mesin mesin "#4aa0b4"
light malam-meja lampu-meja "#c89650"
magick -size 1672x941 xc:"#474f8c" \
  "$work/malam-lampu.png" -compose plus -composite "$work/malam-lorong.png" -compose plus -composite \
  "$work/malam-layar.png" -compose plus -composite "$work/malam-proyektor.png" -compose plus -composite \
  "$work/malam-mesin.png" -compose plus -composite "$work/malam-meja.png" -compose plus -composite \
  "$work/teduh.png" -compose multiply -composite \
  \( "$work/layar.png" "$work/papan.png" -compose lighten -composite \) -compose lighten -composite \
  -depth 8 "$work/cahaya-malam.png"
magick "$work/asli.png" -fuzz 24% -fill white -opaque "#fdf2bf" -fill black +opaque white \
  "$work/jendela.png" -compose multiply -composite -blur 0x0.6 "$work/kaca.png"
magick -size 1672x941 xc:black \( -size 1672x130 gradient:"#0c1238"-"#3d4b92" \) -geometry +0+0 -compose over -composite \
  \( -size 1672x120 gradient:"#0c1238"-"#3d4b92" \) -geometry +0+540 -composite -fill "#cfd8ff" \
  -draw "point 108,72 point 131,84 point 176,70 point 190,96 point 362,78 point 402,68 point 441,88 point 672,74
    point 712,90 point 812,82 point 858,70 point 955,76 point 1004,92 point 1232,70 point 1262,88 point 1312,76
    point 1488,84 point 1530,70 point 1566,92 point 112,600 point 168,610 point 614,602 point 680,596" \
  -draw "circle 1296,80 1296,87" "$work/langit.png"
magick "$work/langit.png" "$work/kaca.png" -alpha off -compose copy-opacity -composite "$work/langit-kaca.png"
light malam-pendar cahaya-layar "#0a2440"
magick "$work/asli.png" -modulate 100,112 "$work/cahaya-malam.png" -compose multiply -composite \
  "$work/langit-kaca.png" -compose over -composite "$work/malam-pendar.png" -compose screen -composite \
  -depth 8 "$work/malam.png" &
wait

mkdir -p "$out"
for time in siang malam; do
  cwebp -quiet -preset drawing -q 88 -m 6 -sharp_yuv -metadata none "$work/$time.png" -o "$out/studio-$time.webp"
done
wc -c "$out"/studio-*.webp
