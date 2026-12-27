#!/usr/bin/env bash
# Membangun dan menjalankan COSMUS versi pengembangan.
#
# Di macOS hasilnya dirakit menjadi target/debug/COSMUS.app, karena dua hal:
#   - Izin Aksesibilitas, Kalender, dan Pengingat diberikan kepada aplikasi, bukan kepada terminal yang membukanya.
#     macOS hanya melakukannya untuk bundel yang dibuka lewat `open`.
#   - Keychain mengingat izin menurut tanda tangan. Hasil `cargo build` ditandatangani ad-hoc, dan tanda tangan itu
#     berganti setiap build. Di sini dipakai sertifikat Apple Development milik Anda, jadi "Selalu Izinkan" cukup
#     dipilih satu kali.
#
# COSMUS_SIGN_IDENTITY memilih sertifikat bila ada lebih dari satu.
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
  echo "GAGAL: $1" >&2
  exit 1
}

cargo build --locked -p cosmus-guest-door
[ "$(uname)" = Darwin ] || exec cargo run --locked -p cosmus-desktop

app=$PWD/target/debug/COSMUS.app
program=$app/Contents/MacOS/cosmus
# Bundel yang sedang berjalan tidak boleh diganti di bawah prosesnya.
! pgrep -qxf "$program" || fail "COSMUS masih berjalan. Tutup dulu jendelanya"

identity=${COSMUS_SIGN_IDENTITY:-}
if [ -z "$identity" ]; then
  found=$(security find-identity -v -p codesigning | sed -n 's/^ *[0-9]*) \([0-9A-F]\{40\}\) "Apple Development.*/\1/p')
  [ -n "$found" ] || fail "tidak ada sertifikat Apple Development. Buat lewat Xcode, Settings, Accounts, Manage Certificates"
  [ "$(wc -l <<<"$found")" -eq 1 ] || fail "ada beberapa sertifikat. Pilih satu lewat COSMUS_SIGN_IDENTITY"
  identity=$found
fi

cargo build --locked -p cosmus-desktop
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp crates/desktop/macos/Info.plist "$app/Contents/Info.plist"
# -c membuat klon, sehingga binary-nya tidak memakan ruang disk dua kali.
cp -c target/debug/cosmus target/debug/cosmus-mcp "$app/Contents/MacOS/"
codesign --force --sign "$identity" --identifier id.cosmus.pengembangan.mcp "$app/Contents/MacOS/cosmus-mcp"
codesign --force --sign "$identity" "$app"
# Syarat yang memuat cdhash hanya cocok dengan satu build ini saja.
if codesign -d -r- "$app" 2>&1 | grep -q cdhash; then
  fail "tanda tangannya masih ad-hoc, jadi izin Keychain dan perangkat tidak akan bertahan"
fi
[ "${1:-}" != --tanpa-jalan ] || exit 0

# `open` tidak meneruskan lingkungan terminal, jadi variabel COSMUS_* disebutkan satu per satu.
given=()
while IFS= read -r name; do given+=(--env "$name=${!name}"); done < <(compgen -e COSMUS_ || true)
log=$(tty) || log=/dev/null
exec open -W --stderr "$log" ${given[@]+"${given[@]}"} "$app"
