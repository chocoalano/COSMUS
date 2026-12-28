#!/usr/bin/env bash
# Merakit paket rilis COSMUS untuk macOS Apple Silicon.
#   scripts/rilis-macos.sh sso                 build SSO
#   scripts/rilis-macos.sh uji-coba            build uji coba tanpa SSO
#   … --distribusi                             paket untuk dibagikan. Berhenti bila syaratnya belum lengkap.
#   scripts/rilis-macos.sh uji-coba --tanpa-notarisasi
#                                              paket untuk peserta tanpa Developer ID. Peserta
#                                              mengizinkannya sendiri di macOS.
#   scripts/rilis-macos.sh uji-coba --contoh   isian contoh dan kunci penerbit sekali pakai, untuk menilai alurnya
#
# Tanpa keduanya hasilnya kandidat internal: ditandatangani ad-hoc, tidak dinotarisasi, dan namanya memuat
# INTERNAL. macOS menolaknya di Mac lain, dan memang tidak untuk dibagikan.
#
# Variabel untuk --distribusi:
#   COSMUS_SIGN_IDENTITY     nama atau hash sertifikat "Developer ID Application"
#   NOTARY_PROFILE           profil `xcrun notarytool store-credentials`, atau NOTARY_KEY, NOTARY_KEY_ID, NOTARY_ISSUER
#   COSMUS_SSO_ISSUER, COSMUS_SSO_CLIENT_ID      untuk build SSO
#   PILOT_*                  untuk build uji coba, dari lingkungan atau .env.pilot
# VERSI dan BUILD mengganti nomor bawaannya.
#
# Paketnya selalu untuk Apple Silicon dan dirakit di sana. Mac Intel hanya boleh merakit kandidat internal, dengan
# kompilasi silang: aplikasinya tidak bisa dibuka di mesin perakitnya, dan keterangan paketnya menyebutkannya.
#
# Kunci rilis dibuat satu kali dengan `cargo run -p cosmus-release-tool -- kunci-baru`. Dengan kunci itu paket untuk
# dibagikan bisa diperbarui dari dalam aplikasinya, dan berkas pembaruannya ikut dirakit. Kandidat internal tidak
# membacanya dari Keychain.
set -euo pipefail
trap 'echo "GAGAL di baris $LINENO: $BASH_COMMAND" >&2' ERR
cd "$(dirname "$0")/.."

fail() {
  echo "GAGAL: $1" >&2
  exit 1
}
step() { echo "== $1"; }

profile=${1:-}
[ "$profile" = sso ] || [ "$profile" = uji-coba ] || fail "pilih profilnya: sso atau uji-coba"
is_final='' is_sample='' is_manual=''
case "${2:-}" in
  '') ;;
  --distribusi) is_final=1 ;;
  --tanpa-notarisasi)
    [ "$profile" = uji-coba ] && is_manual=1 || fail "--tanpa-notarisasi hanya untuk build uji coba"
    ;;
  --contoh) [ "$profile" = uji-coba ] && is_sample=1 || fail "--contoh hanya untuk build uji coba" ;;
  *) fail "pilihan tidak dikenal: $2" ;;
esac

cross=() builder="Mac Apple Silicon"
case "$(uname -sm)" in
  "Darwin arm64") ;;
  "Darwin x86_64")
    [ -z "$is_final$is_manual" ] || fail "paket untuk dibagikan dirakit di Mac Apple Silicon"
    cross=(--target aarch64-apple-darwin) builder="Mac Intel, belum pernah dibuka di Apple Silicon"
    ;;
  *) fail "paket macOS dirakit di Mac Apple Silicon" ;;
esac

