//! Frasa singkat milik ruang kerja. Yang memakainya hanya menerima tulisan, tidak pernah perintah.

use cosmus_domain::work::Ability;

use crate::{AppError, AppService};

impl AppService {
    /// Menyimpan frasa baru, atau mengganti isi frasa yang sudah ada.
    pub fn save_phrase(&self, phrase: &str, meaning: &str) -> Result<(), AppError> {
        self.change(Ability::Automate, "phrase.save", |workspace, by| {
            workspace.save_phrase(by, phrase, meaning)
        })
    }

    pub fn remove_phrase(&self, id: &str) -> Result<(), AppError> {
        self.change(Ability::Automate, "phrase.remove", |workspace, by| workspace.remove_phrase(by, id))
    }
}
