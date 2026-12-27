//! Frasa singkat: menyimpannya di Pengaturan, dan memakainya di kolom perintah. Frasa hanya mengganti tulisan di kolom
//! itu. Tidak ada tombol yang ditekan dari sini. Aturannya di `docs/14-fitur-deskdive.md` bagian K.

use cosmus_app_core::{
    Board, Part, Phrase,
    phrase::{MEANING_CHARS, PHRASE_CHARS, PHRASES, is_meaning, is_phrase},
    rules::Ability,
    spelled,
};
use gpui::{Context, Div, Entity, Role, Window, div, prelude::*, px};

use crate::{
    desk::Desk,
    shell::Shell,
    text::{Notice, Tone},
    text_field::{Kind, TextField},
    widgets::{Look, button, line, muted, panel, section},
};

const ABOUT: &str = "Simpan perintah yang sering Anda tulis di bawah beberapa kata, misalnya “laporan mingguan”. Tulis \
                     frasanya di kolom instruksi, catatan, atau tujuan, lalu tekan Pakai frasa untuk menggantinya \
                     dengan perintah lengkapnya.";
const IN_CHAT: &str = "Di chat Telegram yang boleh mengelola tim, cukup kirim frasanya sebagai satu pesan.";
const BAD_PHRASE: &str = "Frasanya satu baris, 2 sampai 80 karakter, dan tidak diawali garis miring.";
const BAD_MEANING: &str = "Perintah lengkapnya 1 sampai 2.000 karakter, dan tidak diawali garis miring.";
/// Awal perintah lengkapnya yang ikut tampil.
const SHOWN_CHARS: usize = 160;

/// Bagian Frasa singkat dari meja kerja.
pub(crate) struct PhraseDesk {
    is_adding: bool,
    phrase: Entity<TextField>,
    meaning: Entity<TextField>,
    /// Yang dihapus bila tombolnya ditekan sekali lagi.
    parting: Option<String>,
}

impl PhraseDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let phrase = |cx: &mut Context<TextField>| {
            TextField::new("nama-frasa", Kind::Text, "Frasa", "Misalnya: laporan mingguan", PHRASE_CHARS, cx)
        };
        let meaning = |cx: &mut Context<TextField>| {
            let hint =
                "Misalnya: Rangkum penjualan minggu ini dalam lima poin, lalu sebut yang perlu diputuskan.";
            TextField::new("arti-frasa", Kind::Lines, "Perintah lengkapnya", hint, MEANING_CHARS, cx)
        };
        Self { is_adding: false, phrase: cx.new(phrase), meaning: cx.new(meaning), parting: None }
    }

    pub fn leave(&mut self) {
        self.parting = None;
    }
}

fn shortened(meaning: &str) -> String {
    let whole = meaning.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = whole.chars().take(SHOWN_CHARS).collect();
    if short.len() < whole.len() { format!("{}…", short.trim_end()) } else { short }
}

// Memakai

