//! Pantau layar di halaman Workflow: memilih tempat, syarat, dan lamanya, menyetujuinya satu kali, lalu mengikutinya.
//! Yang melihat dan menilai syaratnya ada di `cosmus_app_core`, bukan di sini. Aturannya di `docs/06-security.md`
//! bagian "Pantau layar".

use std::sync::Arc;

use cosmus_app_core::{
    Action, AppError, AppGrant, Board, Confirmation, Until, Vigil, VigilPreview, VigilRun,
    automation::{LABEL_CHARS, VIGIL_TEXTS, VIGILS_AT_ONCE},
    can_watch, is_watching,
    rules::Ability,
    spelled,
};
use cosmus_presence::Reason;
use gpui::{AnyElement, ClickEvent, Context, Div, Entity, Window, div, prelude::*, px};

use crate::{
    feed::Feed,
    flows::{FlowDesk, Shown, outside},
    review::{Review, detail, literal},
    safekeeping::{Said, confirm, said},
    shell::{Goal, Screen, Shell},
    tasks::{labelled, radio},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    widgets::{self, Look, button, chip, choice_row, fact, group, line, muted, panel, title},
};

/// Lamanya, dalam menit.
const SPANS: [(&str, u16); 3] = [("30 menit", 30), ("2 jam", 120), ("8 jam", 480)];
/// Menit tanpa perubahan. Semuanya lebih pendek dari lama yang terpendek.
const STILL: [u16; 3] = [2, 5, 15];
const WISHES: [(Wish, &str); 3] = [
    (Wish::Appears, "Muncul tulisan"),
    (Wish::Gone, "Tulisan hilang"),
    (Wish::Still, "Isinya berhenti berubah"),
];

const HOW: &str = "COSMUS melihatnya setiap 15 detik tanpa menyentuh mouse, papan ketik, atau jendela Anda. Yang terbaca \
                   dibandingkan di perangkat ini, tidak dikirim ke model mana pun, dan tidak disimpan.";
const KEPT: &str =
    "Yang disimpan hanya satu baris yang cocok, selama tujuh hari, dan hanya tampil di halaman pantauannya.";
const TOLD: &str = "Begitu syaratnya terpenuhi, Anda dikabari lewat pemberitahuan, Kotak masuk, dan chat Telegram yang \
                    mengelola tim. Kabarnya hanya menyebut nama aplikasinya. Tidak ada tugas atau langkah yang dimulai \
                    dengan sendirinya.";
const WAYS_TO_STOP: &str = "Pantauannya tetap berjalan saat COSMUS terkunci, dan menunggu selama layar komputernya terkunci \
                            atau jendelanya tidak ada. Berakhir bila Anda menghentikannya, menekan Hentikan otomasi, \
                            mengubah izin aplikasinya, keluar dari akun, atau menutup COSMUS.";

/// Yang ditunggu, sebelum rinciannya ditulis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wish {
    Appears,
    Gone,
    Still,
}

/// Jendela dan kolom yang terlihat di satu aplikasi.
struct Places {
    target_id: String,
    found: Vec<Action>,
    /// Nomor di `found`.
    chosen: usize,
}

/// Bagian Pantau layar dari meja kerja.
pub(crate) struct VigilDesk {
    wish: Wish,
    /// Satu tulisan tiap baris.
    texts: Entity<TextField>,
    /// Nomor di [`STILL`] dan [`SPANS`].
    still: usize,
    span: usize,
    places: Option<Places>,
    pub asking: Option<Asking>,
}

/// Persetujuan yang sedang dibaca.
pub(crate) struct Asking {
    preview: Arc<VigilPreview>,
    pub review: Review,
}

impl VigilDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let label = "Tulisan yang ditunggu";
        let example = "Misalnya: selesai";
        let chars = VIGIL_TEXTS * (LABEL_CHARS + 1);
        let field = |cx: &mut Context<TextField>| {
            TextField::new("tulisan-pantauan", Kind::Lines, label, example, chars, cx).rows(3)
        };
        Self { wish: Wish::Appears, texts: cx.new(field), still: 1, span: 1, places: None, asking: None }
    }

    /// Yang terlihat di aplikasinya bisa sudah lain saat halamannya dibuka lagi. Syarat yang sedang ditulis tetap ada.
    pub fn leave(&mut self) {
        (self.asking, self.places) = (None, None);
    }

    fn places_in(&self, target_id: &str) -> Option<&Places> {
        self.places.as_ref().filter(|places| places.target_id == target_id && !places.found.is_empty())
    }

    fn until(&self, cx: &gpui::App) -> Until {
        let text = self.texts.read(cx).text();
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty()).map(ToOwned::to_owned);
        match self.wish {
            Wish::Appears => Until::Appears { texts: lines.collect() },
            Wish::Gone => Until::Gone { text: text.trim().to_owned() },
            Wish::Still => Until::Still { minutes: STILL[self.still] },
        }
    }
}

