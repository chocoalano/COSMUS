#!/usr/bin/env bash
# Pemeriksaan yang juga dijalankan CI.
#   scripts/check.sh                        semuanya
#   scripts/check.sh policy                 format, dependency, dan batas crate (tanpa kompilasi)
#   scripts/check.sh code [crate...]        clippy dan tes, untuk semua crate atau hanya yang disebut
#   scripts/check.sh pilot                  clippy dan tes profil uji coba macOS, yang tidak ikut di `code`
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
  echo "GAGAL: $1" >&2
  exit 1
}

policy() {
  cargo fmt --all --check
  cargo deny --version >/dev/null 2>&1 || fail "cargo-deny belum terpasang: cargo install cargo-deny --locked"
  cargo deny --locked check --hide-inclusion-graph

  # Crate yang tidak memakai lint workspace juga lepas dari larangan unsafe, proses, dan jaringan.
  local manifest crate
  for manifest in crates/*/Cargo.toml; do
    crate=$(basename "$(dirname "$manifest")")
    case "$crate" in
      platform_bridge | presence)
        grep -q '^undocumented_unsafe_blocks = "deny"' "$manifest" || fail "$crate tanpa larangan unsafe polos"
        grep -q '^disallowed_methods = "deny"' "$manifest" || fail "$crate tanpa larangan jaringan"
        grep -q '^disallowed_types = "deny"' "$manifest" || fail "$crate tanpa larangan proses"
        ;;
      *)
        grep -A1 '^\[lints\]' "$manifest" | grep -q '^workspace = true' || fail "$crate tidak memakai lint workspace"
        ;;
    esac
  done

  # Pengecualian lint di kode produksi hanya boleh di berkas ini.
  local exceptions
  exceptions=$(grep -rlE 'unsafe_code|clippy::(disallowed_|all\b|style\b)|\(warnings' crates/*/src | sort | tr '\n' ' ')
  [ "$exceptions" = "crates/local_runtime/src/lib.rs crates/platform_bridge/src/macos.rs crates/platform_bridge/src/macos_agenda.rs crates/platform_bridge/src/macos_apps.rs crates/platform_bridge/src/macos_ax.rs crates/platform_bridge/src/macos_hand.rs crates/platform_bridge/src/macos_load.rs crates/platform_bridge/src/macos_screen.rs crates/platform_bridge/src/macos_stop.rs crates/platform_bridge/src/windows.rs crates/presence/src/macos.rs " ] ||
    fail "daftar pengecualian lint berubah: $exceptions"

  # Hanya satu berkas yang menangkap layar, dan tidak ada jalan untuk menyimpan gambarnya. Hanya satu berkas yang
  # mengirim klik dan ketikan ke aplikasi lain.
  local eye=crates/platform_bridge/src/macos_screen.rs hand=crates/platform_bridge/src/macos_hand.rs
  [ "$(grep -rlE 'screen_capture_kit|objc2_vision|CGWindowListCreateImage|CGDisplayCreateImage' crates/*/src)" = "$eye" ] ||
    fail "layar ditangkap di luar $eye"
  if grep -nE 'std::fs|File::|ImageIO|CGImageDestination|CGDataProvider|NSBitmapImageRep|NSData|ToFile|ToURL' "$eye"; then
    fail "gambar layar bisa disimpan"
  fi
  [ "$(grep -rlE 'CGEvent::post|post_to_pid|post_to_psn|AXUIElementPostKeyboardEvent' crates/*/src)" = "$hand" ] ||
    fail "klik atau ketikan dikirim di luar $hand"

  # Kantor virtual tidak punya jalan ke jaringan, model, persetujuan, otomasi, atau penyimpanan.
  local reach
  reach=$(cargo tree --locked -p cosmus-office-sim -e normal,build --depth 1 --target all --prefix none -f '{lib}' |
    tail -n +2 | sort | tr '\n' ' ')
  [ "$reach" = "serde serde_json thiserror " ] || fail "dependency office_sim berubah: $reach"

  # Vault, konfirmasi, dan layar tiruan milik tes tidak boleh ikut ke aplikasi yang dibagikan.
  local tree
  tree=$(cargo tree --locked -p cosmus-desktop -e normal,build -f '{p} [{f}]' --target all --prefix none)
  if grep 'test-support' <<<"$tree"; then fail "fitur tes ikut ke aplikasi"; fi

  # Jalur masuk tanpa SSO hanya ada di profil uji coba. Build SSO tidak memuat kodenya, dan penerbit lisensi tidak
  # pernah ikut ke aplikasi mana pun.
  if grep -E '^cosmus-pilot |\[[^]]*pilot' <<<"$tree"; then fail "profil uji coba ikut ke build SSO"; fi
  if cargo tree --locked -p cosmus-desktop --features pilot -e normal,build --target all --prefix none |
    grep 'cosmus-pilot-issuer'; then fail "penerbit lisensi ikut ke aplikasi"; fi

  # Nilai privat uji coba hanya datang dari lingkungan saat build.
  [ ! -e .git ] || ! git ls-files --error-unmatch .env .env.pilot >/dev/null 2>&1 || fail "berkas .env ikut tercatat"
}

pilot() {
  local features=cosmus-app-core/pilot,cosmus-desktop/pilot,cosmus-sso-client/pilot,cosmus-storage-sqlite/pilot
  cargo clippy --locked -p cosmus-app-core -p cosmus-desktop -p cosmus-sso-client -p cosmus-storage-sqlite \
    -p cosmus-pilot -p cosmus-pilot-issuer --features "$features" --all-targets -- -D warnings
  cargo test --locked -p cosmus-pilot -p cosmus-pilot-issuer
  cargo test --locked -p cosmus-sso-client --features pilot --test uji_coba
  cargo test --locked -p cosmus-storage-sqlite --features pilot --test uji_coba --test skema
  cargo test --locked -p cosmus-app-core --features pilot --test uji_coba --test ditahan --test cadangan
  cargo test --locked -p cosmus-desktop --features pilot --test uji_coba --test tema
}

code() {
  local packages=(--workspace) crate
  if [ $# -gt 0 ]; then
    packages=()
    for crate in "$@"; do packages+=(-p "$crate"); done
  fi
  # Contoh memotret jendela lewat GPUI, yang hanya menyediakannya di macOS.
  local targets=(--lib --bins --tests)
  [ "$(uname -s)" != Darwin ] || targets=(--all-targets)
  cargo clippy --locked "${packages[@]}" "${targets[@]}" -- -D warnings
  cargo test --locked --no-fail-fast "${packages[@]}" "${targets[@]}"
}

case "${1:-all}" in
  policy) policy ;;
  code) code "${@:2}" ;;
  pilot) pilot ;;
  # Dua baris, bukan `policy && code`: && mematikan `set -e` di dalam fungsinya.
  all)
    policy
    code
    ;;
  *) fail "pilihan tidak dikenal: $1" ;;
esac
echo "LULUS"
