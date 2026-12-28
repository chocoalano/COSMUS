#!/usr/bin/env bash
# Memasang runtime llama.cpp untuk build pengembangan ke runtime/macos-arm64.
# Arsip dan tiap isinya dicocokkan dengan hash yang dikunci di repositori. Aplikasi memeriksanya lagi setiap start.
set -euo pipefail
cd "$(dirname "$0")/.."

build=b13706
archive_sha256=31b680bccede959f12fdae5e0e873160be0c075d068a352a8e5d68441080aceb
manifest=$PWD/crates/local_runtime/runtime/macos-arm64.sha256
target=$PWD/runtime/macos-arm64

fail() {
  echo "GAGAL: $1" >&2
  exit 1
}

# Perakit paket di Mac Intel memintanya dengan RUNTIME_UNTUK. Isinya hanya disalin, tidak dijalankan.
[ "$(uname -sm)" = "Darwin arm64" ] || [ "$(uname -s) ${RUNTIME_UNTUK:-}" = "Darwin macos-arm64" ] ||
  fail "runtime baru tersedia untuk macOS Apple Silicon"

complete() {
  [ -d "$1" ] && [ "$(ls -A "$1" | sort)" = "$(cut -c67- "$manifest" | sort)" ] &&
    (cd "$1" && shasum -a 256 --check --status "$manifest")
}

if complete "$target"; then
  echo "Runtime $build sudah terpasang."
  exit 0
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/arsip" "$work/isi" "$work/pilihan"
curl --fail --location --proto '=https' --proto-redir '=https' --silent --show-error --output "$work/arsip/runtime.tar.gz" \
  "https://github.com/ggml-org/llama.cpp/releases/download/$build/llama-$build-bin-macos-arm64.tar.gz"
echo "$archive_sha256  $work/arsip/runtime.tar.gz" | shasum -a 256 --check --status || fail "arsipnya berbeda dari yang dikunci"
tar -xzf "$work/arsip/runtime.tar.gz" -C "$work/isi" --strip-components 1

# Di arsip, nama library adalah symlink. Yang dipasang file aslinya, karena symlink ditolak saat start.
while read -r _ name; do
  cp -L "$work/isi/$name" "$work/pilihan/$name"
done <"$manifest"
complete "$work/pilihan" || fail "isi arsip berbeda dari manifest"

mkdir -p "$(dirname "$target")"
rm -rf "$target"
mv "$work/pilihan" "$target"
echo "Runtime $build terpasang di $target"
