//! Cadangan, pemulihan, dan riwayat keamanan.

use std::path::PathBuf;

use cosmus_app_core::{
    BackupState, Board, Confirmation, OpenedWorkspace, Outcome, is_strong, rules::Ability,
};
use cosmus_presence::{Act, Purpose, Reason};
use gpui::{Context, Div, Focusable, FontWeight, Role, Window, div, prelude::*, px};
use secrecy::{ExposeSecret, SecretString};

use crate::{
    feed::Feed,
    shell::{Goal, Page, Shell},
    text::{self, Notice, Tone},
    theme,
    widgets::{Icon, Look, button, chip, icon, line, muted, notice, panel, section},
};

const MADE: &str =
    "Cadangan tersimpan. COSMUS tidak bisa memulihkan frasa sandinya, jadi simpan di tempat yang aman.";

impl Shell {
    /// Membuat cadangan dari isian di Pengaturan.
    pub(crate) fn make_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let phrase = self.phrase.update(cx, |field, cx| field.take_secret(window, cx));
        let again = self.phrase_again.update(cx, |field, cx| field.take_secret(window, cx));
        let refusal = if !is_strong(phrase.expose_secret()) {
            Some(text::WEAK_PASSPHRASE)
        } else if phrase.expose_secret() != again.expose_secret() {
            Some("Kedua frasa sandi tidak sama. Ketik lagi keduanya.")
        } else {
            None
        };
        self.notice = refusal.map(|text| Notice::new(Tone::Attention, text));
        cx.notify();
        if refusal.is_some() {
            return;
        }
        let today = chrono::Local::now().format("%Y-%m-%d");
        let folder = std::env::home_dir().unwrap_or_default();
        // Nama ruang kerja tidak ikut di nama file, karena nama file tidak terenkripsi.
        let answer = cx.prompt_for_new_path(&folder, Some(&format!("cadangan-cosmus-{today}.cosmus")));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |shell, window, cx| match answer {
                Ok(Ok(Some(path))) => shell.export(phrase, path, window, cx),
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(_)) => shell.no_dialog(cx),
            });
        })
        .detach();
    }

    fn export(&mut self, phrase: SecretString, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.needs_pin() {
            self.open_browser(Goal::Export(phrase, path), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, Purpose::ExportBackup, "membuat cadangan ruang kerja")?;
            export(feed, &phrase, &path, proof)
        };
        self.run("Membuat cadangan…", work, |shell, result, _, _| shell.notice = said(result), window, cx);
    }

    pub(crate) fn decline_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act("Menyimpan pilihan…", |app| app.decline_backup(), |_, (), _, _| {}, window, cx);
    }

    /// Memilih file, lalu memulihkannya dengan frasa yang sudah diketik.
    pub(crate) fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let phrase = self.restore_phrase.update(cx, |field, cx| field.take_secret(window, cx));
        if phrase.expose_secret().is_empty() {
            self.notice = Some(Notice::new(Tone::Attention, "Ketik frasa sandi cadangannya dulu."));
            cx.notify();
            return;
        }
        let replaces = self.is_replacing;
        let restore = move |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            if shell.needs_pin() {
                shell.open_browser(Goal::Restore(phrase, path, replaces), window, cx);
                return;
            }
            let work = move |feed: &Feed| {
                let proof = confirm(feed, Purpose::RestoreBackup, "memulihkan cadangan ruang kerja")?;
                restore(feed, &phrase, &path, proof, replaces)
            };
            let then = |shell: &mut Self, result, _: &mut Window, _: &mut Context<Self>| {
                shell.notice = said(result);
            };
            shell.run("Memulihkan…", work, then, window, cx);
        };
        self.pick_file("Pilih", restore, window, cx);
    }

    // Gambar

    /// Tawaran di halaman Kantor sampai cadangan dibuat atau ditolak secara sadar.
    pub(crate) fn backup_offer(&self, board: &Board, cx: &mut Context<Self>) -> Option<Div> {
        if board.backup != BackupState::None || !self.may(Ability::Backup) {
            return None;
        }
        let palette = theme::now();
        let make = button(
            "ke-cadangan",
            "Buat cadangan",
            Look::Secondary,
            true,
            cx.listener(|shell, _, window, cx| {
                shell.turn_to(Page::Settings, window, cx);
                shell.phrase.focus_handle(cx).focus(window, cx);
                shell.scroll.follow_focus();
            }),
        );
        // Pilihannya disimpan dan tawarannya tidak kembali, jadi tombolnya tidak menjanjikan pengingat.
        let decline = button(
            "tanpa-cadangan",
            "Tanpa cadangan",
            Look::Plain,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.decline_backup(window, cx)),
        );
        let why = muted("tawaran-sebab", "Bila perangkat ini rusak, isinya ikut hilang.");
        let words = div()
            .flex_1()
            .min_w(px(180.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .child(line("tawaran", "Cadangan belum dibuat").font_weight(FontWeight::MEDIUM))
            .child(why.text_size(px(13.)).line_height(px(18.)));
        // Kedua tombol turun bersama di jendela sempit.
        Some(
            panel()
                .py(px(8.))
                .pl_4()
                .pr(px(8.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(icon(Icon::Archive, 20., palette.focus))
                .child(words)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(decline.h(px(36.)))
                        .child(make.h(px(36.)).text_color(palette.focus)),
                ),
        )
    }

    /// Peringatan yang tampil di mana pun ruang kerjanya dipakai.
    pub(crate) fn audit_warning(board: &Board) -> Option<impl IntoElement + use<>> {
        let text = "Riwayat keamanan ruang kerja ini tidak utuh. Seseorang mungkin mengubah file datanya di luar \
                    COSMUS. Otomasi dihentikan, dan cadangan baru ditolak.";
        (!board.audit_is_intact).then(|| notice("audit-rusak", &Notice::new(Tone::Danger, text)))
    }

    pub(crate) fn backup_section(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let state = match opened.board.backup {
            BackupState::None => Notice::new(Tone::Attention, "Belum ada cadangan"),
            BackupState::Declined => Notice::new(Tone::Attention, "Anda memilih tanpa cadangan"),
            BackupState::Made { at_ms } => {
                Notice::new(Tone::Good, format!("Terakhir dibuat {}", text::when(at_ms)))
            }
        };
        let section = section("cadangan-judul", "Cadangan")
            .child(chip("cadangan-keadaan", &state))
            .child(muted(
                "cadangan-bantuan",
                if cfg!(feature = "pilot") {
                    "Cadangan berisi seluruh ruang kerja ini dalam satu file terenkripsi, tanpa lisensi dan kunci \
                     API. File itu hanya terbuka dengan frasa sandinya dan ID peserta yang sama. Frasa sandi yang \
                     lupa tidak bisa dipulihkan siapa pun."
                } else {
                    "Cadangan berisi seluruh ruang kerja ini dalam satu file terenkripsi. File itu hanya terbuka \
                     dengan frasa sandinya, akun Anda, dan organisasi yang sama. Frasa sandi yang lupa tidak bisa \
                     dipulihkan siapa pun."
                },
            ));
        if !self.may(Ability::Backup) {
            return section
                .child(line("cadangan-pemilik", "Hanya pemilik ruang kerja yang bisa membuat cadangan."));
        }
        section
            .child(
                div()
                    .max_w(px(480.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.phrase.clone())
                    .child(self.phrase_again.clone()),
            )
            .child(div().flex().child(button(
                "buat-cadangan",
                self.busy.unwrap_or("Buat cadangan"),
                Look::Primary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.make_backup(window, cx)),
            )))
    }

    pub(crate) fn audit_section(board: &Board) -> Div {
        let state = if board.audit_is_intact {
            Notice::new(Tone::Good, "Utuh")
        } else {
            Notice::new(Tone::Danger, "Tidak utuh")
        };
        let rows = board.audit.iter().enumerate().map(|(index, entry)| {
            let mut text = text::audit_action(&entry.action).to_owned();
            match entry.outcome {
                Outcome::Allowed => {}
                Outcome::Denied => text.push_str(" · ditolak"),
                Outcome::Failed => text.push_str(" · gagal"),
            }
            div()
                .id(("audit", index))
                .role(Role::ListItem)
                .flex()
                .gap_3()
                .child(muted("waktu", text::when(entry.at_ms)).flex_none().w(px(160.)))
                .child(line("tindakan", text))
        });
        let rows: Vec<_> = rows.collect();
        section("audit-judul", "Riwayat keamanan")
            .child(chip("audit-keadaan", &state))
            .child(muted(
                "audit-bantuan",
                "Tindakan terakhir di ruang kerja ini. Tiap catatan terikat pada catatan sebelumnya, sehingga \
                 perubahan di luar COSMUS terlihat.",
            ))
            .child(div().id("audit").role(Role::List).aria_label("Tindakan terakhir").flex().flex_col().gap_1().children(rows))
    }

    /// Pemulihan di daftar ruang kerja, karena ruang kerja yang dipulihkan belum ada di perangkat ini.
    pub(crate) fn restore_section(&self, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        if !self.is_restoring {
            return div().flex().child(button(
                "pulihkan",
                "Pulihkan dari cadangan",
                Look::Plain,
                is_ready,
                cx.listener(|shell, _, _, cx| {
                    shell.is_restoring = true;
                    cx.notify();
                }),
            ));
        }
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(crate::widgets::heading("pulihkan-judul", "Pulihkan dari cadangan"))
            .child(muted(
                "pulihkan-bantuan",
                if cfg!(feature = "pilot") {
                    "Ketik frasa sandinya, lalu pilih filenya. Cadangan hanya terbuka untuk peserta yang membuatnya."
                } else {
                    "Ketik frasa sandinya, lalu pilih filenya. Cadangan hanya terbuka untuk akun dan organisasi yang \
                     membuatnya."
                },
            ))
            .child(self.replacing_switch(cx))
            .child(div().max_w(px(480.)).child(self.restore_phrase.clone()))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(button(
                        "pilih-cadangan",
                        self.busy.unwrap_or("Pilih file cadangan"),
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.restore(window, cx)),
                    ))
                    .child(button(
                        "batal-pulihkan",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| {
                            (shell.is_restoring, shell.is_replacing) = (false, false);
                            shell.restore_phrase.update(cx, |field, cx| field.clear(window, cx));
                            cx.notify();
                        }),
                    )),
            )
    }
}

