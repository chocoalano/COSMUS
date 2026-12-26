//! Uji coba tanpa SSO: onboarding, bukti, lisensi, dan akhir masanya. Hanya ada di build dengan fitur `pilot`.
//!
//! Di sini hanya layarnya. Tahap dan aksesnya diputuskan `cosmus_app_core::pilot`, dan layar ini membacanya lagi
//! sesudah setiap tindakan, sehingga aplikasi yang dibuka ulang melanjutkan dari tahap yang benar-benar selesai.

mod ending;
mod legal;
mod steps;
mod trial;
mod words;

use std::path::{Path, PathBuf};

use cosmus_app_core::{
    AppService,
    pilot::{
        Consent, Consented, LegalDocument, LegalError, PilotConfig, PilotError, PilotStatus, Stage, date,
    },
};
use cosmus_presence::{Act, Proof, Purpose, Reason};
use gpui::{
    ClipboardItem, Context, Entity, FocusHandle, Focusable, ScrollHandle, Subscription, Window, prelude::*,
};
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use crate::{
    feed::Feed,
    shell::{Page, Shell},
    text::{self, Notice, Tone},
    text_field::{Kind, Submitted, TextField},
};

const NAME_CHARS: usize = 80;
/// Lisensi terpanjang, ditambah spasi dan baris baru yang disisipkan aplikasi chat.
const CODE_CHARS: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paper {
    Terms,
    Privacy,
}

pub(crate) struct PilotDesk {
    name: Entity<TextField>,
    organization: Entity<TextField>,
    capacity: Entity<TextField>,
    invitation: Entity<TextField>,
    code: Entity<TextField>,
    /// Naskah di build ini, dengan nilai konfigurasinya.
    current: Result<(LegalDocument, LegalDocument), LegalError>,
    /// Keputusan yang sedang dibaca lagi, beserta naskahnya saat itu.
    agreed: Option<Consent>,
    paper: Paper,
    paper_focus: FocusHandle,
    paper_scroll: ScrollHandle,
    /// Formulir identitasnya terbuka.
    is_filling: bool,
    is_business: bool,
    has_agreed: bool,
    has_read_privacy: bool,
    /// Naskahnya dibuka untuk diputuskan lagi, sesudah ditolak atau sesudah ada versi baru.
    is_deciding_again: bool,
    /// Penerima dan pesannya sedang ditampilkan untuk dikonfirmasi.
    is_sending: bool,
    is_erasing: bool,
    /// Tempat PDF terakhir disimpan sejak aplikasi dibuka.
    saved: Option<PathBuf>,
    _submitted: Vec<Subscription>,
}

impl PilotDesk {
    pub(crate) fn new(app: &AppService, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut field = |id, kind, label: &'static str, hint: &'static str, chars| {
            cx.new(|cx| TextField::new(id, kind, label, hint, chars, cx))
        };
        let name = field("nama-peserta", Kind::Text, "Nama Anda", "Nama lengkap", NAME_CHARS);
        let organization =
            field("nama-organisasi", Kind::Text, "Nama organisasi", "Misalnya PT Contoh Sentosa", NAME_CHARS);
        let capacity =
            field("kapasitas", Kind::Text, "Kapasitas Anda", "Misalnya Manajer Operasional", NAME_CHARS);
        let invitation =
            field("id-undangan", Kind::Text, "ID undangan", "Kosongkan bila tidak punya", NAME_CHARS);
        let code = field("kode-lisensi", Kind::Passphrase, "Kode lisensi", "Tempel kode lisensi", CODE_CHARS);
        let mut submitted: Vec<_> = [&name, &organization, &capacity, &invitation]
            .map(|field| {
                cx.subscribe_in(field, window, |shell, _, _: &Submitted, window, cx| {
                    shell.save_participant(window, cx);
                })
            })
            .into();
        submitted.push(cx.subscribe_in(&code, window, |shell, _, _: &Submitted, window, cx| {
            shell.activate_typed(window, cx);
        }));
        let current =
            app.pilot_config().map_or(Err(LegalError::Unfilled(Vec::new())), PilotConfig::documents);
        Self {
            name,
            organization,
            capacity,
            invitation,
            code,
            current,
            agreed: None,
            paper: Paper::Terms,
            paper_focus: cx.focus_handle().tab_stop(true),
            paper_scroll: ScrollHandle::new(),
            is_filling: false,
            is_business: false,
            has_agreed: false,
            has_read_privacy: false,
            is_deciding_again: false,
            is_sending: false,
            is_erasing: false,
            saved: None,
            _submitted: submitted,
        }
    }

