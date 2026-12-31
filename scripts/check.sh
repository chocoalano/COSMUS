#!/usr/bin/env bash
# Pemeriksaan yang juga dijalankan CI.
#   scripts/check.sh                        semuanya
#   scripts/check.sh policy                 format, dependency, dan batas crate (tanpa kompilasi)
#   scripts/check.sh code [crate...]        clippy dan tes, untuk semua crate atau hanya yang disebut
#   scripts/check.sh code --kecuali crate...  seperti `code`, untuk semua crate selain yang disebut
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
      platform_bridge | presence | voice)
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
  [ "$exceptions" = "crates/local_runtime/src/lib.rs crates/platform_bridge/src/macos.rs crates/platform_bridge/src/macos_agenda.rs crates/platform_bridge/src/macos_apps.rs crates/platform_bridge/src/macos_ax.rs crates/platform_bridge/src/macos_film.rs crates/platform_bridge/src/macos_hand.rs crates/platform_bridge/src/macos_load.rs crates/platform_bridge/src/macos_marker.rs crates/platform_bridge/src/macos_pdf.rs crates/platform_bridge/src/macos_screen.rs crates/platform_bridge/src/macos_stop.rs crates/platform_bridge/src/windows.rs crates/platform_bridge/src/windows_cage.rs crates/presence/src/macos.rs crates/voice/src/macos.rs " ] ||
    fail "daftar pengecualian lint berubah: $exceptions"

  # Hanya satu berkas yang menangkap layar, dan hanya satu yang menjadikannya gambar untuk rekaman. Keduanya tidak bisa
  # menulis ke disk. Hanya satu berkas yang mengirim klik dan ketikan ke aplikasi lain.
  local eye=crates/platform_bridge/src/macos_screen.rs hand=crates/platform_bridge/src/macos_hand.rs
  local film=crates/platform_bridge/src/macos_film.rs
  [ "$(grep -rlE 'screen_capture_kit|objc2_vision|CGWindowListCreateImage|CGDisplayCreateImage' crates/*/src)" = "$eye" ] ||
    fail "layar ditangkap di luar $eye"
  if grep -nE 'std::fs|File::|ImageIO|CGImageDestination|CGDataProvider|NSBitmapImageRep|NSData|ToFile|ToURL' "$eye"; then
    fail "gambar layar bisa disimpan"
  fi
  [ "$(grep -rlE 'NSBitmapImageRep|CGImageDestination' crates/*/src)" = "$film" ] ||
    fail "gambar layar dibuat di luar $film"
  if grep -nE 'std::fs|File::|writeTo|ToFile|ToURL|NSPasteboard' "$film"; then
    fail "gambar rekaman bisa ditulis ke disk"
  fi
  [ "$(grep -rlE 'CGEvent::post|post_to_pid|post_to_psn|AXUIElementPostKeyboardEvent' crates/*/src)" = "$hand" ] ||
    fail "klik atau ketikan dikirim di luar $hand"

  # Hanya jembatan Swift milik crate `voice` yang memakai mikrofon. Pengenalnya selalu yang di perangkat, dan suaranya
  # tidak punya jalan ke berkas, jaringan, atau log. Crate itu juga satu-satunya yang menjalankan program saat dibangun.
  local ear=crates/voice/swift/suara.swift
  [ "$(find crates \( -name '*.swift' -o -name build.rs \) | sort | tr '\n' ' ')" = "crates/voice/build.rs $ear crates/voice/swift/tes.swift " ] ||
    fail "kode Swift atau build script di luar crate voice"
  if grep -rnE 'AVAudio|AVCapture|AVSpeech|SFSpeech|SpeechAnalyzer|AudioUnit|AudioQueue|objc2_(av|speech|core_audio)|cpal::' crates/*/src; then
    fail "mikrofon atau suara dipakai di luar $ear"
  fi
  if grep -nE 'SFSpeech|URLSession|NWConnection|AVAudioFile|AVAudioRecorder|AVAssetWriter|FileManager|FileHandle|UserDefaults|NSLog|os_log|Logger|print\(|write\(to' "$ear"; then
    fail "suara bisa disimpan, dikirim, atau dicatat"
  fi
  [ "$(cargo tree --locked -p cosmus-voice -e normal,build --target all --prefix none | wc -l | tr -d ' ')" = 1 ] ||
    fail "crate voice mendapat dependency"

  # Hanya pintu agen coding yang membuka soket lokal, dan programnya tidak bisa menjangkau isi COSMUS selain lewat itu.
  # Di Windows ada dua jalan lain, keduanya hanya untuk runtime GGUF: pipa satu arah yang mengantar kuncinya ke dalam
  # sandbox, dan sambungan ke soketnya. Berkas yang pertama juga satu-satunya yang menjalankan program lewat Win32.
  local door=crates/guest_door/src cage=crates/platform_bridge/src/windows_cage.rs line=crates/egress/src/runtime/windows.rs
  [ "$(grep -rlE 'UnixListener|UnixStream|UnixDatagram|NamedPipe|named_pipe' crates/*/src | grep -vx "$cage" | xargs -n 1 dirname | sort -u)" = "$door" ] ||
    fail "soket lokal dibuka di luar $door"
  [ "$(grep -ohE 'PIPE_ACCESS_[A-Z]+' "$cage" | sort -u)" = PIPE_ACCESS_OUTBOUND ] || fail "pipa kunci bisa menerima isi"
  [ "$(grep -rl 'socket2' crates/*/src)" = "$line" ] || fail "soket mentah dipakai di luar $line"
  [ "$(grep -oE 'Domain::[A-Za-z0-9]+' "$line" | sort -u)" = Domain::UNIX ] || fail "$line membuka soket selain Unix"
  [ "$(grep -rlE 'CreateProcess|ShellExecute|WinExec' crates/*/src)" = "$cage" ] || fail "program dijalankan lewat Win32 di luar $cage"
  if cargo tree --locked -p cosmus-guest-door -e normal,build --target all --prefix none -f '{lib}' |
    grep -E '^cosmus_(app_core|storage_sqlite|platform_bridge|secure_store|egress)$'; then
    fail "pintu agen coding menjangkau isi COSMUS"
  fi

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
    grep -E 'cosmus-(pilot-issuer|release-tool)'; then fail "alat penerbit ikut ke aplikasi"; fi

  # Nilai privat uji coba hanya datang dari lingkungan saat build.
  [ ! -e .git ] || ! git ls-files --error-unmatch .env .env.pilot >/dev/null 2>&1 || fail "berkas .env ikut tercatat"
}

pilot() {
  local features=cosmus-app-core/pilot,cosmus-desktop/pilot,cosmus-sso-client/pilot,cosmus-storage-sqlite/pilot
  cargo clippy --locked -p cosmus-app-core -p cosmus-desktop -p cosmus-sso-client -p cosmus-storage-sqlite \
    -p cosmus-pilot -p cosmus-pilot-issuer -p cosmus-release-tool --features "$features" --all-targets -- -D warnings
  cargo test --locked -p cosmus-pilot -p cosmus-pilot-issuer
  cargo test --locked -p cosmus-sso-client --features pilot --test uji_coba
  cargo test --locked -p cosmus-storage-sqlite --features pilot --test uji_coba --test skema
  cargo test --locked -p cosmus-app-core --features pilot --test uji_coba --test ditahan --test cadangan --test pembaruan
  cargo test --locked -p cosmus-desktop --features pilot --test uji_coba --test tema --test pembaruan
  cargo test --locked -p cosmus-release-tool --features pilot
}

code() {
  local packages=(--workspace) crate
  if [ "${1:-}" = --kecuali ]; then
    for crate in "${@:2}"; do packages+=(--exclude "$crate"); done
  elif [ $# -gt 0 ]; then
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
