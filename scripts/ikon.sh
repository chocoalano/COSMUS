#!/usr/bin/env bash
# Membuat ikon aplikasi untuk tiga platform dari assets/app/cosmus.svg.
# Memerlukan macOS (sips, iconutil) dan ImageMagick 7. Tidak dijalankan saat build.
set -euo pipefail
cd "$(dirname "$0")/../assets/app"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/cosmus.iconset"

sips -s format png cosmus.svg --out "$work/1024.png" >/dev/null
for size in 16 32 64 128 256 512; do sips -z $size $size "$work/1024.png" --out "$work/$size.png" >/dev/null; done
for size in 16 32 128 256 512; do
  cp "$work/$size.png" "$work/cosmus.iconset/icon_${size}x$size.png"
  cp "$work/$((size * 2)).png" "$work/cosmus.iconset/icon_${size}x$size@2x.png"
done
iconutil --convert icns --output cosmus.icns "$work/cosmus.iconset"
# Di Windows dan Linux tidak ada tepi kosong seperti di macOS.
magick "$work/1024.png" -crop 844x844+90+90 +repage -resize 512x512 -strip cosmus.png
magick cosmus.png -define icon:auto-resize=256,128,64,48,32,16 cosmus.ico
ls -l cosmus.*