    /// Layarnya berganti. Kode yang belum dipakai tidak ditinggalkan di kolomnya.
    pub(crate) fn leave(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        self.code.update(cx, |field, cx| field.clear(window, cx));
        (self.is_sending, self.is_erasing, self.is_deciding_again) = (false, false, false);
        self.agreed = None;
    }
}

impl Shell {
    pub(crate) fn trial(&self) -> Option<&PilotStatus> {
        self.snapshot().map(|snapshot| &snapshot.pilot)
    }

    fn pilot_config(&self) -> Option<&PilotConfig> {
        self.feed.app.pilot_config()
    }

    /// Persetujuan yang sedang berlaku.
    fn evidence_id(&self) -> Option<String> {
        self.trial()?.consent.as_ref().map(|consent| consent.id.clone())
    }

    /// Menjalankan satu pekerjaan uji coba dan menampilkan alasannya bila ditolak.
    fn pilot_run<T: Send + 'static>(
        &mut self,
        busy: &'static str,
        work: impl FnOnce(&AppService) -> Result<T, PilotError> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = move |feed: &Feed| work(&feed.app).map_err(|error| words::error(&error));
        let then = move |shell: &mut Self, result, window: &mut Window, cx: &mut Context<Self>| match result {
            Ok(done) => then(shell, done, window, cx),
            Err(refused) => shell.notice = Some(refused),
        };
        self.run(busy, work, then, window, cx);
    }

    // Identitas

    fn begin_trial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.trial().and_then(|trial| trial.participant.clone());
        if let Some(known) = known {
            let desk = &mut self.pilot;
            desk.is_business = known.organization.is_some();
            let (organization, capacity) =
                known.organization.map_or_else(Default::default, |known| (known.name, known.capacity));
            for (field, text) in [
                (&desk.name, &known.name),
                (&desk.organization, &organization),
                (&desk.capacity, &capacity),
                (&desk.invitation, &known.id),
            ] {
                field.update(cx, |field, cx| field.set_text(text, window, cx));
            }
        }
        self.pilot.is_filling = true;
        self.notice = None;
        self.scroll.to_top();
        self.pilot.name.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn save_participant(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let desk = &self.pilot;
        let read = |field: &Entity<TextField>| field.read(cx).text().to_owned();
        let (name, invitation) = (read(&desk.name), read(&desk.invitation));
        let (organization, capacity) = match desk.is_business {
            true => (read(&desk.organization), read(&desk.capacity)),
            false => Default::default(),
        };
        if desk.is_business && organization.trim().is_empty() && capacity.trim().is_empty() {
            let missing = PilotError::Field(cosmus_app_core::pilot::FieldError::Organization);
            self.notice = Some(words::error(&missing));
            cx.notify();
            return;
        }
        let work = move |app: &AppService| app.save_participant(&invitation, &name, &organization, &capacity);
        let then = |shell: &mut Self, _, window: &mut Window, cx: &mut Context<Self>| {
            shell.pilot.is_filling = false;
            shell.scroll.to_top();
            shell.pilot.paper_focus.focus(window, cx);
        };
        self.pilot_run("Menyimpan identitas…", work, then, window, cx);
    }

    // Syarat

    fn turn_to_paper(&mut self, paper: Paper, cx: &mut Context<Self>) {
        self.pilot.paper = paper;
        self.pilot.paper_scroll.set_offset(gpui::Point::default());
        cx.notify();
    }

    fn decide_terms(&mut self, decision: Consented, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(shown) = self.pilot.current.clone() else { return };
        if decision == Consented::Accepted && !(self.pilot.has_agreed && self.pilot.has_read_privacy) {
            return;
        }
        let work = move |app: &AppService| app.decide_terms(decision, &shown);
        let then = |shell: &mut Self, _, _: &mut Window, _: &mut Context<Self>| {
            let desk = &mut shell.pilot;
            (desk.has_agreed, desk.has_read_privacy, desk.is_deciding_again) = (false, false, false);
            (desk.saved, desk.agreed) = (None, None);
            shell.scroll.to_top();
        };
        self.pilot_run("Menyimpan keputusan…", work, then, window, cx);
    }

    fn decide_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pilot.is_deciding_again = true;
        self.pilot.agreed = None;
        self.notice = None;
        self.scroll.to_top();
        self.turn_to_paper(Paper::Terms, cx);
        self.pilot.paper_focus.focus(window, cx);
    }

    /// Membaca lagi naskah yang disetujui dari rekamannya, bukan naskah terbaru.
    fn read_agreed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.evidence_id() else { return };
        let then = |shell: &mut Self, consent, _: &mut Window, cx: &mut Context<Self>| {
            shell.pilot.agreed = Some(consent);
            shell.turn_to_paper(Paper::Terms, cx);
        };
        self.pilot_run("Membuka naskah…", move |app| app.consent(&id), then, window, cx);
    }

    fn open_legal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Legal, window, cx);
        self.read_agreed(window, cx);
    }

    // Bukti

    fn save_evidence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.evidence_id() else { return };
        let name = format!("bukti-persetujuan-{id}.pdf");
        let save = move |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            let kept = path.clone();
            let work = move |app: &AppService| app.save_evidence(&id, &path);
            let then = |shell: &mut Self, (), _: &mut Window, _: &mut Context<Self>| {
                shell.pilot.saved = Some(kept);
                shell.notice =
                    Some(Notice::new(Tone::Good, "PDF tersimpan. Buka untuk meninjaunya sebelum dikirim."));
            };
            shell.pilot_run("Menyimpan PDF…", work, then, window, cx);
        };
        self.ask_where(&name, save, window, cx);
    }

    fn open_saved(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.pilot.saved.clone() else { return };
        if path.is_file() {
            cx.open_with_system(&path);
        } else {
            self.pilot.saved = None;
            self.notice =
                Some(Notice::new(Tone::Attention, "PDF itu sudah dipindah atau dihapus. Simpan lagi."));
            cx.notify();
        }
    }

    fn copy_evidence_id(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.evidence_id() else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(id));
        self.notice = Some(Notice::new(Tone::Good, "ID bukti disalin."));
        cx.notify();
    }

    /// Membuka chat pemilik produk. PDF-nya dilampirkan peserta sendiri, jadi statusnya tidak pernah "terkirim".
    fn open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.evidence_id().filter(|_| self.busy.is_none()) else { return };
        let address = match self.feed.app.owner_chat(&id) {
            Ok(address) => address,
            Err(error) => {
                self.notice = Some(words::error(&error));
                cx.notify();
                return;
            }
        };
        let has_opened = self.feed.system.open_link(&address);
        let work = move |app: &AppService| app.chat_was_opened(&id, has_opened);
        let then = move |shell: &mut Self, (), _: &mut Window, _: &mut Context<Self>| {
            shell.pilot.is_sending = !has_opened;
            shell.notice = (!has_opened).then(|| {
                Notice::new(
                    Tone::Danger,
                    "WhatsApp tidak bisa dibuka di perangkat ini. Buktinya tetap tersimpan. Coba lagi, atau kirim \
                     PDF-nya ke nomor di bawah dari ponsel Anda.",
                )
            });
        };
        self.pilot_run("Membuka WhatsApp…", work, then, window, cx);
    }

    // Lisensi

    fn activate_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let code = self.pilot.code.update(cx, |field, cx| field.take_secret(window, cx));
        self.send_license(move |_| Ok(code), window, cx);
    }

    fn import_license(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let import = |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            shell.send_license(move |_| read_code(&path), window, cx);
        };
        self.pick_file("Impor lisensi", import, window, cx);
    }

    /// Kodenya hanya lewat di memori, lalu disimpan inti aplikasi di Keychain.
    fn send_license(
        &mut self,
        code: impl FnOnce(&AppService) -> Result<SecretString, Notice> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = move |feed: &Feed| {
            let code = code(&feed.app)?;
            feed.app.activate_license(code.expose_secret()).map_err(|error| words::error(&error))
        };
        let then = |shell: &mut Self, result, window: &mut Window, cx: &mut Context<Self>| match result {
            Ok(()) => {
                shell.pilot.leave(window, cx);
                shell.page = Page::Office;
                let license = shell.trial().and_then(|trial| trial.license.as_ref());
                shell.notice = license.map(|license| {
                    let until = date(license.expires_at_ms);
                    Notice::new(
                        Tone::Good,
                        format!("Lisensi aktif sampai {until}. Selamat datang di Kantor."),
                    )
                });
            }
            Err(refused) => shell.notice = Some(refused),
        };
        self.run("Memeriksa lisensi…", work, then, window, cx);
    }

    fn check_license_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = |app: &AppService| {
            app.retry_license();
            app.enter_office()?;
            Ok(())
        };
        self.pilot_run("Memeriksa lisensi…", work, |_, (), _, _| {}, window, cx);
    }

    // Data peserta

    fn export_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let today = chrono::Local::now().format("%Y-%m-%d");
        let export = |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            let work = move |feed: &Feed| {
                let proof = present(feed, Purpose::ExportBackup, "mengekspor data kerja COSMUS")?;
                feed.app.export_work(&path, &proof).map_err(|error| words::error(&error))
            };
            let then = |shell: &mut Self, result, _: &mut Window, _: &mut Context<Self>| {
                shell.notice = Some(match result {
                    Ok(count) => Notice::new(
                        Tone::Good,
                        format!(
                            "{} tugas diekspor. File ini tidak terenkripsi, jadi simpan di tempat aman.",
                            { text::count(count) }
                        ),
                    ),
                    Err(refused) => refused,
                });
            };
            shell.run("Mengekspor data…", work, then, window, cx);
        };
        self.ask_where(&format!("data-kerja-cosmus-{today}.json"), export, window, cx);
    }

    fn erase_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = |feed: &Feed| {
            let proof = present(feed, Purpose::EraseData, "menghapus semua data kerja COSMUS")?;
            let count = feed.app.erase_work(&proof).map_err(|error| words::error(&error))?;
            // Selama lisensinya berlaku, Kantor dimulai lagi dari kosong.
            if feed.app.is_licensed() {
                feed.app.enter_office().map_err(|error| text::app_error(&error))?;
            }
            Ok(count)
        };
        let then = |shell: &mut Self, result, _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(match result {
                Ok(_) => {
                    shell.pilot.is_erasing = false;
                    Notice::new(
                        Tone::Good,
                        "Data kerja dihapus dari perangkat ini. Bukti persetujuan tetap ada.",
                    )
                }
                Err(refused) => refused,
            });
        };
        self.run("Menghapus data…", work, then, window, cx);
    }

    /// Meminta tempat menyimpan sebuah file, dimulai dari folder Dokumen.
    fn ask_where(
        &mut self,
        name: &str,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        cx.notify();
        let folder = std::env::home_dir().unwrap_or_default().join("Documents");
        let answer = cx.prompt_for_new_path(&folder, Some(name));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |shell, window, cx| match answer {
                Ok(Ok(Some(path))) => then(shell, path, window, cx),
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(_)) => shell.no_dialog(cx),
            });
        })
        .detach();
    }

    /// Selama lisensinya aktif, layar ini hanya muncul bila sesinya belum terbuka.
    pub(crate) fn onboarding(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(trial) = self.trial() else { return gpui::div().into_any_element() };
        if self.pilot.is_deciding_again {
            return self.terms_step(cx);
        }
        match trial.stage {
            Stage::Terms if !self.pilot.is_filling => self.terms_step(cx),
            Stage::Welcome if !self.pilot.is_filling => self.welcome_step(trial, cx),
            Stage::Welcome | Stage::Terms => self.identity_step(cx),
            Stage::Declined => self.declined_step(cx),
            Stage::Evidence => self.evidence_step(trial, cx),
            Stage::Active => self.held_step(trial, cx),
            Stage::Ended => self.ended_step(trial, cx),
        }
    }
}

/// Bukti kehadiran dari macOS. Uji coba tidak punya login di browser sebagai gantinya.
fn present(feed: &Feed, act: impl Into<Act>, reason: &str) -> Result<Proof, Notice> {
    let reason = Reason::new(reason).map_err(text::presence_error)?;
    feed.system.confirm(act.into(), &reason).map_err(text::presence_error)
}

/// File yang lebih besar dari lisensi mana pun tidak dibaca.
fn read_code(path: &Path) -> Result<SecretString, Notice> {
    let refused = |text| Notice::new(Tone::Attention, text);
    let size = std::fs::metadata(path).map_err(|_| refused("Berkas lisensinya tidak bisa dibaca."))?.len();
    if size > CODE_CHARS as u64 {
        return Err(refused("Berkas ini terlalu besar untuk sebuah lisensi. Pilih file yang Anda terima."));
    }
    let bytes =
        Zeroizing::new(std::fs::read(path).map_err(|_| refused("Berkas lisensinya tidak bisa dibaca."))?);
    let code = str::from_utf8(&bytes).map_err(|_| refused("Berkas ini bukan lisensi COSMUS."))?;
    Ok(SecretString::from(code))
}
