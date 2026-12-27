#!/usr/bin/env bash
# Merakit AppImage dan paket direktori COSMUS untuk Ubuntu 24.04 x64, build SSO.
#   scripts/rilis-linux.sh                    kandidat internal
#   scripts/rilis-linux.sh --distribusi       memerlukan konfigurasi SSO dan GPG_KEY untuk tanda tangannya
# Belum pernah dijalankan pada desktop Linux yang sebenarnya. Statusnya di docs/10-platform-matrix.md.
set -euo pipefail
trap 'echo "GAGAL di baris $LINENO: $BASH_COMMAND" >&2' ERR
cd "$(dirname "$0")/.."

fail() {
  echo "GAGAL: $1" >&2
  exit 1
}
[ "$(uname -sm)" = "Linux x86_64" ] || fail "paket Linux dirakit di Linux x86_64"

# Alat dan runtime-nya dikunci, dan yang isinya berbeda ditolak.
tool_url=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
tool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
stub_url=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
stub_sha256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

version=${VERSI:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}
is_final=''
[ "${1:-}" != --distribusi ] || is_final=1
missing=()
for key in COSMUS_SSO_ISSUER COSMUS_SSO_CLIENT_ID; do [ -n "${!key:-}" ] || missing+=("$key"); done
if [ -n "$is_final" ]; then
  [ ${#missing[@]} -eq 0 ] || fail "belum diisi: ${missing[*]}"
  [ -n "${GPG_KEY:-}" ] || fail "GPG_KEY belum diisi"
  package=COSMUS-$version-linux-x64
else
  package=COSMUS-$version-INTERNAL-linux-x64
fi

cargo build --locked --release -p cosmus-desktop
cargo build --locked --release -p cosmus-guest-door
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
dir=$work/$package
mkdir -p "$dir/usr/bin" "$dir/usr/share/doc/cosmus" "$dir/usr/share/applications" "$dir/usr/share/icons/hicolor/512x512/apps"
cp "${CARGO_TARGET_DIR:-$PWD/target}"/release/{cosmus,cosmus-mcp} "$dir/usr/bin/"
python3 -I scripts/lisensi.py --target x86_64-unknown-linux-gnu >"$dir/usr/share/doc/cosmus/LISENSI-PIHAK-KETIGA.txt"
cp crates/desktop/linux/cosmus.desktop "$dir/usr/share/applications/cosmus.desktop"
cp assets/app/cosmus.png "$dir/usr/share/icons/hicolor/512x512/apps/cosmus.png"
mkdir -p rilis
tar -C "$work" --owner=0 --group=0 --sort=name -czf "rilis/$package.tar.gz" "$package"

cp "$dir/usr/share/applications/cosmus.desktop" "$dir/cosmus.desktop"
cp assets/app/cosmus.png "$dir/cosmus.png"
ln -s usr/bin/cosmus "$dir/AppRun"
curl -fsSL --proto '=https' -o "$work/alat" "$tool_url"
curl -fsSL --proto '=https' -o "$work/awal" "$stub_url"
printf '%s  %s\n' "$tool_sha256" "$work/alat" "$stub_sha256" "$work/awal" | sha256sum -c - >/dev/null || fail "alat AppImage berbeda dari yang dikunci"
chmod +x "$work/alat"
(cd "$work" && ./alat --appimage-extract >/dev/null)
ARCH=x86_64 "$work/squashfs-root/AppRun" --runtime-file "$work/awal" "$dir" "rilis/$package.AppImage"

cd rilis
for name in "$package.tar.gz" "$package.AppImage"; do
  sha256sum "$name" >"$name.sha256"
  [ -z "$is_final" ] || gpg --batch --yes --local-user "$GPG_KEY" --armor --detach-sign "$name"
done
{
  echo "Paket: $package.AppImage dan $package.tar.gz"
  echo "Versi: $version"
  if [ -n "$is_final" ]; then echo "Tanda tangan: GPG terpisah"; else echo "Tanda tangan: tidak ada"; fi
  echo "Konfigurasi yang belum diisi: ${missing[*]:-tidak ada}"
} | tee "$package.txt"
