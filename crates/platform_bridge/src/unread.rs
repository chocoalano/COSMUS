//! Keterangan COSMUS di tempat isi sebuah percakapan yang tidak terbaca.

/// Sebab sebuah percakapan tidak terbaca. Kosong bila teksnya memang isi percakapan.
pub fn unread_reason(text: &str) -> Option<&str> {
    let inside = text.trim().strip_prefix('[')?.strip_suffix(']').filter(|inside| !inside.contains('\n'))?;
    ["Tidak dibuka: ", "Tidak terbaca: "].iter().find_map(|start| inside.strip_prefix(start))
}

#[cfg(any(target_os = "macos", test))]
pub mod notes {
    pub const UNLISTED: &str = "[Tidak dibuka: namanya tidak ditemukan di daftar percakapan.]";
    pub const TWINS: &str = "[Tidak dibuka: ada lebih dari satu percakapan dengan nama ini.]";
    pub const REFUSED: &str = "[Tidak dibuka: barisnya tidak bisa dipastikan aman untuk diklik.]";
    pub const HALTED: &str =
        "[Tidak terbaca: judulnya tidak muncul atau jendelanya berubah, jadi pembacaan berhenti di sini.]";
    pub const LEFT: &str = "[Tidak dibuka: pembacaan sudah berhenti di percakapan sebelumnya.]";
}

#[cfg(test)]
mod tests {
    use super::{notes, unread_reason};

    #[test]
    fn every_note_gives_its_reason_and_a_message_does_not() {
        for note in [notes::UNLISTED, notes::TWINS, notes::REFUSED, notes::HALTED, notes::LEFT] {
            assert!(unread_reason(note).is_some_and(|reason| reason.ends_with('.')), "{note}");
        }
        for text in
            ["", "Budi: siap", "[Dibaca sebagian: isinya panjang.]", "[Tidak dibuka: a.]\nBudi: siap]"]
        {
            assert_eq!(unread_reason(text), None, "{text}");
        }
    }
}
