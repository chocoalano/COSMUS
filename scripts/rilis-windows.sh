#!/usr/bin/env bash
# Merakit installer COSMUS untuk Windows 11 x64, build SSO. Dijalankan di Windows dengan Git Bash dan Inno Setup 6.
#   scripts/rilis-windows.sh                  kandidat internal, tanpa tanda tangan
#   scripts/rilis-windows.sh --distribusi     memerlukan SIGNTOOL_ARGS untuk sertifikat penerbitnya
# Belum pernah dijalankan pada Windows yang sebenarnya di luar CI. Statusnya di docs/10-platform-matrix.md.
set -euo pipefail
trap 'echo "GAGAL di baris $LINENO: $BASH_COMMAND" >&2' ERR
cd "$(dirname "$0")/.."

fail() {
  echo "GAGAL: $1" >&2
  exit 1
}

version=${VERSI:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
is_final=''
[ "${1:-}" != --distribusi ] || is_final=1
missing=()
for key in COSMUS_SSO_ISSUER COSMUS_SSO_CLIENT_ID; do [ -n "${!key:-}" ] || missing+=("$key"); done
if [ -n "$is_final" ]; then
  [ ${#missing[@]} -eq 0 ] || fail "belum diisi: ${missing[*]}"
  [ -n "${SIGNTOOL_ARGS:-}" ] || fail "SIGNTOOL_ARGS belum diisi"
  package=COSMUS-$version-windows-x64
else
  package=COSMUS-$version-INTERNAL-windows-x64
fi

sign() {
  # Sengaja dipecah menjadi kata: isinya argumen signtool.
  # shellcheck disable=SC2086
  [ -z "$is_final" ] || signtool sign $SIGNTOOL_ARGS -fd SHA256 -tr http://timestamp.digicert.com -td SHA256 "$1"
}

# Runtime GGUF. `runtime.sh` sudah mencocokkannya dengan hash yang dikunci. Pustaka C++ milik Microsoft ikut dibawa,
# karena tidak semua komputer memilikinya dan installer ini tidak punya hak untuk memasangnya. `cosmus.exe` juga
# membutuhkannya, jadi installernya memasangnya di kedua folder.
scripts/runtime.sh
runtime=$PWD/rilis/runtime
rm -rf "$runtime"
mkdir -p rilis
cp -R runtime/windows-x64 "$runtime"
for file in "$runtime"/*.exe "$runtime"/*.dll; do sign "$(cygpath -w "$file")"; done
studio=$("/c/Program Files (x86)/Microsoft Visual Studio/Installer/vswhere.exe" -latest -products '*' \
  -requires Microsoft.VisualStudio.Component.VC.Redist.14.Latest -property installationPath | tr -d '\r')
[ -n "$studio" ] || fail "pustaka C++ Visual Studio tidak ditemukan"
library=$(find "$(cygpath "$studio")/VC/Redist/MSVC" -path '*/x64/Microsoft.VC14*.CRT/vcruntime140.dll' | sort -V | tail -1)
[ -n "$library" ] || fail "pustaka C++ Visual Studio tidak ditemukan"
for name in msvcp140.dll vcruntime140.dll vcruntime140_1.dll; do
  file=$(dirname "$library")/$name
  signer=$(powershell.exe -NoProfile -NonInteractive -Command \
    "\$s = Get-AuthenticodeSignature '$(cygpath -w "$file")'; \"\$(\$s.Status) \$(\$s.SignerCertificate.Subject)\"" | tr -d '\r')
  case "$signer" in
    "Valid CN=Microsoft "*) cp "$file" "$runtime/$name" ;;
    *) fail "$name tidak ditandatangani Microsoft: $signer" ;;
  esac
done
# Git Bash menandai berkas biner dengan bintang, sedangkan manifestnya memakai dua spasi.
COSMUS_SIGNED_RUNTIME=$(cd "$runtime" && sha256sum -- * | sed 's/^\([0-9a-f]*\) [ *]/\1  /')
export COSMUS_SIGNED_RUNTIME

cargo build --locked --release -p cosmus-desktop
python -I scripts/lisensi.py --target x86_64-pc-windows-msvc >rilis/lisensi.txt
binary=$(cygpath -w "${CARGO_TARGET_DIR:-$PWD/target}/release/cosmus.exe")
sign "$binary"
MSYS2_ARG_CONV_EXCL='*' iscc /Qp "/DVersi=$version" "/DBerkas=$package" "/DBinari=$binary" \
  "/DLisensi=$(cygpath -w "$PWD/rilis/lisensi.txt")" "/DRuntime=$(cygpath -w "$runtime")" \
  "$(cygpath -w "$PWD/crates/desktop/windows/cosmus.iss")"
rm -r rilis/lisensi.txt "$runtime"
sign "$(cygpath -w "$PWD/rilis/$package.exe")"
(cd rilis && sha256sum "$package.exe" >"$package.exe.sha256")
{
  echo "Paket: $package.exe"
  echo "Versi: $version"
  if [ -n "$is_final" ]; then echo "Tanda tangan: Authenticode"; else echo "Tanda tangan: tidak ada"; fi
  echo "Konfigurasi yang belum diisi: ${missing[*]:-tidak ada}"
} | tee "rilis/$package.txt"
