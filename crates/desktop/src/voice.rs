//! Tombol **Bicara** di kolom perintah, **Bacakan** di hasil, dan bagian **Suara** di Pengaturan. Hasil dikte hanya mengisi
//! kolomnya. Tidak ada tombol yang ditekan dari sini. Aturannya di `docs/06-security.md` bagian "Suara".

use std::{cell::Cell, collections::HashSet};

use cosmus_app_core::{
    AppError, DeviceSettings, Halt, Hearing, OpenedWorkspace, Part,
    rules::{TITLE_CHARS, TaskStatus},
};
use gpui::{Context, Div, Entity, Subscription, Task, Window, div, prelude::*, px};
use tokio::sync::mpsc;

use crate::{
    feed::Snapshot,
    preferences::switch,
    shell::{AbortOnDrop, Shell},
    text::{self, Notice, Tone},
    text_field::TextField,
    widgets::{Look, MARGIN, button, muted, notice, section, text as words},
};

const LISTENING: &str = "Mendengarkan. Tulisannya muncul di kolom ini, dan belum ada yang dimulai.";
const READING: &str = "Membacakan hasil tugas.";

#[derive(Default)]
pub(crate) struct VoiceDesk {
    /// Bisa mendengar dan bisa membacakan. Kosong sampai OS menjawab.
    known: Option<(Hearing, bool)>,
    is_preparing: bool,
    listening: Option<Listening>,
    /// Alasan dikte yang terakhir berakhir sendiri, di bawah kolomnya.
    ended: Option<(gpui::EntityId, Halt)>,
    reading: Option<Reading>,
    /// Instruksi yang sedang ditulis pernah diisi dengan bicara.
    has_dictated: bool,
    /// Tugas yang instruksinya didikte dan hasilnya belum siap. Hilang saat COSMUS terkunci atau ditutup.
    awaited: HashSet<String>,
    /// Tombol **Selesai bicara** ikut tergambar. Mikrofon tanpa tombol berhenti yang terlihat dimatikan.
    is_drawn: Cell<bool>,
}

struct Listening {
    field: Entity<TextField>,
    /// Melepasnya mematikan mikrofonnya.
    _job: AbortOnDrop,
    _writing: Task<()>,
    _typed: Subscription,
}

struct Reading {
    _job: AbortOnDrop,
    _waiting: Task<()>,
}

/// Judul dari kalimat pertama hasil dikte, untuk tugas yang judulnya masih kosong.
fn title_of(said: &str) -> String {
    let first = said.trim().split_inclusive(['.', '!', '?', '\n']).next().unwrap_or_default();
    let first = first.trim_end_matches(['.', '!', '?', '\n', ' ']);
    let mut title = String::new();
    for word in first.split_whitespace() {
        if title.chars().count() + word.chars().count() + 1 > TITLE_CHARS.min(80) {
            break;
        }
        if !title.is_empty() {
            title.push(' ');
        }
        title.push_str(word);
    }
    title
}

impl VoiceDesk {
    pub(crate) fn hearing(&self) -> Option<Hearing> {
        self.known.map(|(hearing, _)| hearing)
    }

    pub(crate) fn is_ready(&self) -> bool {
        self.hearing() == Some(Hearing::Ready)
    }

    pub(crate) const fn is_preparing(&self) -> bool {
        self.is_preparing
    }
}