impl Shell {
    /// Di bawah satu kolom perintah, hanya selama seluruh isinya sebuah frasa.
    pub(crate) fn phrase_button(
        &self,
        id: &'static str,
        field: &Entity<TextField>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let phrase = self.board()?.phrase_for(field.read(cx).text())?;
        let (meaning, field) = (phrase.meaning.clone(), field.clone());
        let about = format!("Diganti dengan: {}", shortened(&meaning));
        let fill = cx.listener(move |_, _, window, cx| {
            field.update(cx, |field, cx| field.set_text(&meaning, window, cx));
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(button(id, "Pakai frasa", Look::Secondary, true, fill))
                .child(div().flex_1().min_w(px(220.)).child(muted("frasa-keterangan", about))),
        )
    }

    // Menyimpan

    fn change_phrases(&mut self, change: impl FnOnce(&mut PhraseDesk), cx: &mut Context<Self>) {
        if let Some(Desk { phrases, .. }) = &mut self.desk {
            change(phrases);
            cx.notify();
        }
    }

    fn save_phrase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = self.desk.as_ref().map(|desk| &desk.phrases) else { return };
        let (phrase, meaning) =
            (desk.phrase.read(cx).text().to_owned(), desk.meaning.read(cx).text().to_owned());
        let wrong = if !is_phrase(&phrase) {
            Some(BAD_PHRASE)
        } else if !is_meaning(&meaning) {
            Some(BAD_MEANING)
        } else {
            None
        };
        if let Some(wrong) = wrong {
            self.notice = Some(Notice::new(Tone::Attention, wrong));
            return cx.notify();
        }
        let then = |shell: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            shell.close_phrase(window, cx);
            shell.notice = Some(Notice::new(Tone::Good, "Frasanya disimpan."));
        };
        self.act("Menyimpan frasa…", move |app| app.save_phrase(&phrase, &meaning), then, window, cx);
    }

    fn change_phrase(&mut self, phrase: &Phrase, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = self.desk.as_ref().map(|desk| &desk.phrases) else { return };
        for (field, text) in [(&desk.phrase, &phrase.phrase), (&desk.meaning, &phrase.meaning)] {
            field.update(cx, |field, cx| field.set_text(text, window, cx));
        }
        self.change_phrases(|desk| (desk.is_adding, desk.parting) = (true, None), cx);
    }

    /// Menutup isiannya, dan mengosongkannya untuk frasa berikutnya.
    fn close_phrase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = self.desk.as_ref().map(|desk| &desk.phrases) else { return };
        for field in [&desk.phrase, &desk.meaning] {
            field.update(cx, |field, cx| field.clear(window, cx));
        }
        self.change_phrases(|desk| desk.is_adding = false, cx);
    }

    /// Klik pertama bertanya, klik kedua menghapus.
    fn drop_phrase(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let is_sure = self.desk.as_ref().is_some_and(|desk| desk.phrases.parting.as_ref() == Some(&id));
        self.change_phrases(|desk| desk.parting = (!is_sure).then(|| id.clone()), cx);
        if is_sure {
            let then = |shell: &mut Self, (), _: &mut Window, _: &mut Context<Self>| {
                shell.notice = Some(Notice::new(Tone::Good, "Frasanya dihapus."));
            };
            self.act("Menghapus frasa…", move |app| app.remove_phrase(&id), then, window, cx);
        }
    }

    pub(crate) fn phrases_section(&self, board: &Board, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.desk.as_ref()?.phrases;
        let may_change = self.may(Ability::Automate);
        let rows: Vec<_> = board
            .phrases
            .iter()
            .enumerate()
            .map(|(index, phrase)| self.phrase_row(index, phrase, may_change, desk, cx))
            .collect();
        let section = section("frasa-judul", "Frasa singkat")
            .child(muted("frasa-bantuan", ABOUT))
            .when(self.offers(Part::Telegram), |section| section.child(muted("frasa-chat", IN_CHAT)))
            .when(rows.is_empty(), |section| section.child(line("tanpa-frasa", "Belum ada frasa.")))
            .children(rows);
        let add = cx.listener(|shell, _, _, cx| shell.change_phrases(|desk| desk.is_adding = true, cx));
        Some(match (may_change, desk.is_adding) {
            (false, _) => {
                let text = "Hanya pemilik dan admin ruang kerja yang bisa mengubahnya.";
                section.child(line("frasa-pemilik", text))
            }
            (true, true) => section.child(self.phrase_form(desk, cx)),
            (true, false) if board.phrases.len() >= PHRASES => {
                let text =
                    format!("Paling banyak {PHRASES} frasa. Hapus salah satu untuk menambah yang lain.");
                section.child(muted("frasa-penuh", text))
            }
            (true, false) => section.child(div().flex().child(button(
                "tambah-frasa",
                "Tambah frasa",
                Look::Secondary,
                self.busy.is_none(),
                add,
            ))),
        })
    }

    fn phrase_form(&self, desk: &PhraseDesk, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let save = button(
            "simpan-frasa",
            self.busy.unwrap_or("Simpan"),
            Look::Primary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.save_phrase(window, cx)),
        );
        let cancel = button(
            "batal-frasa",
            "Batal",
            Look::Secondary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.close_phrase(window, cx)),
        );
        panel()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(desk.phrase.clone())
            .child(desk.meaning.clone())
            .child(muted("frasa-ganti", "Menyimpan frasa yang sudah ada mengganti perintah lengkapnya."))
            .child(div().flex().flex_wrap().gap_3().child(save).child(cancel))
    }

    fn phrase_row(
        &self,
        index: usize,
        phrase: &Phrase,
        may_change: bool,
        desk: &PhraseDesk,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let name = spelled(&phrase.phrase).into_owned();
        let is_sure = desk.parting.as_ref() == Some(&phrase.id);
        let (id, wanted) = (phrase.id.clone(), phrase.clone());
        let change = button(
            format!("ubah-frasa-{index}"),
            "Ubah",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.change_phrase(&wanted, window, cx)),
        )
        .aria_label(format!("Ubah frasa {name}"));
        let remove = button(
            format!("hapus-frasa-{index}"),
            if is_sure { "Ya, hapus" } else { "Hapus" },
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.drop_phrase(id.clone(), window, cx)),
        )
        .aria_label(if is_sure {
            format!("Ya, hapus frasa {name}")
        } else {
            format!("Hapus frasa {name}")
        });
        let about = div()
            .flex_1()
            .min_w(px(220.))
            .flex()
            .flex_col()
            .gap_1()
            .child(line("nama", name.clone()))
            .child(muted("arti", shortened(&phrase.meaning)));
        div()
            .id(format!("frasa-{index}"))
            .role(Role::ListItem)
            .aria_label(name)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(about)
            .when(may_change, |row| row.child(change).child(remove))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_meaning_is_shortened_to_one_line() {
        assert_eq!(shortened("Satu\n  dua "), "Satu dua");
        let long = shortened(&"kata ".repeat(100));
        assert!(long.ends_with('…') && long.chars().count() <= SHOWN_CHARS + 1, "{long}");
    }
}