pub(crate) fn confirm(feed: &Feed, act: impl Into<Act>, reason: &str) -> Result<Confirmation, Notice> {
    let reason = Reason::new(reason).map_err(text::presence_error)?;
    feed.system.confirm(act.into(), &reason).map(Confirmation::Os).map_err(text::presence_error)
}

/// Kalimat untuk pengguna, berhasil atau tidak.
pub(crate) type Said = Result<Notice, Notice>;

pub(crate) fn said(result: Said) -> Option<Notice> {
    Some(result.unwrap_or_else(|refusal| refusal))
}

pub(crate) fn export(
    feed: &Feed,
    phrase: &SecretString,
    path: &std::path::Path,
    proof: Confirmation,
) -> Said {
    feed.app.export_backup(phrase, path, proof).map_err(|error| text::app_error(&error))?;
    Ok(Notice::new(Tone::Good, MADE))
}

pub(crate) fn restore(
    feed: &Feed,
    phrase: &SecretString,
    path: &std::path::Path,
    proof: Confirmation,
    replaces: bool,
) -> Said {
    let refused = |error| text::app_error(&error);
    let restored = feed.app.restore_backup(path, phrase, proof, replaces).map_err(refused)?;
    let id = restored.workspace_id;
    let known = feed.app.workspaces().map_err(refused)?.into_iter().find(|entry| entry.id == id);
    let (title, tenant) = known.map(|entry| (entry.title, entry.tenant_name)).unwrap_or_default();
    if restored.kept_newer {
        let text = format!(
            "Kunci {title} dipulihkan. Isi di perangkat ini lebih baru dari cadangannya, jadi tetap dipakai."
        );
        return Ok(Notice::new(Tone::Good, text));
    }
    Ok(Notice::new(Tone::Good, format!("{title} dipulihkan. Buka dari daftar ruang kerja {tenant}.")))
}
