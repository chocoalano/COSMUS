//! Langkah onboarding. Bahasanya diambil dari perkenalan sistem: satu kalimat besar di kiri, isinya di kanan.

use cosmus_app_core::{
    Part,
    pilot::{Delivery, PilotStatus, chat_message, date, moment},
};
use gpui::{
    AnyElement, Context, Div, FontWeight, Role, SharedString, Toggled, div, prelude::*, px, relative,
};

use super::words;
use crate::{
    intro::sky,
    screens::window_strip,
    shell::Shell,
    text::{Notice, Tone},
    theme,
    widgets::{
        self, Icon, Look, button, chip, eyebrow, fact, heading, icon, line, mono, muted, notice, panel, title,
    },
};

const LICENSE: &str = "Sudah menerima lisensi?";
const STEPS: [&str; 4] = ["Identitas", "Syarat", "Bukti", "Lisensi"];
/// Di bawah lebar ini kalimatnya berada di atas isinya.
const WIDE: f32 = 1000.;
const BAR: f32 = 76.;

/// Kolom kiri sebuah langkah.
pub(super) struct Told {
    /// Nomor langkahnya, mulai dari 1. Kosong di luar urutan onboarding.
    pub step: Option<usize>,
    pub eyebrow: &'static str,
    pub title: SharedString,
    pub body: SharedString,
    pub points: Vec<SharedString>,
}

impl Shell {
    fn is_wide(&self) -> bool {
        self.width >= WIDE
    }

