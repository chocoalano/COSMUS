//! Bot Telegram di Pengaturan: token, pairing, apa yang boleh dikirim, dan apakah COSMUS tetap menyala saat jendelanya
//! ditutup.

use cosmus_app_core::{
    AppService, BlockReason, Board, BotLink, ChatMessage, ChatPairing, Confirmation, ConnectionState,
    DeviceSettings, OpenedWorkspace, Pairing, Part, ReportPolicy, Telegram, managing_team, rules::Ability,
    spelled,
};
use cosmus_presence::{Act, Purpose};
use gpui::{App, ClickEvent, Context, Div, Entity, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    feed::Feed,
    preferences::switch,
    safekeeping::{Said, confirm, said},
    screens::Quit,
    shell::{Goal, Page, Shell},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{Control, Look, button, chip, fact, group, line, mono, muted, notice, section},
};

const TOKEN_CHARS: usize = 128;
/// Penanda bagian ini di halaman Pengaturan.
const TELEGRAM: &str = "telegram";
/// Pilihan jam ringkasan harian menurut jam perangkat.
const HOURS: [Option<u8>; 5] = [None, Some(8), Some(12), Some(17), Some(20)];

pub(crate) struct BotDesk {
    pub token: Entity<TextField>,
    /// Yang dilepas atau diputus bila tombolnya ditekan sekali lagi.
    parting: Option<String>,
}

impl BotDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let label = "Token bot dari @BotFather";
        let field = |cx: &mut Context<TextField>| {
            TextField::new("token-bot", Kind::Passphrase, label, label, TOKEN_CHARS, cx)
        };
        Self { token: cx.new(field), parting: None }
    }

    /// Pertanyaan yang belum dijawab tidak ikut ke layar berikutnya.
    pub fn leave(&mut self) {
        self.parting = None;
    }
}

/// Bukti kehadiran untuk pairing terikat pada botnya, dan untuk izin menjawab pada chat-nya.
pub(crate) fn act(id: &str) -> Act {
    Act::on(Purpose::PairTelegram, id)
}

pub(crate) fn pair(feed: &Feed, connection_id: &str, proof: Confirmation) -> Said {
    feed.app.begin_pairing(connection_id, proof).map_err(|error| text::app_error(&error))?;
    Ok(Notice::new(
        Tone::Info,
        "Kode pairing siap. Kirim dari akun Telegram Anda, di chat privat dengan bot itu.",
    ))
}

pub(crate) fn trust(feed: &Feed, pairing_id: &str, proof: Confirmation) -> Said {
    feed.app.allow_chat_approval(pairing_id, proof).map_err(|error| text::app_error(&error))?;
    let told =
        "Chat ini boleh menjawab run baca-saja. Yang menulis atau mengirim tetap diputuskan di komputer.";
    Ok(Notice::new(Tone::Good, told))
}

pub(crate) fn hand_over(feed: &Feed, pairing_id: &str, proof: Confirmation) -> Said {
    feed.app.allow_chat_team(pairing_id, proof).map_err(|error| text::app_error(&error))?;
    let told = "Chat ini sekarang boleh mengelola tim. Kirim /agents di Telegram untuk mulai.";
    Ok(Notice::new(Tone::Good, told))
}

/// Laporan bisa keluar tanpa diminta: ada chat yang terpasang, dan pemiliknya menyalakannya.
pub(crate) fn may_report(board: &Board) -> bool {
    board.telegram.bot.as_ref().is_some_and(|bot| bot.chat.is_some() && bot.policy.automatic)
}

/// Tujuan login ulangnya, dan yang harus dibuktikan.
type Permit = (fn(String) -> Goal, fn(&str) -> Act);

impl Shell {
    fn bot(&self) -> Option<&BotLink> {
        self.board()?.telegram.bot.as_ref()
    }

