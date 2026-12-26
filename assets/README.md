# Manifest aset

Semua aset ditanam di executable. Tidak ada yang diunduh saat aplikasi berjalan.

| Aset | Asal | Ukuran | Hak pakai |
| --- | --- | --- | --- |
| `office/studio-siang.webp` | Gambar latar di `konsep-uiux-workspace-gpui.html`, diberi cahaya siang oleh `scripts/denah.sh` | 1672×941 piksel, 226.828 byte | Gambar asalnya dibuat pemilik proyek dengan ChatGPT. Pemilik proyek menyatakan gambar itu boleh dipakai dan diubah, 25 Desember 2026. |
| `office/studio-malam.webp` | Gambar yang sama, diberi cahaya malam oleh `scripts/denah.sh` | 1672×941 piksel, 172.824 byte | Sama dengan di atas |
| `office/studio.json` | Dibuat untuk COSMUS, diukur dari gambar di atas | 1672×941 satuan | Milik proyek |
| `icons/*.svg` | [Lucide](https://lucide.dev) 1.89.0, versi yang dipakai SSO-AUTH | 24×24 | ISC, teksnya di `icons/LICENSE` |
| `app/cosmus.svg`, `.icns`, `.ico`, `.png` | Dibuat untuk COSMUS dari tanda terminal di layar perkenalan. Selain SVG-nya, semua dibuat `scripts/ikon.sh` | 1024×1024 piksel | Milik proyek. Bentuk tandanya dari ikon Lucide `terminal`, ISC |
| `otomasi/contoh-tulisan.png` | Dibuat untuk COSMUS dengan AppKit. Dipakai untuk memeriksa pengenal tulisan macOS | 640×120 piksel, 10.419 byte | Milik proyek |
| Karakter agen | Digambar kode di `crates/desktop/src/sprites.rs` | Kisi 24×32 | Milik proyek |

| Berkas | SHA-256 |
| --- | --- |
| Gambar asal di `konsep-uiux-workspace-gpui.html` | `3fc63f53be4ff5c7123a183ee4223ec2e7496d314efec0bf3b3fefc7edfed1bd` |
| `office/studio-siang.webp` | `2aa33db93d5d422fe21a22dc9c5de0f7fe0a70cdacea7142c857f8ca8717e945` |
| `office/studio-malam.webp` | `2aec58d77fd06c9418508242b787fb2aecf0e8276bb0f960a98d5dbf48817806` |
| `otomasi/contoh-tulisan.png` | `630f7bc4556770db2610305e37e68b6aa60600b11779f1e5ff12b3faacbcb074` |

Skripnya hanya mengubah cahaya dan warna. Susunan ruang, furnitur, dan papan namanya sama dengan gambar asal, sehingga satu `studio.json` berlaku untuk keduanya. Koordinatnya memakai piksel gambar denah. Bila gambarnya diganti dengan resolusi atau susunan lain, `studio.json` harus diukur ulang. `cargo test -p cosmus-office-sim` menolak jalur yang menembus furnitur yang tercatat, dan `cargo test -p cosmus-desktop` menolak gambar yang ukurannya tidak cocok.