impl Shell {
    /// Menanyakan kemampuan perangkatnya. Jawaban OS bisa lambat, jadi tidak pernah ditunggu layar.
    pub(crate) fn ask_voice(&mut self, cx: &mut Context<Self>) {
        if !self.offers(Part::Voice) {
            return;
        }
        let app = self.feed.app.clone();
        let job = self.runtime.spawn_blocking(move || (app.hearing(), app.can_read_aloud()));
        cx.spawn(async move |this, cx| {
            if let Ok(known) = job.await {
                let _ = this.update(cx, |shell, cx| {
                    shell.voice.known = Some(known);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // Bicara

    /// Tombol di bawah satu kolom perintah. Tidak ada bila perangkatnya tidak bisa mendengar.
    pub(crate) fn talk_button(
        &self,
        id: &'static str,
        field: &Entity<TextField>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let voice = &self.voice;
        voice.known.filter(|(hearing, _)| *hearing != Hearing::Unsupported)?;
        let is_here = voice.listening.as_ref().is_some_and(|listening| listening.field == *field);
        let ended = voice
            .ended
            .filter(|(ended, _)| *ended == field.entity_id())
            .and_then(|(_, halt)| text::halt(halt));
        let row = div().flex().flex_wrap().items_center().gap_3();
        if is_here {
            voice.is_drawn.set(true);
            let stop = cx.listener(|shell, _, _, _| shell.feed.app.end_dictation());
            return Some(
                row.child(button(id, "Selesai bicara", Look::Chosen, true, stop))
                    .child(muted("bicara-keterangan", LISTENING)),
            );
        }
        let wanted = field.clone();
        let start = cx.listener(move |shell, _, window, cx| shell.talk(wanted.clone(), window, cx));
        Some(
            row.child(button(id, "Bicara", Look::Secondary, voice.listening.is_none(), start))
                .children(ended.map(|why| muted("bicara-keterangan", why))),
        )
    }

    fn talk(&mut self, field: Entity<TextField>, window: &mut Window, cx: &mut Context<Self>) {
        self.voice.ended = None;
        self.voice.reading = None;
        if self.voice.hearing().is_some_and(|hearing| hearing != Hearing::Ready) {
            // Bilahnya menjelaskan yang kurang, dan tombol untuk menyiapkannya ada di sana.
            return self.converse(window, cx);
        }
        self.drop_dialogue(cx);
        if !field.update(cx, |field, cx| field.begin_speech(cx)) {
            return;
        }
        let (tell, mut heard) = mpsc::unbounded_channel::<String>();
        let app = self.feed.app.clone();
        let job = self.runtime.spawn(async move { app.dictate(|said| _ = tell.send(said.to_owned())).await });
        let abort = AbortOnDrop(job.abort_handle());
        let writing = cx.spawn_in(window, async move |this, cx| {
            while let Some(said) = heard.recv().await {
                let write = |shell: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    shell.write_said(&said, window, cx);
                };
                if this.update_in(cx, write).is_err() {
                    return;
                }
            }
            let ended = job.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if let Ok(ended) = ended {
                    shell.end_talk(ended, window, cx);
                }
            });
        });
        // Yang mengetik di kolomnya mengambil alih, dan mikrofonnya mati.
        let typed = cx.observe(&field, |shell, field, cx| {
            if !field.read(cx).is_hearing() {
                shell.drop_talk(cx);
            }
        });
        self.voice.is_drawn.set(true);
        self.voice.listening = Some(Listening { field, _job: abort, _writing: writing, _typed: typed });
        cx.notify();
    }

    fn write_said(&mut self, said: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.voice.listening.as_ref().map(|listening| listening.field.clone()) else {
            return;
        };
        field.update(cx, |field, cx| field.hears(said, window, cx));
        if self.desk.as_ref().is_some_and(|desk| desk.instructions == field) {
            self.voice.has_dictated = true;
        }
    }

    fn end_talk(&mut self, ended: Result<Halt, AppError>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(listening) = self.voice.listening.take() else { return };
        let field = listening.field.clone();
        // Pengamatnya dilepas dulu, supaya akhir yang biasa tidak dianggap ketikan.
        drop(listening);
        field.update(cx, |field, cx| field.end_speech(cx));
        match ended {
            Ok(halt) => self.voice.ended = Some((field.entity_id(), halt)),
            Err(error) => {
                self.note(&error);
                self.ask_voice(cx);
            }
        }
        self.name_dictated_task(&field, window, cx);
        cx.notify();
    }

    fn name_dictated_task(&mut self, field: &Entity<TextField>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = self.desk.as_ref().filter(|desk| desk.instructions == *field) else { return };
        let title = title_of(field.read(cx).text());
        if desk.title.read(cx).text().trim().is_empty() && !title.is_empty() {
            desk.title.update(cx, |field, cx| field.set_text(&title, window, cx));
        }
    }

    /// Mikrofonnya mati sekarang juga. Yang sudah tertulis tetap ada.
    pub(crate) fn drop_talk(&mut self, cx: &mut Context<Self>) {
        if let Some(listening) = self.voice.listening.take() {
            let field = listening.field.clone();
            drop(listening);
            // Bisa dipanggil dari kolom itu sendiri, jadi menunggu gilirannya.
            cx.defer(move |cx| field.update(cx, |field, cx| field.end_speech(cx)));
            cx.notify();
        }
    }

    /// Dipanggil sebelum layarnya digambar.
    pub(crate) fn before_drawing_voice(&self) {
        self.voice.is_drawn.set(false);
    }

    /// Dipanggil sesudah layarnya digambar. Halaman yang berganti, isian yang ditutup, dan layar terkunci semuanya
    /// menghilangkan tombol berhentinya.
    pub(crate) fn after_drawing_voice(&mut self, cx: &mut Context<Self>) {
        if self.voice.listening.is_some() && !self.voice.is_drawn.get() {
            self.drop_talk(cx);
        }
    }

    /// Instruksi yang didikte sudah menjadi tugas.
    pub(crate) fn dictated_task(&mut self, task_id: &str) {
        if std::mem::take(&mut self.voice.has_dictated) {
            self.voice.awaited.insert(task_id.to_owned());
        }
    }

    pub(crate) fn forget_dictation(&mut self) {
        self.voice.has_dictated = false;
    }

    // Bacakan

    pub(crate) fn can_read_aloud(&self) -> bool {
        self.voice.known.is_some_and(|(_, can_read)| can_read)
    }

    /// `run_id` hasil yang tampil.
    pub(crate) fn read_aloud(&mut self, run_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_talk(cx);
        self.drop_dialogue(cx);
        // Yang lama dilepas dulu, supaya pembacanya tidak menunggu.
        self.voice.reading = None;
        let app = self.feed.app.clone();
        let job = self.runtime.spawn(async move { app.read_result(&run_id).await });
        let abort = AbortOnDrop(job.abort_handle());
        let waiting = cx.spawn_in(window, async move |this, cx| {
            let ended = job.await;
            let _ = this.update_in(cx, |shell, _, cx| {
                shell.voice.reading = None;
                if let Ok(Err(error)) = ended {
                    shell.note(&error);
                }
                cx.notify();
            });
        });
        self.voice.reading = Some(Reading { _job: abort, _waiting: waiting });
        cx.notify();
    }

    pub(crate) fn stop_reading(&mut self) {
        self.voice.reading = None;
    }

    /// Di atas halaman mana pun selama masih membacakan.
    pub(crate) fn reading_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.voice.reading.as_ref()?;
        let stop = cx.listener(|shell, _, _, cx| {
            shell.voice.reading = None;
            cx.notify();
        });
        Some(
            div()
                .flex_none()
                .px(px(MARGIN))
                .pt(px(MARGIN))
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w_0().child(words("membacakan", READING)))
                .child(button("berhenti-membaca", "Berhenti membaca", Look::Secondary, true, stop)),
        )
    }

    /// Membacakan hasil tugas yang didikte begitu siap, bila orangnya menyalakannya. Terkunci membatalkan semuanya.
    pub(crate) fn sync_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else { return };
        if snapshot.status.lock.is_some() || snapshot.opened.is_none() {
            self.voice.awaited.clear();
            self.voice.has_dictated = false;
            self.voice.reading = None;
            self.drop_dialogue(cx);
            return self.drop_talk(cx);
        }
        let reads = snapshot.settings.reads_dictated && self.can_read_aloud();
        let ready = |opened: &OpenedWorkspace| {
            let is_ready = |id: &&String| {
                opened.board.tasks.iter().any(|task| task.id == **id && task.status == TaskStatus::Review)
            };
            self.voice.awaited.iter().find(is_ready).cloned()
        };
        let Some(task_id) = snapshot.opened.as_ref().and_then(ready) else { return };
        if !reads {
            self.voice.awaited.remove(&task_id);
        } else if self.voice.listening.is_none() && self.voice.reading.is_none() && !self.is_conversing() {
            self.voice.awaited.remove(&task_id);
            if let Some(run_id) = self.feed.app.latest_result(&task_id) {
                self.read_aloud(run_id, window, cx);
            }
        }
    }

