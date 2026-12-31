#!/usr/bin/env bash
# Memasang runtime llama.cpp untuk build pengembangan ke runtime/macos-arm64 atau runtime/windows-x64.
# Arsip dan tiap isinya dicocokkan dengan hash yang dikunci di repositori. Aplikasi memeriksanya lagi setiap start.
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
  echo "GAGAL: $1" >&2
  exit 1
}

# Perakit paket di Mac Intel memintanya dengan RUNTIME_UNTUK. Isinya hanya disalin, tidak dijalankan.
case "${RUNTIME_UNTUK:-$(uname -sm)}" in
  macos-arm64 | "Darwin arm64")
    platform=macos-arm64
    archive=bin-macos-arm64.tar.gz
    archive_sha256=31b680bccede959f12fdae5e0e873160be0c075d068a352a8e5d68441080aceb
    ;;
  windows-x64 | MINGW64_NT*x86_64 | MSYS_NT*x86_64)
    platform=windows-x64
    archive=bin-win-cpu-x64.zip
    archive_sha256=93d03d20971339df1cbfb6a82a0832db46b447ecc5778daee72434b6b130048f
    ;;
  *) fail "runtime baru tersedia untuk macOS Apple Silicon dan Windows x64" ;;
esac
build=b13706
manifest=$PWD/crates/local_runtime/runtime/$platform.sha256
license=$PWD/crates/local_runtime/runtime/LICENSE
target=$PWD/runtime/$platform

# `sha256sum` milik macOS memakai pilihan yang berbeda dari milik Git Bash.
sha256() { if [ "$(uname -s)" = Darwin ]; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }

complete() {
  [ -d "$1" ] && [ "$(ls -A "$1" | sort)" = "$(cut -c67- "$manifest" | sort)" ] &&
    (cd "$1" && sha256 --check --status "$manifest")
}

if complete "$target"; then
  echo "Runtime $build sudah terpasang."
  exit 0
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/arsip" "$work/isi" "$work/pilihan"
curl --fail --location --proto '=https' --proto-redir '=https' --silent --show-error --output "$work/arsip/$archive" \
  "https://github.com/ggml-org/llama.cpp/releases/download/$build/llama-$build-$archive"
echo "$archive_sha256  $work/arsip/$archive" | sha256 --check --status || fail "arsipnya berbeda dari yang dikunci"
if [ "$platform" = macos-arm64 ]; then
  tar -xzf "$work/arsip/$archive" -C "$work/isi" --strip-components 1
else
  # tar milik Git Bash tidak membaca zip, sedangkan milik Windows dan macOS bisa.
  unpack=tar
  [ ! -x /c/Windows/System32/tar.exe ] || unpack=/c/Windows/System32/tar.exe
  (cd "$work/isi" && "$unpack" -xf "../arsip/$archive")
  # Arsip Windows tidak memuat lisensi llama.cpp.
  cp "$license" "$work/isi/LICENSE"
fi

# Di arsip macOS, nama library adalah symlink. Yang dipasang file aslinya, karena symlink ditolak saat start.
while read -r _ name; do
  cp -L "$work/isi/$name" "$work/pilihan/$name"
done <"$manifest"
complete "$work/pilihan" || fail "isi arsip berbeda dari manifest"

mkdir -p "$(dirname "$target")"
rm -rf "$target"
mv "$work/pilihan" "$target"
echo "Runtime $build terpasang di $target"