    /// `aside` mengikuti kalimatnya di jendela lebar, dan mengikuti isinya di jendela sempit.
    pub(super) fn step(
        &self,
        told: Told,
        content: Div,
        aside: Option<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_wide = self.is_wide();
        let points = told.points.into_iter().enumerate().map(|(index, point)| {
            div()
                .flex()
                .gap_3()
                .text_size(px(14.))
                .line_height(px(21.))
                .child(div().flex_none().font_family(theme::MONO).text_color(theme::now().focus).child(">"))
                .child(line(("janji", index), point).flex_1().min_w_0())
        });
        let points: Vec<_> = points.collect();
        let kicker = match told.step {
            Some(step) => format!("0{step} / 0{} · {}", STEPS.len(), told.eyebrow),
            None => told.eyebrow.to_owned(),
        };
        let words = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(eyebrow("langkah", &kicker))
            .child(
                title("judul", told.title)
                    .text_size(px(if is_wide { 38. } else { 28. }))
                    .line_height(relative(1.14)),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .text_color(theme::now().muted_foreground)
                    .child(widgets::text("ajakan", told.body)),
            )
            .children(points);
        let content = panel().w_full().p_6().flex().flex_col().gap_5().child(content);
        let side = px(if is_wide { 44. } else { 28. });
        // Pesan di luar bagian yang bergulir, supaya terlihat dari tombol mana pun yang ditekan.
        let message = self.notice.as_ref().map(|message| {
            let message = notice("pesan", message).max_w(px(1200.)).mx_auto();
            div().flex_none().w_full().px(side).pb_4().child(message)
        });
        let columns = if is_wide {
            div()
                .flex()
                .items_start()
                .gap(px(48.))
                .child(words.w(px(400.)).flex_none().children(aside.map(Div::mt_2)))
                .child(content.flex_1().min_w_0())
        } else {
            div().flex().flex_col().gap_6().child(words).child(content).children(aside)
        };
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(theme::now().page)
            .child(sky())
            .child(window_strip(cx))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.step_bar(told.step, cx))
                    .children(message)
                    .child(self.scroll.body().px(side).child(columns.w_full().max_w(px(1200.)).mx_auto())),
            )
            .into_any_element()
    }

    fn step_bar(&self, current: Option<usize>, cx: &mut Context<Self>) -> Div {
        let palette = theme::now();
        let is_stopped = self.snapshot().is_some_and(|snapshot| snapshot.automation.is_stopped);
        let can_stop = !is_stopped && self.offers(Part::Apps);
        let brand = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .child(
                div()
                    .p(px(7.))
                    .rounded(px(theme::RADIUS_BUTTON))
                    .bg(palette.muted)
                    .border_1()
                    .border_color(palette.border)
                    .shadow(vec![theme::glow(palette.focus, 0.16, 18.)])
                    .child(icon(Icon::Terminal, 20., palette.focus)),
            )
            .child(
                div()
                    .font_family(theme::MONO)
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(20.))
                    .child(widgets::text("merek", "COSMUS")),
            );
        let steps = STEPS.iter().enumerate().map(|(index, name)| {
            let (step, now) = (index + 1, current.unwrap_or_default());
            let state = match step.cmp(&now) {
                std::cmp::Ordering::Less => "selesai",
                std::cmp::Ordering::Equal => "sekarang",
                std::cmp::Ordering::Greater => "belum",
            };
            let is_current = step == now;
            div()
                .id(*name)
                .role(Role::ListItem)
                .aria_label(format!("Langkah {step}, {name}, {state}"))
                .px_4()
                .h(px(32.))
                .flex()
                .items_center()
                .gap_2()
                .rounded_full()
                .text_size(px(13.))
                .text_color(if is_current { palette.foreground } else { palette.muted_foreground })
                .when(is_current, |item| item.bg(palette.hovered))
                .child(div().font_family(theme::MONO).text_color(palette.focus).child(if step < now {
                    "✓".to_owned()
                } else {
                    step.to_string()
                }))
                .child(*name)
        });
        let steps = current.filter(|_| self.is_wide()).map(|_| {
            div()
                .id("langkah-langkah")
                .role(Role::List)
                .aria_label("Langkah uji coba")
                .p_1()
                .flex()
                .gap_1()
                .rounded_full()
                .bg(palette.card)
                .border_1()
                .border_color(palette.border)
                .children(steps.collect::<Vec<_>>())
        });
        div()
            .flex_none()
            .h(px(BAR))
            .w_full()
            // Tombol jendela macOS berada di sudut kirinya.
            .pt(px(if self.is_wide() { 8. } else { 20. }))
            .pl(px(if self.is_wide() { 104. } else { 28. }))
            .pr(px(28.))
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(brand)
            .children(steps)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(self.about.is_development, |side| {
                        side.child(
                            div()
                                .text_size(px(12.))
                                .text_color(palette.warning)
                                .child(widgets::text("pengembangan", "Pengembangan")),
                        )
                    })
                    .when(can_stop, |side| side.child(self.stop_button("Hentikan otomasi", true, cx))),
            )
    }

    pub(super) fn welcome_step(&self, trial: &PilotStatus, cx: &mut Context<Self>) -> AnyElement {
        let config = self.pilot_config();
        let missing = [
            (self.pilot.current.is_err(), "Naskah syarat uji coba belum lengkap."),
            (config.is_none_or(|config| config.issuer.is_none()), "Kunci penerbit lisensi belum dipasang."),
            (config.is_none_or(|config| config.owner.is_none()), "Penerima bukti di WhatsApp belum diisi."),
        ];
        let missing: Vec<_> =
            missing.iter().filter(|(is_missing, _)| *is_missing).map(|(_, text)| *text).collect();
        let is_ready = self.busy.is_none();
        let list = STEPS.iter().zip([
            "Nama Anda, dan organisasi bila Anda mewakilinya.",
            "Baca syarat dan pemberitahuan privasi, lalu putuskan.",
            "Simpan PDF bukti persetujuan, lalu kirim lewat WhatsApp.",
            "Masukkan lisensi yang Anda terima. Kantor langsung terbuka.",
        ]);
        let list = list.enumerate().map(|(index, (name, about))| {
            div()
                .flex()
                .gap_4()
                .child(
                    div()
                        .flex_none()
                        .w(px(28.))
                        .font_family(theme::MONO)
                        .text_color(theme::now().focus)
                        .child(format!("0{}", index + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(line(("nama-langkah", index), *name).font_weight(FontWeight::SEMIBOLD))
                        .child(
                            line(("isi-langkah", index), about)
                                .text_size(px(14.))
                                .text_color(theme::now().muted_foreground),
                        ),
                )
        });
        let list: Vec<_> = list.collect();
        let content = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(heading("langkah-judul", "Empat langkah sampai Kantor terbuka"))
            .children(list)
            .when(trial.vault_failed, |content| content.child(self.vault_trouble(cx)))
            .when(!missing.is_empty(), |content| {
                let text = format!("Build ini belum siap dibagikan. {}", missing.join(" "));
                content.child(notice("belum-siap", &Notice::new(Tone::Attention, text)))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "mulai-uji-coba",
                        "Mulai Uji Coba",
                        Look::Primary,
                        is_ready && self.pilot.current.is_ok(),
                        cx.listener(|shell, _, window, cx| shell.begin_trial(window, cx)),
                    ))
                    .child(button(
                        "lihat-perkenalan",
                        "Lihat perkenalan sistem",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.play_intro(window, cx)),
                    )),
            );
        let told = Told {
            step: None,
            eyebrow: "uji coba · macos",
            title: "Coba kantor AI Anda di Mac ini".into(),
            body: "Uji coba untuk pelanggan undangan. Tidak perlu membuat akun, dan ruang kerjanya hanya ada di \
                   perangkat ini."
                .into(),
            points: vec![
                "Agen tidak bertindak tanpa persetujuan Anda".into(),
                "Pekerjaan Anda tersimpan terenkripsi di Mac ini".into(),
                "Anda bebas menolak atau berhenti kapan saja".into(),
            ],
        };
        self.step(told, content, None, cx)
    }

    pub(super) fn identity_step(&self, cx: &mut Context<Self>) -> AnyElement {
        let (desk, is_ready) = (&self.pilot, self.busy.is_none());
        let kinds =
            [("sebagai-pribadi", "Pribadi", false), ("sebagai-organisasi", "Mewakili organisasi", true)];
        let kinds = kinds.map(|(id, label, is_business)| {
            let is_chosen = desk.is_business == is_business;
            let look = if is_chosen { Look::Chosen } else { Look::Secondary };
            let choose = cx.listener(move |shell: &mut Self, _, _, cx| {
                shell.pilot.is_business = is_business;
                cx.notify();
            });
            button(id, label, look, is_ready, choose)
                .role(Role::RadioButton)
                .aria_toggled(Toggled::from(is_chosen))
        });
        let field = |id: &'static str, label: &'static str, field: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(line(id, label).font_weight(FontWeight::MEDIUM))
                .child(field)
        };
        let content = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(field("label-nama", "Nama Anda", desk.name.clone().into_any_element()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        line("label-sebagai", "Anda ikut uji coba sebagai").font_weight(FontWeight::MEDIUM),
                    )
                    .child(widgets::group("sebagai", "Anda ikut uji coba sebagai").children(kinds)),
            )
            .when(desk.is_business, |content| {
                content
                    .child(field(
                        "label-organisasi",
                        "Nama organisasi",
                        desk.organization.clone().into_any_element(),
                    ))
                    .child(field(
                        "label-kapasitas",
                        "Kapasitas Anda",
                        desk.capacity.clone().into_any_element(),
                    ))
                    .child(muted(
                        "kapasitas-bantuan",
                        "Dengan mengisinya, Anda menyatakan berwenang mewakili organisasi itu.",
                    ))
            })
            .child(field(
                "label-undangan",
                "ID undangan, bila ada",
                desk.invitation.clone().into_any_element(),
            ))
            .child(muted(
                "undangan-bantuan",
                "Tertulis di undangan Anda. Bila kosong, COSMUS membuat ID peserta untuk perangkat ini.",
            ))
            .child(div().flex().child(button(
                "simpan-identitas",
                self.busy.unwrap_or("Lanjut ke syarat"),
                Look::Primary,
                is_ready,
                cx.listener(|shell, _, window, cx| shell.save_participant(window, cx)),
            )));
        let told = Told {
            step: Some(1),
            eyebrow: "identitas",
            title: "Siapa yang mencoba?".into(),
            body: "Identitas ini tertulis di bukti persetujuan, supaya lisensi diterbitkan untuk orang yang tepat."
                .into(),
            points: vec![
                "Hanya nama, dan organisasi bila relevan".into(),
                "Disimpan di Mac ini sampai Anda mengirim buktinya sendiri".into(),
            ],
        };
        self.step(told, content, None, cx)
    }

    pub(super) fn terms_step(&self, cx: &mut Context<Self>) -> AnyElement {
        let told = Told {
            step: Some(2),
            eyebrow: "syarat",
            title: "Baca, lalu putuskan".into(),
            body: "Pemrosesan data opsional, izin perangkat, dan tindakan agen tidak termasuk di sini. Masing-masing \
                   ditanyakan saat Anda memakainya."
                .into(),
            points: Vec::new(),
        };
        let (terms, privacy) = match &self.pilot.current {
            Ok(documents) => documents,
            Err(error) => {
                let refused = words::error(&cosmus_app_core::pilot::PilotError::Legal(error.clone()));
                return self.step(told, div().child(notice("naskah-kosong", &refused)), None, cx);
            }
        };
        let has_agreed_before = self.evidence_id().is_some();
        let height = if self.is_wide() { self.height - BAR - 220. } else { self.height - 260. };
        let content = self.papers((terms, privacy), height.max(240.), cx);
        let aside = div().flex().flex_col().gap_3().child(self.decision(terms, !has_agreed_before, cx)).when(
            !has_agreed_before,
            |aside| {
                aside.child(div().flex().child(button(
                    "ubah-identitas",
                    "Ubah identitas",
                    Look::Plain,
                    self.busy.is_none(),
                    cx.listener(|shell, _, window, cx| shell.begin_trial(window, cx)),
                )))
            },
        );
        self.step(told, content, Some(aside), cx)
    }

    pub(super) fn declined_step(&self, cx: &mut Context<Self>) -> AnyElement {
        let support = self.support();
        let content = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(line(
                "ditolak",
                "Keputusan Anda tersimpan di Mac ini dan tidak dikirim ke mana pun. Uji coba tidak dimulai, dan \
                 fiturnya tetap tertutup.",
            ))
            .children(support.map(|support| fact("dukungan", "Ada pertanyaan", line("dukungan-nilai", support))))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "baca-lagi",
                        "Baca lagi syaratnya",
                        Look::Primary,
                        self.busy.is_none(),
                        cx.listener(|shell, _, window, cx| shell.decide_again(window, cx)),
                    ))
                    .child(button(
                        "tutup-aplikasi",
                        "Tutup COSMUS",
                        Look::Secondary,
                        true,
                        cx.listener(|_, _, _, cx| cx.quit()),
                    )),
            );
        let told = Told {
            step: Some(2),
            eyebrow: "syarat",
            title: "Anda tidak menyetujui syaratnya".into(),
            body: "Itu hak Anda. Anda bisa menghapus aplikasinya, atau membaca lagi bila berubah pikiran."
                .into(),
            points: Vec::new(),
        };
        self.step(told, content, None, cx)
    }

    pub(super) fn evidence_step(&self, trial: &PilotStatus, cx: &mut Context<Self>) -> AnyElement {
        let is_waiting = trial.delivery == Delivery::AwaitingConfirmation;
        if let Some(consent) = &self.pilot.agreed {
            let height = (self.height - BAR - 260.).max(240.);
            let content = self.papers((&consent.terms, &consent.privacy), height, cx).child(
                div().flex().child(button(
                    "tutup-naskah",
                    "Kembali ke bukti",
                    Look::Secondary,
                    true,
                    cx.listener(|shell, _, _, cx| {
                        shell.pilot.agreed = None;
                        cx.notify();
                    }),
                )),
            );
            let told = Told {
                step: Some(3),
                eyebrow: "bukti",
                title: "Naskah yang Anda setujui".into(),
                body: "Salinan ini tersimpan bersama bukti Anda dan tercetak utuh di PDF-nya.".into(),
                points: Vec::new(),
            };
            return self.step(told, content, None, cx);
        }
        let divide = || div().w_full().h(px(1.)).bg(theme::now().border);
        let content = div()
            .flex()
            .flex_col()
            .gap_5()
            // Yang ditunggu berikutnya selalu paling atas.
            .when(is_waiting, |content| content.child(self.license_section(LICENSE, cx)).child(divide()))
            .child(self.evidence_section(trial, cx))
            .child(divide())
            .child(self.sending_section(trial, cx))
            .when(!is_waiting, |content| content.child(divide()).child(self.license_section(LICENSE, cx)))
            .when(trial.vault_failed, |content| content.child(self.vault_trouble(cx)));
        let told = if is_waiting {
            Told {
                step: Some(4),
                eyebrow: "lisensi",
                title: "Menunggu konfirmasi".into(),
                body: "Pemilik produk mencocokkan ID bukti Anda, lalu mengirim lisensi. Anda boleh menutup COSMUS \
                       dan kembali kapan saja."
                    .into(),
                points: vec![
                    "Belum melampirkan PDF? Buka lagi chatnya".into(),
                    "Lisensi hanya berlaku untuk Anda dan bukti ini".into(),
                ],
            }
        } else {
            Told {
                step: Some(3),
                eyebrow: "bukti",
                title: "Simpan dan kirim bukti Anda".into(),
                body:
                    "COSMUS sudah membuat PDF persetujuan Anda. Tinjau isinya, lalu kirim sendiri ke pemilik \
                       produk."
                        .into(),
                points: vec![
                    "PDF memuat identitas, keputusan, waktu, dan naskah syarat".into(),
                    "Tidak memuat lisensi, kunci, isi pekerjaan, atau isi layar".into(),
                ],
            }
        };
        self.step(told, content, None, cx)
    }

    /// Isi buktinya, dengan kata yang sama seperti di PDF-nya.
    pub(super) fn evidence_section(&self, trial: &PilotStatus, cx: &mut Context<Self>) -> Div {
        let Some(consent) = &trial.consent else { return div() };
        let who = trial.participant.as_ref();
        let is_ready = self.busy.is_none();
        let has_file = self.pilot.saved.is_some();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(heading("bukti-judul", "Bukti persetujuan"))
                    .child(chip("bukti-status", &words::delivery(trial))),
            )
            .child(fact("bukti-id", "ID bukti", mono("bukti-id-nilai", &consent.id)))
            .child(fact("bukti-keputusan", "Keputusan", widgets::text("bukti-keputusan-nilai", "Setuju")))
            .child(fact(
                "bukti-waktu",
                "Waktu",
                widgets::text("bukti-waktu-nilai", moment(consent.decided_at_ms)),
            ))
            .children(
                who.map(|who| {
                    fact("bukti-nama", "Nama", widgets::text("bukti-nama-nilai", who.name.clone()))
                }),
            )
            .children(who.and_then(|who| who.organization.as_ref()).map(|organization| {
                let text = format!("{}, {}", organization.name, organization.capacity);
                fact("bukti-organisasi", "Organisasi", widgets::text("bukti-organisasi-nilai", text))
            }))
            .children(
                who.map(|who| fact("bukti-peserta", "ID peserta", mono("bukti-peserta-nilai", &who.id))),
            )
            .child(fact("bukti-versi", "Versi syarat", mono("bukti-versi-nilai", &consent.terms_version)))
            .child(
                div()
                    .mt_1()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(self.save_evidence_button(
                        if trial.delivery == Delivery::NotSent { Look::Primary } else { Look::Secondary },
                        cx,
                    ))
                    .when(has_file, |row| {
                        row.child(button(
                            "buka-pdf",
                            "Buka PDF",
                            Look::Secondary,
                            is_ready,
                            cx.listener(|shell, _, _, cx| shell.open_saved(cx)),
                        ))
                    })
                    .child(button(
                        "baca-yang-disetujui",
                        "Baca naskahnya",
                        Look::Plain,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.read_agreed(window, cx)),
                    ))
                    .child(button(
                        "salin-id",
                        "Salin ID bukti",
                        Look::Plain,
                        true,
                        cx.listener(|shell, _, _, cx| shell.copy_evidence_id(cx)),
                    )),
            )
    }

    pub(super) fn save_evidence_button(&self, look: Look, cx: &mut Context<Self>) -> widgets::Control {
        button(
            "simpan-pdf",
            "Simpan PDF",
            look,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.save_evidence(window, cx)),
        )
    }

    fn sending_section(&self, trial: &PilotStatus, cx: &mut Context<Self>) -> Div {
        let section =
            div().flex().flex_col().gap_3().child(heading("kirim-judul", "Kirim ke pemilik produk"));
        let Some(owner) = self.pilot_config().and_then(|config| config.owner.as_ref()) else {
            let support =
                self.support().map(|support| fact("dukungan", "Kontak", line("dukungan-nilai", support)));
            return section
                .child(notice("tanpa-penerima", &Notice::new(Tone::Attention, words::NO_OWNER)))
                .children(support);
        };
        let Some(consent) = &trial.consent else { return section };
        let (is_ready, has_pdf) = (self.busy.is_none(), trial.delivery != Delivery::NotSent);
        let was_opened = trial.delivery == Delivery::AwaitingConfirmation;
        let section = section
            .child(fact("penerima", "Penerima", widgets::text("penerima-nilai", owner.name.clone())))
            .child(fact("nomor", "Nomor WhatsApp", mono("nomor-nilai", &owner.phone.to_string())));
        if self.pilot.is_sending {
            return section
                .child(muted("pesan-label", "Pesan yang terisi di chat"))
                .child(
                    div()
                        .p_4()
                        .rounded(px(theme::RADIUS_INSET))
                        .bg(theme::now().muted)
                        .child(line("pesan-isi", chat_message(&consent.id))),
                )
                .child(line(
                    "lampirkan",
                    "Sesudah chatnya terbuka, lampirkan PDF yang tadi Anda simpan, lalu tekan kirim di WhatsApp. \
                     COSMUS tidak bisa melampirkan atau mengirimnya untuk Anda.",
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .child(button(
                            "buka-whatsapp",
                            "Buka WhatsApp",
                            Look::Primary,
                            is_ready,
                            cx.listener(|shell, _, window, cx| shell.open_chat(window, cx)),
                        ))
                        .child(button(
                            "batal-kirim",
                            "Batal",
                            Look::Secondary,
                            is_ready,
                            cx.listener(|shell, _, _, cx| {
                                shell.pilot.is_sending = false;
                                cx.notify();
                            }),
                        )),
                );
        }
        let about = match (was_opened, has_pdf) {
            (true, _) => {
                "Chatnya sudah dibuka. COSMUS tidak bisa melihat isi WhatsApp, jadi statusnya menunggu \
                          sampai pemilik produk mengonfirmasi lewat lisensi."
            }
            (false, true) => {
                "Periksa penerimanya, lalu lanjutkan. Tidak ada yang terkirim sebelum Anda menekan \
                              kirim di WhatsApp."
            }
            (false, false) => "Simpan PDF-nya dulu, karena Anda sendiri yang melampirkannya.",
        };
        section.child(muted("kirim-bantuan", about)).child(div().flex().child(button(
            "kirim-bukti",
            if was_opened { "Buka chatnya lagi" } else { "Kirim Bukti via WhatsApp" },
            if has_pdf && !was_opened { Look::Primary } else { Look::Secondary },
            is_ready && has_pdf,
            cx.listener(|shell, _, _, cx| {
                shell.pilot.is_sending = true;
                shell.notice = None;
                cx.notify();
            }),
        )))
    }

    /// Kolom kode dan impor berkas. Keduanya sekali jalan, dan isinya langsung dikosongkan.
    pub(super) fn license_section(&self, name: &'static str, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading("lisensi-judul", name))
            .child(muted(
                "lisensi-bantuan",
                "Tempel kodenya atau pilih berkas yang Anda terima. COSMUS menyimpannya di Keychain Mac ini.",
            ))
            .child(self.pilot.code.clone())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "aktifkan",
                        self.busy.unwrap_or("Aktifkan lisensi"),
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.activate_typed(window, cx)),
                    ))
                    .child(button(
                        "impor-lisensi",
                        "Impor berkas lisensi",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.import_license(window, cx)),
                    )),
            )
    }

    /// Lisensinya ada, tetapi belum membuka aplikasi.
    pub(super) fn held_step(&self, trial: &PilotStatus, cx: &mut Context<Self>) -> AnyElement {
        let reason = self.snapshot().and_then(|snapshot| snapshot.status.reason.as_deref());
        let until = trial.license.as_ref().map(|license| words::valid_until(license.expires_at_ms));
        let content = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(notice("tertahan", &words::held(trial, reason)))
            .children(until.map(|until| muted("tertahan-sampai", until)))
            .child(div().flex().child(self.check_again(cx)));
        let told = Told {
            step: Some(4),
            eyebrow: "lisensi",
            title: "Lisensi belum bisa diperiksa".into(),
            body: "Fitur uji coba tetap tertutup sampai lisensinya terbaca lagi.".into(),
            points: Vec::new(),
        };
        self.step(told, content, None, cx)
    }

    pub(super) fn vault_trouble(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(notice("keychain", &words::VAULT_FAILED.notice()))
            .child(div().flex().child(self.check_again(cx)))
    }

    fn check_again(&self, cx: &mut Context<Self>) -> widgets::Control {
        button(
            "periksa-lisensi",
            self.busy.unwrap_or("Periksa lagi"),
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.check_license_again(window, cx)),
        )
    }

    pub(super) fn support(&self) -> Option<String> {
        self.pilot_config()?.support.clone()
    }
}

/// `9 Januari 2027 sampai 23 Januari 2027`
pub(super) fn span(starts_at_ms: i64, expires_at_ms: i64) -> String {
    format!("{} sampai {}", date(starts_at_ms), date(expires_at_ms))
}