    // Pengaturan

    pub(crate) fn voice_section(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Option<Div> {
        let (hearing, can_read) = self.voice.known?;
        if hearing == Hearing::Unsupported && !can_read {
            return None;
        }
        let current = snapshot.settings;
        let wanted = DeviceSettings { reads_dictated: !current.reads_dictated, ..current };
        let label = match (self.voice.is_preparing, hearing) {
            (true, _) => Some("Menyiapkan…"),
            (false, Hearing::Unprepared) => Some("Siapkan suara"),
            (false, Hearing::Denied) => Some("Periksa lagi"),
            (false, Hearing::Ready | Hearing::Unsupported) => None,
        };
        Some(
            section("suara-judul", "Suara")
                .child(muted(
                    "suara-bantuan",
                    "Tekan Bicara di bagian atas, ucapkan tugasnya, lalu jawabannya dibacakan. Bicara di bawah sebuah \
                     kolom hanya mengisi kolom itu. Suaranya dikenali di Mac ini, tidak disimpan, dan tidak dikirim. \
                     Menyetujui selalu lewat tombol, tidak pernah dengan suara.",
                ))
                .when(self.hears_from_afar, |section| {
                    section.child(muted(
                        "suara-pintasan",
                        "Dari aplikasi lain: tekan Control-Option-Command-B, atau pilih Bicara dengan COSMUS di menu \
                         COSMUS pada bilah menu.",
                    ))
                })
                .child(notice("suara-keadaan", &text::hearing(hearing)))
                .children(label.map(|label| {
                    let is_ready = !self.voice.is_preparing;
                    let prepare = cx.listener(|shell, _, window, cx| shell.prepare_voice(window, cx));
                    div().flex().child(button("siapkan-suara", label, Look::Secondary, is_ready, prepare))
                }))
                .when(can_read, |section| {
                    section.child(switch(
                        "bacakan-dikte",
                        "Bacakan hasil tugas yang saya dikte",
                        "Begitu hasilnya siap ditinjau, selama COSMUS tidak terkunci. Orang di sekitar Anda ikut \
                         mendengarnya. Hasil lain hanya dibacakan bila Anda menekan Bacakan.",
                        current.reads_dictated,
                        self.busy.is_none(),
                        cx.listener(move |shell, _, window, cx| shell.change_settings(wanted, window, cx)),
                    ))
                }),
        )
    }

    /// Meminta izin dan paket bahasanya. Bisa beberapa menit, jadi tombol lain tidak ikut menunggu.
    pub(crate) fn prepare_voice(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.voice.is_preparing {
            return;
        }
        self.voice.is_preparing = true;
        self.notice = None;
        let app = self.feed.app.clone();
        let job = self.runtime.spawn_blocking(move || (app.prepare_voice(), app.can_read_aloud()));
        cx.spawn_in(window, async move |this, cx| {
            let done = job.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.voice.is_preparing = false;
                match done {
                    Ok((Ok(hearing), can_read)) => {
                        shell.voice.known = Some((hearing, can_read));
                        if hearing == Hearing::Unprepared {
                            let text = "Paket bahasanya belum terpasang. Periksa sambungan internet, lalu coba lagi.";
                            shell.notice = Some(Notice::new(Tone::Attention, text));
                        }
                    }
                    Ok((Err(error), _)) => shell.note(&error),
                    Err(_) => shell.note(&AppError::NoVoice),
                }
                shell.voice_changed(window, cx);
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_comes_from_the_first_sentence() {
        assert_eq!(title_of("Ringkas laporan minggu ini. Kirim ke saya."), "Ringkas laporan minggu ini");
        assert_eq!(title_of("  "), "");
        let long = title_of(&"kata ".repeat(60));
        assert!(long.chars().count() <= 80 && long.ends_with("kata"), "{long}");
    }
}