version=${VERSI:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
build=${BUILD:-$(date -u +%Y%m%d.%H%M)}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "versi harus tiga angka: $version"
[[ $build =~ ^[0-9]+(\.[0-9]+){0,2}$ ]] || fail "nomor build harus angka: $build"
macos=$PWD/crates/desktop/macos

features=()
if [ "$profile" = uji-coba ]; then
  name="COSMUS Pilot" id=id.cosmus.pilot file=COSMUS-Pilot rights=$macos/uji-coba.entitlements
  features+=(pilot)
  if [ -n "$is_sample" ]; then
    # Tidak satu pun milik orang atau badan yang nyata. Nomornya dari rentang Ofcom untuk fiksi, yang tidak pernah
    # diberikan kepada siapa pun.
    issuer=$PWD/rilis/contoh
    mkdir -p "$issuer"
    export COSMUS_ISSUER_KEY_FILE=$issuer/kunci-penerbit COSMUS_ISSUER_LEDGER=$issuer/catatan.jsonl
    [ -f "$COSMUS_ISSUER_KEY_FILE" ] || cargo run --quiet --locked -p cosmus-pilot-issuer -- kunci-baru >/dev/null
    PILOT_LICENSE_PUBLIC_KEY=$(cargo run --quiet --locked -p cosmus-pilot-issuer -- kunci-publik | cut -d= -f2-)
    export PILOT_LICENSE_PUBLIC_KEY PILOT_OWNER_NAME="Pemilik Contoh" PILOT_OWNER_WHATSAPP=+447700900123 \
      PILOT_ORGANIZER_NAME="PT Contoh Penyelenggara" PILOT_ORGANIZER_FORM="perseroan terbatas (contoh)" \
      PILOT_ORGANIZER_ADDRESS="Jalan Contoh 1, Jakarta" PILOT_SUPPORT_CONTACT="dukungan@contoh.invalid" \
      PILOT_PRIVACY_CONTACT="privasi@contoh.invalid" PILOT_TRIAL_DAYS=14 PILOT_FEE="tidak ada (contoh)" \
      PILOT_DISPUTE_VENUE="Pengadilan Negeri Contoh" PILOT_EVIDENCE_RETENTION="5 tahun (contoh)"
    unset PILOT_OPEN_PARTS PILOT_LICENSE_REFERENCE
  elif [ -f .env.pilot ]; then
    # Dibaca sebagai teks, bukan dijalankan. Yang sudah ada di lingkungan tidak diganti.
    while IFS='=' read -r key value; do
      value=${value#\"} value=${value%\"}
      [[ $key =~ ^PILOT_[A-Z_]+$ ]] && [ -z "${!key:-}" ] && export "$key=$value"
    done < <(grep -E '^PILOT_[A-Z_]+=.' .env.pilot || true)
  fi
  needed=(PILOT_OWNER_NAME PILOT_OWNER_WHATSAPP PILOT_LICENSE_PUBLIC_KEY PILOT_ORGANIZER_NAME PILOT_ORGANIZER_FORM
    PILOT_ORGANIZER_ADDRESS PILOT_SUPPORT_CONTACT PILOT_PRIVACY_CONTACT PILOT_TRIAL_DAYS PILOT_FEE
    PILOT_DISPUTE_VENUE PILOT_EVIDENCE_RETENTION)
else
  name=COSMUS id=id.cosmus.desktop file=COSMUS rights=$macos/sso.entitlements
  needed=(COSMUS_SSO_ISSUER COSMUS_SSO_CLIENT_ID)
fi
missing=()
for key in "${needed[@]}"; do [ -n "${!key:-}" ] || missing+=("$key"); done

if [ -n "$is_final$is_manual" ]; then
  [ ${#missing[@]} -eq 0 ] || fail "belum diisi: ${missing[*]}"
  # Versi di bawah 1.0 berarti naskahnya belum diputuskan pemilik produk.
  if [ "$profile" = uji-coba ]; then
    grep -qE 'LEGAL_VERSION: &str = "[1-9]' crates/app_core/src/pilot/config.rs || fail "naskah legalnya masih draf"
    # Aplikasi menolak dibuka dengan nilai yang tidak sah, jadi salah ketik dihentikan sebelum kompilasi.
    [[ $PILOT_OWNER_WHATSAPP =~ ^\+[1-9][0-9\ -]{7,18}$ ]] ||
      fail "PILOT_OWNER_WHATSAPP harus berawalan kode negara, misalnya +62 dan bukan 0"
    [[ $PILOT_TRIAL_DAYS =~ ^[1-9][0-9]?$ ]] || fail "PILOT_TRIAL_DAYS harus angka 1 sampai 99"
    [[ $PILOT_LICENSE_PUBLIC_KEY =~ ^[A-Za-z0-9_-]{43}$ ]] ||
      fail "PILOT_LICENSE_PUBLIC_KEY harus kunci publik dari \`cosmus-lisensi kunci-baru\`"
    digits=${PILOT_SUPPORT_CONTACT//[!0-9]/}
    [ ${#digits} -ge 8 ] || fail "PILOT_SUPPORT_CONTACT harus memuat nomor telepon"
  fi
fi
if [ -n "$is_final" ]; then
  identity=${COSMUS_SIGN_IDENTITY:-}
  security find-identity -v -p codesigning | grep -F "$identity" | grep -q '"Developer ID Application' ||
    fail "COSMUS_SIGN_IDENTITY harus menunjuk sertifikat Developer ID Application"
  if [ -n "${NOTARY_PROFILE:-}" ]; then
    notary=(--keychain-profile "$NOTARY_PROFILE")
  elif [ -n "${NOTARY_KEY:-}" ] && [ -n "${NOTARY_KEY_ID:-}" ] && [ -n "${NOTARY_ISSUER:-}" ]; then
    notary=(--key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER")
  else
    fail "kredensial notarisasi belum diisi"
  fi
  package=$file-$version-macos-arm64
elif [ -n "$is_manual" ]; then
  identity=-
  package=$file-$version-tanpa-notarisasi-macos-arm64
else
  identity=-
  package=$file-$version-INTERNAL${is_sample:+-CONTOH}-macos-arm64
fi

out=$PWD/rilis/$package
app=$out/$name.app
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

step "Runtime model"
RUNTIME_UNTUK=macos-arm64 scripts/runtime.sh
runtime=$app/Contents/Resources/runtime
cp -R runtime/macos-arm64 "$runtime"
xattr -cr "$runtime"
if [ -n "$is_final" ]; then
  # Notarisasi menuntut setiap kode di dalam bundel ditandatangani pihak yang sama.
  for code in "$runtime"/*.dylib "$runtime/llama-server"; do
    codesign --force --options runtime --timestamp --sign "$identity" "$code"
  done
  COSMUS_SIGNED_RUNTIME=$(cd "$runtime" && shasum -a 256 -- *)
  export COSMUS_SIGNED_RUNTIME
fi

step "Kompilasi"
flags=(--locked --release -p cosmus-desktop)
[ ${#features[@]} -eq 0 ] || flags+=(--features "${features[*]}")
# Pesan galat menyimpan jalur berkas sumbernya, dan jalur itu memuat nama pengguna Mac ini.
maps=("$HOME=~" "$PWD=cosmus")
rust=$(printf -- '--remap-path-prefix=%s\x1f' "${maps[@]}")
export CARGO_ENCODED_RUSTFLAGS=${rust%$'\x1f'}
# OpenSSL menanam baris perintah compiler-nya, jadi pilihan ini lewat variabel clang dan bukan CFLAGS. `#` membuatnya
# diam.
CCC_OVERRIDE_OPTIONS="# $(printf -- '+-ffile-prefix-map=%s ' "${maps[@]}")"
# Tanpa ini pustaka C dikompilasi untuk versi macOS di Mac perakit, dan aplikasinya bisa gagal dibuka di versi lama.
MACOSX_DEPLOYMENT_TARGET=$(plutil -extract LSMinimumSystemVersion raw "$macos/rilis.plist")
export CCC_OVERRIDE_OPTIONS MACOSX_DEPLOYMENT_TARGET
target=${CARGO_TARGET_DIR:-$PWD/target}
unset COSMUS_UPDATE_PUBLIC_KEY
# Alat ini menulis prosesor mesinnya sendiri ke berkas pembaruan, jadi hasil kompilasi silang tidak mendapatkannya.
if [ -n "$is_final$is_manual$is_sample" ] && [ ${#cross[@]} -eq 0 ]; then
  # Alat perakitnya terpisah, jadi tidak pernah ikut ke aplikasinya.
  cargo build --locked --release -p cosmus-release-tool ${features[@]+--features "${features[*]}"}
  packer=$target/release/cosmus-paket
  if [ -n "$is_sample" ]; then
    export COSMUS_UPDATE_KEY_FILE=$issuer/kunci-rilis
    [ -f "$COSMUS_UPDATE_KEY_FILE" ] || "$packer" kunci-baru >/dev/null
  fi
  if public=$("$packer" kunci-publik); then export COSMUS_UPDATE_PUBLIC_KEY=${public#*=}; fi
fi
cargo build "${flags[@]}" ${cross[@]+"${cross[@]}"}
# Program kecil yang dibuka agen coding. Dibangun terpisah supaya pilihan fiturnya tidak ikut ke aplikasinya.
cargo build --locked --release -p cosmus-guest-door ${cross[@]+"${cross[@]}"}
built_in=$target/${cross[1]:+${cross[1]}/}release
newest() { awk '$1 == "minos" { print $2 }' | sort -uV | tail -1; }
for built in "$(otool -l "$built_in/cosmus" "$built_in/cosmus-mcp" | newest)" \
  "$(find "$built_in/build" -name '*.a' -exec otool -l {} + 2>/dev/null | newest)" \
  "$(find "$runtime" -type f -exec otool -l {} + 2>/dev/null | newest)"; do
  [ "$(printf '%s\n' "$built" "$MACOSX_DEPLOYMENT_TARGET" | sort -V | tail -1)" = "$MACOSX_DEPLOYMENT_TARGET" ] ||
    fail "ada kode untuk macOS $built, padahal paketnya untuk $MACOSX_DEPLOYMENT_TARGET. Hapus $built_in, lalu ulangi"
done
for program in cosmus cosmus-mcp; do
  [ "$(lipo -archs "$built_in/$program")" = arm64 ] || fail "$program bukan untuk Apple Silicon"
  cp "$built_in/$program" "$app/Contents/MacOS/"
done

step "Bundel"
sed -e "s/@ID@/$id/" -e "s/@NAMA@/$name/" -e "s/@VERSI@/$version/" -e "s/@BUILD@/$build/" \
  "$macos/rilis.plist" >"$app/Contents/Info.plist"
if [ "$profile" = sso ]; then
  for key in NSCalendarsFullAccessUsageDescription NSRemindersFullAccessUsageDescription \
    NSMicrophoneUsageDescription NSSpeechRecognitionUsageDescription; do
    plutil -insert "$key" -string "$(plutil -extract "$key" raw "$macos/Info.plist")" "$app/Contents/Info.plist"
  done
fi
plutil -lint -s "$app/Contents/Info.plist"
cp assets/app/cosmus.icns "$app/Contents/Resources/cosmus.icns"
python3 -I scripts/lisensi.py --target aarch64-apple-darwin ${features[@]+--features "${features[*]}"} \
  >"$app/Contents/Resources/LISENSI-PIHAK-KETIGA.txt"

# Nilai yang tidak boleh ada di paket: rujukan lisensi pemilik produk dan alamat kunci penerbit.
for key in PILOT_LICENSE_REFERENCE COSMUS_ISSUER_KEY_FILE; do
  value=${!key:-}
  [ -n "$value" ] || value=$(sed -n "s/^$key=//p" .env.pilot 2>/dev/null | head -1 || true)
  if [ -n "$value" ] && grep -rqaF "$value" "$app"; then fail "$key ikut tertanam di paket"; fi
done

if LC_ALL=C grep -aoE -m 3 "($HOME|$PWD)[[:print:]]{0,80}" "$app"/Contents/MacOS/*; then
  fail "jalur komputer ini tertanam di paket"
fi

step "Tanda tangan"
sign=(--force --options runtime --sign "$identity")
[ -z "$is_final" ] || sign+=(--timestamp)
# Program untuk agen coding tidak mendapat hak apa pun milik aplikasinya.
codesign "${sign[@]}" --identifier "$id.mcp" "$app/Contents/MacOS/cosmus-mcp"
codesign "${sign[@]}" --entitlements "$rights" "$app"
codesign --verify --deep --strict "$app"

step "Gambar disk"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp -Rc "$app" "$stage/"
ln -s /Applications "$stage/Applications"
dmg=$PWD/rilis/$package.dmg
rm -f "$dmg"
hdiutil create -quiet -volname "$name" -srcfolder "$stage" -format ULMO "$dmg"

if [ -n "$is_final" ]; then
  codesign --force --timestamp --sign "$identity" "$dmg"
  step "Notarisasi"
  xcrun notarytool submit "$dmg" "${notary[@]}" --wait
  xcrun stapler staple "$dmg"
  xcrun stapler staple "$app"
  spctl --assess --type open --context context:primary-signature "$dmg"
  spctl --assess --type execute "$app"
  notarized=ya signing="Developer ID"
else
  notarized=tidak signing="ad-hoc"
fi

update=$package.cosmusupdate
rm -f "rilis/$update" "rilis/$update.sha256"
if [ -n "${COSMUS_UPDATE_PUBLIC_KEY:-}" ]; then
  step "Berkas pembaruan"
  "$packer" buat --bundel "$app" --id "$id" --versi "$version+$build" --sistem "$MACOSX_DEPLOYMENT_TARGET" \
    --keluar "$PWD/rilis/$update"
  chmod 644 "rilis/$update"
  (cd rilis && shasum -a 256 "$update" >"$update.sha256")
fi
rm -rf "$out"

(cd rilis && shasum -a 256 "$package.dmg" >"$package.dmg.sha256")
{
  echo "Paket: $package.dmg"
  echo "Profil: $profile"
  echo "Versi: $version ($build)"
  echo "Kode sumber: $(git rev-parse --short HEAD 2>/dev/null || echo "tanpa git")"
  echo "Dirakit di: $builder"
  echo "Tanda tangan: $signing, hardened runtime"
  echo "Notarisasi: $notarized"
  echo "Konfigurasi yang belum diisi: ${missing[*]:-tidak ada}"
  if [ -n "${COSMUS_UPDATE_PUBLIC_KEY:-}" ]; then
    echo "Pembaruan dari dalam aplikasi: ya, dengan $update"
  else
    echo "Pembaruan dari dalam aplikasi: tidak, tanpa berkas pembaruan"
  fi
  echo "SHA-256: $(cut -d' ' -f1 "rilis/$package.dmg.sha256")"
} | tee "rilis/$package.txt"