// Tindakan

impl Shell {
    fn change_vigils(&mut self, change: impl FnOnce(&mut VigilDesk), cx: &mut Context<Self>) {
        self.change_flows(|flows| change(&mut flows.vigils), cx);
    }

    /// Membaca nama jendela dan kolomnya satu kali, supaya orangnya bisa memilih.
    fn find_places(&mut self, target_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = target_id.clone();
        let work = async move |feed: Arc<Feed>| feed.app.vigil_places(&wanted).await;
        let then = |shell: &mut Self,
                    found: Result<Vec<Action>, AppError>,
                    _: &mut Window,
                    cx: &mut Context<Self>| {
            match found {
                Ok(found) if found.is_empty() => {
                    let text = "Belum ada jendela atau kolom yang bisa dibaca di aplikasi itu. Buka jendelanya, lalu \
                                coba lagi.";
                    shell.notice = Some(Notice::new(Tone::Attention, text));
                }
                Ok(found) => {
                    let places = Places { target_id, found, chosen: 0 };
                    shell.change_vigils(|vigils| vigils.places = Some(places), cx);
                }
                Err(error) => shell.note(&error),
            }
        };
        self.run_async("Melihat aplikasinya…", work, then, window, cx);
    }

    /// Menyusun persetujuannya. Tempatnya dicari lagi, dan isinya belum dibaca.
    fn preview_vigil(&mut self, target_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(vigils) = self.desk.as_ref().map(|desk| &desk.flows.vigils) else { return };
        let Some(places) = vigils.places_in(&target_id) else { return };
        let (action, until) = (places.found[places.chosen].clone(), vigils.until(cx));
        let minutes = SPANS[vigils.span].1;
        let work =
            async move |feed: Arc<Feed>| feed.app.preview_vigil(&target_id, &action, &until, minutes).await;
        let then = |shell: &mut Self,
                    preview: Result<VigilPreview, AppError>,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            let preview = match preview {
                Ok(preview) => Arc::new(preview),
                Err(error) => return shell.note(&error),
            };
            // Selama disiapkan, pengguna bisa sudah pindah halaman.
            if shell.screen() == Screen::Workflows {
                let asking = Asking { preview, review: Review::new(None, window, cx) };
                shell.change_vigils(|vigils| vigils.asking = Some(asking), cx);
            }
        };
        self.run_async("Melihat aplikasinya…", work, then, window, cx);
    }

    pub(crate) fn close_vigil(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.desk.as_mut().and_then(|desk| desk.flows.vigils.asking.take()).is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Persetujuan yang disiapkan sebelum penghentian tidak berlaku lagi.
    pub(crate) fn drop_stale_vigil(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_automation_stopped() {
            self.close_vigil(window, cx);
        }
    }

    fn accept_vigil(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let asking = self.desk.as_ref().and_then(|desk| desk.flows.vigils.asking.as_ref());
        let Some(asking) = asking.filter(|asking| asking.review.accepts(event, now)) else { return };
        let preview = asking.preview.clone();
        let id = preview.id().to_owned();
        if self.needs_pin() {
            self.show_in_workflows(Shown::Vigil(id), cx);
            self.open_browser(Goal::Vigil(preview), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, preview.act(), &reason(preview.vigil()))?;
            Ok(start(feed, &preview, proof))
        };
        let then = move |shell: &mut Self,
                         result: Result<Said, Notice>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            // Verifikasi yang dibatalkan tidak mengubah apa pun, jadi persetujuannya tetap terbuka.
            let started = match result {
                Ok(started) => started,
                Err(refusal) => return shell.notice = Some(refusal),
            };
            shell.close_vigil(window, cx);
            if started.is_ok() {
                if let Some(desk) = &shell.desk {
                    desk.flows.vigils.texts.update(cx, |field, cx| field.clear(window, cx));
                }
                shell.show_in_workflows(Shown::Vigil(id), cx);
            }
            shell.notice = said(started);
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    fn stop_vigil(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.act("Menghentikan…", move |app| app.stop_vigil(&id), |_, (), _, _| {}, window, cx);
    }
}

pub(crate) fn start(feed: &Feed, preview: &VigilPreview, proof: Confirmation) -> Said {
    feed.app.start_vigil(preview, proof).map_err(|error| text::app_error(&error))?;
    let app = spelled(&preview.vigil().target.name);
    Ok(Notice::new(Tone::Good, format!("{app} dipantau. Anda boleh memakai komputernya seperti biasa.")))
}

/// Kalimat di dialog bukti kehadiran milik OS.
fn reason(vigil: &Vigil) -> String {
    let span = text::span(vigil.minutes);
    let exact = format!("mengizinkan COSMUS membaca {} berulang kali selama {span}", vigil.target.name);
    if Reason::new(&exact).is_ok() {
        exact
    } else {
        format!("mengizinkan COSMUS membaca satu aplikasi berulang kali selama {span}")
    }
}

/// Aplikasi ini boleh dibaca, jadi bisa dipantau.
pub(crate) fn is_watchable(target: &AppGrant) -> bool {
    target.is_enabled && can_watch(&target.allowed)
}

// Gambar

impl Shell {
    /// Kartu untuk memulai satu pantauan di aplikasi yang sudah diizinkan.
    pub(crate) fn vigil_card(
        &self,
        flows: &FlowDesk,
        board: &Board,
        target: &AppGrant,
        cx: &mut Context<Self>,
    ) -> Div {
        let (vigils, is_ready) = (&flows.vigils, self.busy.is_none());
        let app = spelled(&target.name).into_owned();
        let about = format!(
            "Pilih satu jendela atau kolom di {app} dan apa yang Anda tunggu. COSMUS mengabari Anda begitu itu \
             terjadi. {HOW}"
        );
        let card = panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading("pantau-judul", "Pantau layar"))
            .child(muted("pantau-bantuan", about));
        let places = vigils.places_in(&target.id);
        let id = target.id.clone();
        let look = button(
            "pantau-lihat",
            match (self.busy, places) {
                (Some(busy), None) => busy,
                (_, None) => "Pilih yang dipantau",
                (_, Some(_)) => "Lihat lagi",
            },
            if places.is_some() { Look::Plain } else { Look::Secondary },
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.find_places(id.clone(), window, cx)),
        );
        let Some(places) = places else {
            return card.child(div().flex().child(look));
        };
        let rows = places.found.iter().enumerate().map(|(index, place)| {
            radio(
                format!("tempat-{index}"),
                text::vigil_place(place),
                places.chosen == index,
                cx.listener(move |shell, _, _, cx| {
                    let choose = |vigils: &mut VigilDesk| {
                        if let Some(places) = &mut vigils.places {
                            places.chosen = index;
                        }
                    };
                    shell.change_vigils(choose, cx);
                }),
            )
        });
        let rows: Vec<_> = rows.collect();
        let wishes = WISHES.iter().enumerate().map(|(index, (wish, name))| {
            radio(
                format!("tunggu-{index}"),
                *name,
                vigils.wish == *wish,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_vigils(|vigils| vigils.wish = WISHES[index].0, cx);
                }),
            )
        });
        let wishes: Vec<_> = wishes.collect();
        let still = STILL.iter().enumerate().map(|(index, minutes)| {
            radio(
                format!("diam-{index}"),
                text::span(*minutes),
                vigils.still == index,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_vigils(|vigils| vigils.still = index, cx);
                }),
            )
        });
        let still: Vec<_> = still.collect();
        let spans = SPANS.iter().enumerate().map(|(index, (name, _))| {
            radio(
                format!("lama-{index}"),
                *name,
                vigils.span == index,
                cx.listener(move |shell, _, _, cx| shell.change_vigils(|vigils| vigils.span = index, cx)),
            )
        });
        let spans: Vec<_> = spans.collect();
        let has_text = !vigils.texts.read(cx).text().trim().is_empty();
        let is_complete = vigils.wish == Wish::Still || has_text;
        let is_full = board.vigils.iter().filter(|vigil| is_watching(vigil)).count() >= VIGILS_AT_ONCE;
        let is_stopped = self.is_automation_stopped();
        let id = target.id.clone();
        let review = button(
            "tinjau-pantauan",
            self.busy.unwrap_or("Tinjau dan mulai"),
            Look::Primary,
            is_ready && is_complete && !is_full && !is_stopped,
            cx.listener(move |shell, _, window, cx| shell.preview_vigil(id.clone(), window, cx)),
        );
        let hint = if is_stopped {
            "Otomasi sedang berhenti. Tekan Aktifkan otomasi dulu di atas."
        } else if is_full {
            "Sudah ada tiga pantauan yang berjalan. Hentikan salah satunya dulu."
        } else if !is_complete {
            "Tulis dulu tulisan yang ditunggu."
        } else {
            "Sesudah ini Anda membaca persetujuannya. Jendelanya belum dibaca sebelum Anda menyetujuinya."
        };
        let explained = match vigils.wish {
            Wish::Appears => {
                "Satu tulisan tiap baris, paling banyak tiga. Cukup salah satunya yang muncul. Huruf besar dan kecil \
                 dianggap sama, dan tulisan yang sudah ada sekarang tidak dihitung."
            }
            Wish::Gone => "Satu tulisan. Terpenuhi sesudah tulisan itu pernah terlihat, lalu tidak ada lagi.",
            Wish::Still => "Terpenuhi bila isinya sama terus selama waktu ini.",
        };
        card.child(labelled("tempat-label", "Yang dipantau", group("tempat", "Yang dipantau").children(rows)))
            .child(labelled(
                "tunggu-label",
                "Kabari saya bila",
                group("tunggu", "Kabari saya bila").children(wishes),
            ))
            .when(vigils.wish == Wish::Still, |card| {
                card.child(labelled(
                    "diam-label",
                    "Tidak berubah selama",
                    group("diam", "Tidak berubah selama").children(still),
                ))
            })
            .when(vigils.wish != Wish::Still, |card| card.child(vigils.texts.clone()))
            .child(muted("tunggu-bantuan", explained))
            .child(labelled("lama-label", "Paling lama", group("lama", "Paling lama").children(spans)))
            .child(div().flex().flex_wrap().gap_3().child(review).child(look))
            .child(muted("pantau-keterangan", hint))
    }

    pub(crate) fn vigil_page(&self, asking: &Asking, cx: &mut Context<Self>) -> AnyElement {
        let vigil = asking.preview.vigil();
        let target = &vigil.target;
        let app = spelled(&target.name).into_owned();
        let headline = format!("Pantau {app}?");
        let about = format!(
            "Satu persetujuan ini membuat COSMUS membaca satu tempat di {app} berulang kali, paling lama {}.",
            text::span(vigil.minutes)
        );
        let content = div()
            .child(detail("aplikasi", "Aplikasi", app))
            .child(detail("identitas", "Identitas", target.app.id.clone()))
            .child(detail("penanda", "Penanda tangan", text::signer(&target.app.signer)))
            .child(detail("tempat", "Yang dibaca", text::vigil_place(&vigil.action)))
            .child(detail("syarat", "Kabari bila", text::vigil_until(&vigil.until)))
            .child(detail("lama", "Paling lama", text::span(vigil.minutes)))
            .children(vigil.until.texts().iter().enumerate().map(|(index, text)| {
                div()
                    .id(("tulisan", index))
                    .child(muted("tulisan-label", format!("Tulisan {}", index + 1)))
                    .child(literal("tulisan-isi", spelled(text).into_owned()))
            }))
            .child(muted("cara", HOW))
            .child(muted("simpan", KEPT))
            .child(muted("kabar", TOLD))
            .child(muted("berhenti", WAYS_TO_STOP));
        let refuse = button(
            "batal-pantauan",
            "Batal",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.close_vigil(window, cx)),
        );
        let on_accept = cx.listener(|shell, event, window, cx| shell.accept_vigil(event, window, cx));
        let label = self.busy.unwrap_or("Setujui dan mulai");
        let accept = |is_read| button("mulai-pantauan", label, Look::Primary, is_read, on_accept);
        self.review_page("persetujuan-pantauan", format!("Persetujuan: {headline}"), cx)
            .child(title("judul", headline).flex_none().text_size(px(26.)).line_height(px(34.)))
            .child(muted("tentang", about).flex_none().max_w(px(760.)))
            .child(asking.review.pane("isi-pantauan", "Yang akan disetujui", content))
            .child(self.review_actions(&asking.review, "menyetujui", refuse, None, accept, cx))
            .into_any_element()
    }

    /// Pantauan terbaru di daftar kiri.
    pub(crate) fn vigil_list(
        &self,
        board: &Board,
        shown: &Shown,
        is_ready: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if board.vigils.is_empty() {
            return None;
        }
        let rows = board.vigils.iter().enumerate().map(|(index, vigil)| {
            let (id, state) = (vigil.id.clone(), text::vigil_status(vigil));
            let (name, at) =
                (spelled(&vigil.vigil.target.name).into_owned(), text::when(vigil.started_at_ms));
            choice_row(
                format!("pantauan-{index}"),
                format!("{name}, {}, {at}", state.text),
                *shown == Shown::Vigil(vigil.id.clone()),
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    _ = shell.show_in_workflows(Shown::Vigil(id.clone()), cx);
                }),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
            .child(muted("waktu", at).text_size(px(13.)))
        });
        let rows: Vec<_> = rows.collect();
        Some(div().flex().flex_col().gap_2().child(muted("pantauan-label", "Pantau layar")).children(rows))
    }

    pub(crate) fn vigil_panel(&self, vigil: &VigilRun, cx: &mut Context<Self>) -> Div {
        let app = spelled(&vigil.vigil.target.name).into_owned();
        let is_on = is_watching(vigil);
        let stop = (is_on && self.may(Ability::ChangeWork)).then(|| {
            let id = vigil.id.clone();
            button(
                "hentikan-pantauan",
                self.busy.unwrap_or("Hentikan pantauan"),
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| shell.stop_vigil(id.clone(), window, cx)),
            )
        });
        let looked = vigil.looked_at_ms.map_or_else(
            || "Belum pernah".into(),
            |at| format!("{} · {} kali", text::when(at), text::number(vigil.looks.into())),
        );
        let (until_label, until) = match vigil.ended_at_ms {
            Some(at) => ("Berakhir", text::when(at)),
            None => ("Berakhir paling lambat", text::when(vigil.ends_at_ms)),
        };
        let seen = match (&vigil.seen, vigil.status) {
            (Some(seen), _) => Some(outside(&app, seen, false)),
            (None, cosmus_app_core::automation::VigilStatus::Met) => {
                Some(muted("pantauan-terhapus", "Barisnya sudah dihapus karena masa simpannya tujuh hari."))
            }
            _ => None,
        };
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading("pantauan-nama", format!("Pantauan di {app}")))
            .child(chip("pantauan-keadaan", &text::vigil_status(vigil)))
            .children(text::vigil_code(vigil).map(|why| line("pantauan-sebab", why)))
            .children(seen)
            .child(fact(
                "pantauan-tempat",
                "Yang dibaca",
                line("tempat-nilai", text::vigil_place(&vigil.vigil.action)),
            ))
            .child(fact(
                "pantauan-syarat",
                "Kabari bila",
                line("syarat-nilai", text::vigil_until(&vigil.vigil.until)),
            ))
            .child(fact("pantauan-akhir", until_label, line("akhir-nilai", until)))
            .child(fact("pantauan-terakhir", "Terakhir dilihat", line("terakhir-nilai", looked)))
            .when(is_on, |panel| panel.child(muted("pantauan-berhenti", WAYS_TO_STOP)))
            .children(stop.map(|stop| div().flex().child(stop)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vigil(app: &str) -> Vigil {
        let target = serde_json::json!({
            "id": "izin-1", "name": app, "grant_version": 1,
            "app": { "platform": "macos", "id": "com.example.gudang", "signer": "team:ABCDE12345" },
        });
        let until = Until::Appears { texts: vec!["selesai".into()] };
        let target = serde_json::from_value(target).unwrap();
        Vigil { target, action: Action::ScreenRead { window: None }, until, minutes: 120 }
    }

    /// Dialognya menyebut bahwa pembacaannya berulang, juga saat nama aplikasinya tidak bisa ditulis.
    #[test]
    fn the_system_dialog_says_the_reading_repeats() {
        let long = "Aplikasi dengan nama yang sangat panjang ".repeat(6);
        for app in ["Gudang", &long] {
            let reason = reason(&vigil(app));
            assert!(Reason::new(&reason).is_ok(), "{reason}");
            assert!(reason.contains("berulang kali") && reason.contains("2 jam"), "{reason}");
        }
        assert!(reason(&vigil("Gudang")).contains("Gudang"));
    }

    /// Pilihan diam yang mana pun muat di lama yang mana pun.
    #[test]
    fn every_choice_can_be_met() {
        for minutes in STILL {
            for (_, span) in SPANS {
                let until = Until::Still { minutes };
                assert_eq!(Vigil { until, minutes: span, ..vigil("Gudang") }.check(), Ok(()));
            }
        }
    }
}