    fn connect_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = self.desk.as_ref().filter(|_| self.busy.is_none()) else { return };
        let token = desk.bot.token.update(cx, |field, cx| field.take_secret(window, cx));
        let work = async move |feed: std::sync::Arc<Feed>| feed.app.connect_bot(&token).await;
        let then = |shell: &mut Self, result, _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(match result {
                Ok(()) => Notice::new(
                    Tone::Good,
                    "Bot terhubung. Tokennya tersimpan di penyimpanan kunci milik OS.",
                ),
                Err(error) => text::app_error(&error),
            });
        };
        self.run_async("Menghubungkan…", work, then, window, cx);
    }

    /// Memakai verifikasi OS, atau login ulang di browser bila OS tidak menyediakannya.
    fn prove(
        &mut self,
        id: String,
        (goal, act): Permit,
        reason: &'static str,
        work: fn(&Feed, &str, Confirmation) -> Said,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.needs_pin() {
            self.open_browser(goal(id), window, cx);
            return;
        }
        let work = move |feed: &Feed| work(feed, &id, confirm(feed, act(&id), reason)?);
        let then =
            |shell: &mut Self, result, _: &mut Window, _: &mut Context<Self>| shell.notice = said(result);
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    fn pair_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.bot().map(|bot| bot.id.clone()) else { return };
        self.prove(id, (Goal::PairChat, act), "memasangkan chat Telegram dengan COSMUS", pair, window, cx);
    }

    fn turn_answers(&mut self, chat: &ChatPairing, window: &mut Window, cx: &mut Context<Self>) {
        let id = chat.id.clone();
        if chat.can_approve {
            let work = move |app: &AppService| app.forbid_chat_approval(&id);
            self.act("Mencabut izin…", work, |_, (), _, _| {}, window, cx);
        } else {
            let reason = "mengizinkan chat Telegram menjawab run baca-saja";
            self.prove(id, (Goal::TrustChat, act), reason, trust, window, cx);
        }
    }

    fn turn_team(&mut self, chat: &ChatPairing, window: &mut Window, cx: &mut Context<Self>) {
        let id = chat.id.clone();
        if chat.manages_team {
            let work = move |app: &AppService| app.forbid_chat_team(&id);
            self.act("Mencabut izin…", work, |_, (), _, _| {}, window, cx);
        } else {
            let reason = "mengizinkan chat Telegram mengelola tim dan menjawab semua persetujuan";
            self.prove(id, (Goal::ManageTeam, managing_team), reason, hand_over, window, cx);
        }
    }

    fn change_reports(&mut self, policy: ReportPolicy, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.bot().map(|bot| bot.id.clone()) else { return };
        let work = move |app: &AppService| app.set_report_policy(&id, &policy);
        self.act("Menyimpan pilihan…", work, |_, (), _, _| {}, window, cx);
    }

    /// Klik pertama bertanya, klik kedua melepas atau memutus.
    fn let_go(
        &mut self,
        id: &str,
        work: fn(&AppService, &str) -> Result<(), cosmus_app_core::AppError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(desk) = self.desk.as_mut().filter(|_| self.busy.is_none()) else { return };
        let is_sure = desk.bot.parting.take().is_some_and(|parting| parting == id);
        if is_sure {
            let id = id.to_owned();
            self.act("Memutuskan…", move |app| work(app, &id), |_, (), _, _| {}, window, cx);
        } else {
            desk.bot.parting = Some(id.to_owned());
            cx.notify();
        }
    }

    // Gambar

    /// Tampil di Kantor selama botnya berhenti sendiri.
    pub(crate) fn bot_warning(&self, board: &Board, cx: &mut Context<Self>) -> Option<Div> {
        let bot = board.telegram.bot.as_ref().filter(|bot| bot.blocked.is_some())?;
        let open = cx.listener(|shell, _: &ClickEvent, window, cx| shell.open_telegram(window, cx));
        let warning = notice("bot-berhenti", &text::bot_state(bot, board.telegram.reach));
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w(px(280.)).child(warning))
                .when(self.may(Ability::Connect), |row| {
                    row.child(button("ke-telegram", "Buka Pengaturan", Look::Secondary, true, open))
                }),
        )
    }

    /// Bagian ini di bawah model cloud, jadi halamannya digulir ke sini.
    pub(crate) fn open_telegram(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Settings, window, cx);
        self.scroll.go_to(TELEGRAM);
    }

    pub(crate) fn telegram_section(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.desk.as_ref()?.bot;
        let telegram = &opened.board.telegram;
        let may_change = self.may(Ability::Connect);
        let section = section("telegram-judul", "Telegram").relative().child(self.scroll.mark(TELEGRAM)).child(muted(
            "telegram-bantuan",
            "Bot Telegram milik Anda sendiri, tempat tim melapor dan menerima tugas seperti di grup kerja. Yang boleh \
             dilakukan dari chat ditentukan oleh sakelar di bawah. Chat dengan bot tidak terenkripsi ujung ke ujung, \
             jadi Telegram bisa membaca pesannya.",
        ));
        let section = match &telegram.bot {
            None => section.child(line("tanpa-bot", "Belum ada bot yang terhubung.")),
            Some(bot) => self.about_bot(section, telegram, bot, cx),
        };
        if !may_change {
            let owners = "Hanya pemilik dan admin ruang kerja yang bisa mengatur bot.";
            return Some(section.child(line("telegram-pemilik", owners)));
        }
        let Some(bot) = &telegram.bot else { return Some(section.child(self.token_form(desk, true, cx))) };
        let needs_token = bot.blocked.is_some() || bot.state == ConnectionState::Disabled;
        let parting =
            self.parting_button("putuskan-bot", "Putuskan bot", "Ya, putuskan", &bot.id, cx, |app, id| {
                app.disconnect_bot(id)
            });
        Some(
            section
                .when(needs_token, |section| section.child(self.token_form(desk, false, cx)))
                .when(!needs_token, |section| section.child(self.chat_controls(telegram, bot, cx)))
                .child(div().flex().child(parting)),
        )
    }

    /// Nama, keadaan, dan chat-nya. Dibaca semua anggota.
    fn about_bot(&self, section: Div, telegram: &Telegram, bot: &BotLink, cx: &mut Context<Self>) -> Div {
        let own_id = self.snapshot().and_then(|snapshot| snapshot.status.account.as_ref()).map(|own| &own.id);
        // Token yang ditolak perlu diganti, bukan dicoba lagi.
        let resume = bot.blocked == Some(BlockReason::Conflict) && self.may(Ability::Connect);
        let id = bot.id.clone();
        section
            .child(fact("bot", "Bot", mono("bot-nama", &format!("@{}", bot.name))))
            .child(chip("bot-keadaan", &text::bot_state(bot, telegram.reach)))
            .children(bot.blocked.map(|reason| muted("bot-saran", text::bot_help(reason))))
            .when(resume, |section| {
                section.child(div().flex().child(button(
                    "nyalakan-bot",
                    "Nyalakan lagi",
                    Look::Secondary,
                    self.busy.is_none(),
                    cx.listener(move |shell, _, window, cx| {
                        let id = id.clone();
                        shell.act(
                            "Menyalakan…",
                            move |app| app.resume_bot(&id),
                            |_, (), _, _| {},
                            window,
                            cx,
                        );
                    }),
                )))
            })
            .when_some(bot.chat.as_ref(), |section, chat| {
                let person = format!("{} · ID {}", spelled(&chat.person), chat.user_id);
                section.child(fact("chat", "Chat", line("chat-nilai", person))).children(
                    whose(chat, own_id).map(|text| notice("chat-milik", &Notice::new(Tone::Attention, text))),
                )
            })
    }

    fn token_form(&self, desk: &BotDesk, is_new: bool, cx: &mut Context<Self>) -> Div {
        let (label, begin) = if is_new {
            ("Hubungkan bot", "Buat bot di Telegram lewat @BotFather, lalu tempel tokennya di sini. ")
        } else {
            ("Ganti token", "")
        };
        let kept = "Token tersimpan di penyimpanan kunci milik OS dan tidak pernah ditampilkan lagi.";
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(muted("token-bantuan", format!("{begin}{kept}")))
            .child(div().max_w(px(480.)).child(desk.token.clone()))
            .child(div().flex().child(button(
                "hubungkan-bot",
                self.busy.unwrap_or(label),
                Look::Primary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.connect_bot(window, cx)),
            )))
    }

    fn chat_controls(&self, telegram: &Telegram, bot: &BotLink, cx: &mut Context<Self>) -> Div {
        let controls = div().flex().flex_col().gap_4();
        if let Some(pairing) = &telegram.pairing {
            return controls.child(self.pairing_card(pairing, bot, cx));
        }
        let label = if bot.chat.is_some() { "Pasangkan chat lain" } else { "Pasangkan chat" };
        let look = if bot.chat.is_some() { Look::Secondary } else { Look::Primary };
        let pairing = button(
            "pasangkan-chat",
            self.busy.unwrap_or(label),
            look,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.pair_chat(window, cx)),
        );
        let Some(chat) = &bot.chat else {
            return controls
                .child(muted(
                    "pasang-bantuan",
                    "Satu bot melayani satu akun Telegram, lewat chat privat. Akun lain dan grup tidak pernah dijawab.",
                ))
                .child(div().flex().child(pairing));
        };
        let test = button(
            "uji-bot",
            "Kirim pesan uji",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| {
                shell.act("Mengantrekan…", AppService::send_test, |_, (), _, _| {}, window, cx);
            }),
        );
        let release =
            self.parting_button("lepas-chat", "Lepas chat", "Ya, lepaskan", &chat.id, cx, |app, id| {
                app.revoke_chat(id)
            });
        controls
            .child(self.permissions(bot.policy, chat, cx))
            .child(div().flex().flex_wrap().gap_3().child(test).child(pairing).child(release))
            .when(!telegram.messages.is_empty(), |controls| {
                controls.child(self.deliveries(&telegram.messages, cx))
            })
    }

    fn pairing_card(&self, pairing: &Pairing, bot: &BotLink, cx: &mut Context<Self>) -> Div {
        let palette = theme::now();
        let is_ready = self.busy.is_none();
        let card = div()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .rounded(px(theme::RADIUS_INSET))
            .border_1()
            .border_color(palette.border);
        let cancel = |id, label, cx: &mut Context<Self>| {
            button(
                id,
                label,
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, window, cx| {
                    shell.act("Membatalkan…", AppService::cancel_pairing, |_, (), _, _| {}, window, cx);
                }),
            )
        };
        let until = format!("Berlaku sampai {}", text::time(pairing.expires_at_ms));
        if let Some(person) = &pairing.candidate {
            let user_id = person.user_id;
            let name = match &person.username {
                Some(username) => format!("{} (@{})", spelled(&person.name), spelled(username)),
                None => spelled(&person.name).into_owned(),
            };
            let accept = button(
                "terima-chat",
                self.busy.unwrap_or("Ya, ini akun saya"),
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    let work = move |app: &AppService| app.confirm_pairing(user_id);
                    shell.act("Memasangkan…", work, |_, (), _, _| {}, window, cx);
                }),
            );
            return card
                .child(line("calon-label", "Akun ini mengirim kode yang benar:"))
                .child(fact("calon", "Nama", line("calon-nama", name)))
                .child(fact("calon-id", "Nomor akun", mono("calon-id-nilai", &format!("ID {user_id}"))))
                .child(muted(
                    "calon-bantuan",
                    format!(
                        "Siapa pun bisa memakai nama apa saja di Telegram. Pasangkan hanya bila ini akun Anda. {until}."
                    ),
                ))
                .child(
                    div().flex().flex_wrap().gap_3().child(accept).child(cancel("tolak-chat", "Bukan saya", cx)),
                );
        }
        if pairing.attempts_left == 0 {
            let text = "Kode ini dimatikan setelah lima kali salah. Buat kode baru.";
            return card
                .child(notice("kode-mati", &Notice::new(Tone::Danger, text)))
                .child(div().flex().child(cancel("batal-pasang", "Tutup", cx)));
        }
        let link = pairing.link.clone();
        let open = button(
            "buka-telegram",
            "Buka Telegram",
            Look::Primary,
            true,
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| cx.open_url(&link),
        );
        card.child(line("kode-label", format!("Kirim pesan ini ke @{} dari chat privat:", bot.name)))
            .child(
                mono("kode-pairing", &format!("/start {}", pairing.code))
                    .text_size(px(20.))
                    .line_height(px(28.)),
            )
            .child(muted("kode-batas", format!("{until}, dan hanya bisa dipakai satu kali.")))
            .child(div().flex().flex_wrap().gap_3().child(open).child(cancel("batal-pasang", "Batalkan", cx)))
    }

    /// Semuanya mati pada chat yang baru dipasangkan.
    fn permissions(&self, policy: ReportPolicy, chat: &ChatPairing, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let (trusted, managed) = (chat.clone(), chat.clone());
        let hours = HOURS.map(|hour| {
            let is_chosen = policy.daily_hour == hour;
            let id = hour.map_or("jam-ringkasan-tanpa".into(), |hour| format!("jam-ringkasan-{hour}"));
            let label = hour.map_or("Tidak".into(), |hour| format!("{hour:02}.00"));
            let look = if is_chosen { Look::Chosen } else { Look::Secondary };
            let choose = cx.listener(move |shell, _: &ClickEvent, window, cx| {
                shell.change_reports(ReportPolicy { daily_hour: hour, ..policy }, window, cx);
            });
            button(id, label, look, is_ready, choose).role(Role::RadioButton).aria_toggled(is_chosen.into())
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(switch(
                "kelola-tim",
                "Kelola tim dari chat ini",
                "Semua kabar tim muncul di chat: siapa menerima tugas, mulai, selesai, dan butuh bantuan. Anda memberi \
                 tugas, menerima hasil lengkap, meminta revisi, dan menjawab semua persetujuan dari sana, termasuk \
                 mengetik, menekan tombol, dan mengirim pesan di aplikasi lain, serta mengirim bahan ke model \
                 cloud. Isi dari aplikasi lain baru dikirim setelah Anda memintanya di chat. Siapa pun yang memegang \
                 akun Telegram ini bisa melakukannya selama COSMUS menyala dan tidak terkunci.",
                chat.manages_team,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.turn_team(&managed, window, cx)),
            ))
            .child(switch(
                "laporan-otomatis",
                "Laporan otomatis",
                "Mengirim ringkasan harian dan kabar dari aturan kotak masuk tanpa diminta. Isinya hanya jumlah, sumber, \
                 dan kategori.",
                policy.automatic,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    shell.change_reports(ReportPolicy { automatic: !policy.automatic, ..policy }, window, cx);
                }),
            ))
            .when(policy.automatic, |list| {
                let label = "Ringkasan harian";
                list.child(muted("jam-label", label)).child(group("jam-ringkasan", label).children(hours))
            })
            .child(switch(
                "judul-laporan",
                "Sebutkan judul",
                "Judul tugas dan workflow ikut disebut dalam jawaban. Selama COSMUS terkunci, judul tetap tidak keluar.",
                policy.titles,
                is_ready,
                cx.listener(move |shell, _, window, cx| {
                    shell.change_reports(ReportPolicy { titles: !policy.titles, ..policy }, window, cx);
                }),
            ))
            // Mengelola tim sudah mencakup semua persetujuan.
            .when(!chat.manages_team, |list| {
                list.child(switch(
                    "jawab-dari-chat",
                    "Jawab run baca-saja dari chat",
                    "Tombol Setujui dan Tolak muncul di chat hanya untuk run yang seluruhnya membaca. Pertanyaannya selalu \
                     menyebut nama workflow dan aplikasinya. Hasil bacaannya tetap di komputer.",
                    chat.can_approve,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| shell.turn_answers(&trusted, window, cx)),
                ))
            })
    }

    fn deliveries(&self, messages: &[ChatMessage], cx: &mut Context<Self>) -> Div {
        let rows = messages.iter().enumerate().map(|(index, message)| {
            let row = delivery_row(index, message);
            if !message.can_resend() {
                return row;
            }
            let (id, kind) = (message.id.clone(), text::report(&message.report));
            let again = button(
                format!("kirim-ulang-{index}"),
                "Kirim ulang",
                Look::Plain,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| {
                    let id = id.clone();
                    let work = move |app: &AppService| app.resend_message(&id);
                    shell.act("Mengantrekan…", work, |_, (), _, _| {}, window, cx);
                }),
            );
            row.child(again.aria_label(format!("Kirim ulang {kind}")))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(muted("pesan-label", "Pesan terakhir"))
            .child(
                div().id("pesan").role(Role::List).aria_label("Pesan terakhir").flex().flex_col().gap_1().children(rows),
            )
            .when(messages.iter().any(ChatMessage::can_resend), |list| {
                list.child(muted(
                    "pesan-bantuan",
                    "Pesan yang belum pasti sampai tidak diulang sendiri. Periksa chat-nya dulu, supaya tidak masuk \
                     dua kali.",
                ))
            })
    }

    fn parting_button(
        &self,
        id: &'static str,
        label: &'static str,
        sure: &'static str,
        target: &str,
        cx: &mut Context<Self>,
        work: fn(&AppService, &str) -> Result<(), cosmus_app_core::AppError>,
    ) -> Control {
        let is_asking = self.desk.as_ref().is_some_and(|desk| desk.bot.parting.as_deref() == Some(target));
        let target = target.to_owned();
        button(
            id,
            if is_asking { sure } else { label },
            Look::Plain,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.let_go(&target, work, window, cx)),
        )
    }

    /// Menutup jendela biasanya menutup COSMUS.
    pub(crate) fn staying_section(&self, current: &DeviceSettings, cx: &mut Context<Self>) -> Div {
        let wanted = DeviceSettings { keep_running: !current.keep_running, ..*current };
        let place = if cfg!(target_os = "macos") { "di Dock dan bilah menu" } else { "di bilah tugas" };
        let quit =
            |_: &ClickEvent, window: &mut Window, cx: &mut App| window.dispatch_action(Box::new(Quit), cx);
        section("menyala-judul", "Saat jendela ditutup")
            .child(switch(
                "tetap-menyala",
                "Tetap menyala",
                if self.offers(Part::Telegram) {
                    "Pengingat, aturan kotak masuk, dan bot Telegram hanya bekerja selama COSMUS menyala. Kunci otomatis \
                     tetap berlaku."
                } else {
                    "Agen dan aturan kotak masuk hanya bekerja selama COSMUS menyala. Kunci otomatis tetap berlaku."
                },
                current.keep_running,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| shell.change_settings(wanted, window, cx)),
            ))
            .when(current.keep_running, |section| {
                section
                    .child(muted("menyala-tempat", format!("COSMUS yang menyala tanpa jendela tetap terlihat {place}.")))
                    .child(div().flex().child(button("tutup-cosmus", "Tutup COSMUS", Look::Secondary, true, quit)))
            })
    }
}

/// `None` bila chat-nya milik orang yang sedang masuk dan masih dilayani.
fn whose(chat: &ChatPairing, own_id: Option<&String>) -> Option<String> {
    let member = spelled(&chat.member);
    if !chat.is_entitled {
        Some(format!("Chat ini milik {member}, yang bukan lagi pemilik atau admin, jadi tidak dilayani."))
    } else if own_id != Some(&chat.principal_id) {
        Some(format!(
            "Chat ini milik {member}. Perintahnya hanya dilayani selama {member} yang masuk di COSMUS."
        ))
    } else {
        None
    }
}

fn delivery_row(index: usize, message: &ChatMessage) -> Stateful<Div> {
    let kind = text::report(&message.report);
    div()
        .id(("pesan", index))
        .role(Role::ListItem)
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(muted("waktu", text::when(message.created_at_ms)).flex_none().w(px(160.)))
        .child(line("jenis", kind).flex_1().min_w(px(180.)))
        .child(chip("pengiriman", &text::delivery(message.status)))
}
