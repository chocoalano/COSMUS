//! Keterangan COSMUS di tempat isi sebuah percakapan yang tidak terbaca.

pub use cosmus_domain::errand::unread_reason;

#[cfg(any(target_os = "macos", test))]
pub mod notes {
    pub const UNLISTED: &str = "[Tidak dibuka: namanya tidak ditemukan di daftar percakapan.]";
    pub const TWINS: &str = "[Tidak dibuka: ada lebih dari satu percakapan dengan nama ini.]";
    pub const REFUSED: &str = "[Tidak dibuka: barisnya tidak bisa dipastikan aman untuk diklik.]";
    pub const HALTED: &str =
        "[Tidak terbaca: judulnya tidak muncul atau jendelanya berubah, jadi pembacaan berhenti di sini.]";
    pub const IN_USE: &str =
        "[Tidak terbaca: mouse atau papan ketik sedang dipakai orangnya, jadi pembacaan berhenti di sini.]";
    pub const LEFT: &str = "[Tidak dibuka: pembacaan sudah berhenti di percakapan sebelumnya.]";
}

#[cfg(test)]
mod tests {
    use super::{notes, unread_reason};

    #[test]
    fn every_note_gives_its_reason_and_a_message_does_not() {
        let all = [notes::UNLISTED, notes::TWINS, notes::REFUSED, notes::HALTED, notes::IN_USE, notes::LEFT];
        for note in all {
            assert!(unread_reason(note).is_some_and(|reason| reason.ends_with('.')), "{note}");
        }
        for text in
            ["", "Budi: siap", "[Dibaca sebagian: isinya panjang.]", "[Tidak dibuka: a.]\nBudi: siap]"]
        {
            assert_eq!(unread_reason(text), None, "{text}");
        }
    }
}
