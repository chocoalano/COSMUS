//! Connectors di Pengaturan: menghubungkan layanan lain, masuk lewat browser, memilih alatnya, dan melepasnya. Nama dan
//! keterangan alat ditulis servernya, jadi selalu tampil sebagai tulisan dari luar. Aturannya di `docs/06-security.md`
//! bagian "Connectors".

use std::sync::Arc;

use cosmus_app_core::{
    AppError, AppService, Board, Confirmation, Connector, ConnectorTool, Entrance, NewService, ServiceSignIn,
    ToolChoice, ToolNews,
    automation::LABEL_CHARS,
    connector::{CONNECTORS, SignIn, ToolUse},
    connector_act, own_client_redirect,
    rules::Ability,
    spelled,
};
use cosmus_presence::Reason;
use gpui::{ClickEvent, Context, Div, Entity, Role, Stateful, Window, div, prelude::*, px};
use secrecy::{ExposeSecret, SecretString};

use crate::{
    feed::Feed,
    flows::{Shown, outside},
    review::literal,
    safekeeping::{Said, confirm, said},
    shell::{Goal, Page, Shell},
    tasks::{check_box, labelled, radio},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{Control, Look, button, chip, group, line, mono, muted, panel, section},
};

/// Bagian ini di halaman Pengaturan.
pub(crate) const SERVICES: &str = "connectors";
const ADDRESS_CHARS: usize = 200;
const TOKEN_CHARS: usize = 8_192;
const CLIENT_CHARS: usize = 500;
/// Keterangan alat yang tampil sebelum rinciannya dibuka.
const ABOUT_SHOWN: usize = 200;

const ABOUT: &str = "Connector menghubungkan COSMUS ke satu layanan lain lewat Model Context Protocol (MCP), misalnya \
                     catatan atau papan tugas tim Anda. Tokennya tersimpan di penyimpanan kunci milik OS dan hanya \
                     dikirim ke layanan itu.";
const CHOICES: &str = "Tanya: setiap panggilan menunggu jawaban Anda. Jalan sendiri: berjalan tanpa ditanya, dan hanya \
                       bisa dipilih untuk alat yang menurut servernya hanya membaca dan namanya tidak menyebut perubahan. \
                       Alat pada daftar pertama memakai Tanya. Yang muncul atau berubah sesudahnya mati \
                       sampai Anda menyimpan pilihannya.";
const FORBIDDEN: &str =
    "Tidak bisa dipakai, karena namanya menyebut pembayaran, penghapusan, atau perubahan akses.";

/// Bagian Connectors dari meja kerja.
pub(crate) struct ServicesDesk {
    is_adding: bool,
    way: SignIn,
    has_own_client: bool,
    name: Entity<TextField>,
    address: Entity<TextField>,
    token: Entity<TextField>,
    client_id: Entity<TextField>,
    client_secret: Entity<TextField>,
    /// Connector yang alatnya sedang dibuka.
    opened: Option<String>,
    /// Pilihan yang belum disimpan. Terikat pada sidik alatnya saat dipilih.
    picked: Vec<ToolChoice>,
    /// Alat yang keterangan lengkapnya dibuka.
    explained: Option<String>,
    /// Connector yang dilepas bila tombolnya ditekan sekali lagi.
    parting: Option<String>,
    /// Halaman masuk yang alamatnya sedang dibaca orangnya. Melepasnya menutup percobaannya.
    entering: Option<ServiceSignIn>,
}

impl ServicesDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let mut field =
            |id, kind, label, hint, chars| cx.new(|cx| TextField::new(id, kind, label, hint, chars, cx));
        let address = "Alamat MCP layanannya";
        Self {
            is_adding: false,
            way: SignIn::Browser,
            has_own_client: false,
            name: field("nama-connector", Kind::Text, "Nama connector", "Misalnya: Catatan tim", LABEL_CHARS),
            address: field(
                "alamat-connector",
                Kind::Text,
                address,
                "https://layanan.contoh.com/mcp",
                ADDRESS_CHARS,
            ),
            token: field("token-connector", Kind::Passphrase, "Token", "Token dari layanannya", TOKEN_CHARS),
            client_id: field("id-klien", Kind::Text, "ID klien", "ID klien", CLIENT_CHARS),
            client_secret: field(
                "rahasia-klien",
                Kind::Passphrase,
                "Rahasia klien",
                "Rahasia klien, bila layanannya memberikan",
                TOKEN_CHARS,
            ),
            opened: None,
            picked: Vec::new(),
            explained: None,
            parting: None,
            entering: None,
        }
    }

    /// Kolom yang dikosongkan setiap kali layarnya ditinggalkan.
    pub fn secrets(&self) -> [&Entity<TextField>; 2] {
        [&self.token, &self.client_secret]
    }

    pub fn leave(&mut self) {
        (self.parting, self.entering) = (None, None);
    }

    fn open(&mut self, id: Option<String>) {
        (self.opened, self.explained) = (id, None);
        self.picked.clear();
    }

    /// Yang tampil terpilih. Alat baru dan yang berubah ditawarkan sebagai Tanya, dan baru berlaku sesudah disimpan.
    fn choice_of(&self, known: &ConnectorTool) -> ToolUse {
        let digest = known.tool.digest();
        let picked = self.picked.iter().find(|one| one.name == known.tool.name && one.digest == digest);
        match (picked, known.news) {
            (Some(picked), _) => picked.choice,
            (None, ToolNews::Known) => known.choice,
            (None, _) if known.tool.is_forbidden() => ToolUse::Off,
            (None, _) => ToolUse::Ask,
        }
    }

    fn pick(&mut self, known: &ConnectorTool, choice: ToolUse) {
        self.picked.retain(|one| one.name != known.tool.name);
        self.picked.push(ToolChoice { name: known.tool.name.clone(), digest: known.tool.digest(), choice });
    }

    /// Yang berubah bila pilihannya disimpan.
    fn unsaved(&self, connector: &Connector) -> Vec<ToolChoice> {
        let changed = connector.tools.iter().filter_map(|known| {
            let choice = self.choice_of(known);
            let is_new = known.news != ToolNews::Known && !known.tool.is_forbidden();
            (is_new || choice != known.choice).then(|| ToolChoice {
                name: known.tool.name.clone(),
                digest: known.tool.digest(),
                choice,
            })
        });
        changed.collect()
    }
}

// Tindakan

impl Shell {
    fn change_services(&mut self, change: impl FnOnce(&mut ServicesDesk), cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            change(&mut desk.services);
            cx.notify();
        }
    }

    fn connector(&self, id: &str) -> Option<&Connector> {
        self.board()?.connectors.iter().find(|connector| connector.id == id)
    }

    /// Bagian Connectors di Pengaturan.
    pub(crate) fn go_to_services(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Settings, window, cx);
        self.scroll.go_to(SERVICES);
    }

    fn add_service(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = self.desk.as_ref().map(|desk| &desk.services).filter(|_| self.busy.is_none()) else {
            return;
        };
        let (name, address) = (desk.name.read(cx).text().to_owned(), desk.address.read(cx).text().to_owned());
        let way = desk.way;
        let own_client = (way == SignIn::Browser && desk.has_own_client)
            .then(|| desk.client_id.read(cx).text().to_owned());
        let field = if way == SignIn::Token { desk.token.clone() } else { desk.client_secret.clone() };
        let secret = field.update(cx, |field, cx| field.take_secret(window, cx));
        let entrance = match way {
            SignIn::Token => Entrance::Token(secret.clone()),
            SignIn::Browser => {
                let client_secret = own_client.is_some().then(|| secret.clone());
                Entrance::Browser { client_id: own_client, client_secret }
            }
        };
        let give_back = move |secret: &SecretString, window: &mut Window, cx: &mut Context<Self>| {
            field.update(cx, |field, cx| field.set_text(secret.expose_secret(), window, cx));
        };
        // Isian yang salah diketahui sebelum orangnya diminta membuktikan diri.
        let new = match NewService::new(&name, &address, entrance) {
            Ok(new) => new,
            Err(error) => {
                give_back(&secret, window, cx);
                self.notice = Some(text::service_failure(&error));
                cx.notify();
                return;
            }
        };
        if self.needs_pin() {
            self.open_browser(Goal::Service(new), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, new.act(), &reason(&new))?;
            feed.app.add_connector(&new, proof).map_err(|error| text::service_failure(&error))
        };
        let then = move |shell: &mut Self,
                         added: Result<String, Notice>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let id = match added {
                Ok(id) => id,
                Err(refusal) => {
                    give_back(&secret, window, cx);
                    return shell.notice = Some(refusal);
                }
            };
            if let Some(desk) = &shell.desk {
                for field in [&desk.services.name, &desk.services.address, &desk.services.client_id] {
                    field.update(cx, |field, cx| field.clear(window, cx));
                }
            }
            shell.change_services(
                |services| {
                    (services.is_adding, services.has_own_client) = (false, false);
                    services.open(Some(id.clone()));
                },
                cx,
            );
            match way {
                SignIn::Token => shell.read_service(id, window, cx),
                SignIn::Browser => shell.enter_service(id, window, cx),
            }
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    /// Menanyakan halaman masuknya ke server. Browser belum dibuka.
    fn enter_service(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let work = async move |feed: Arc<Feed>| feed.app.begin_connector_sign_in(&id).await;
        let then = |shell: &mut Self,
                    attempt: Result<Option<ServiceSignIn>, AppError>,
                    _: &mut Window,
                    cx: &mut Context<Self>| {
            match attempt {
                Ok(Some(attempt)) => {
                    shell.change_services(|services| services.entering = Some(attempt), cx);
                }
                Ok(None) => {
                    let text = "Server ini tidak meminta Anda masuk, dan alatnya sudah dibaca. Pilih yang boleh dipakai.";
                    shell.notice = Some(Notice::new(Tone::Good, text));
                }
                Err(error) => shell.notice = Some(text::service_failure(&error)),
            }
        };
        self.run_async("Menghubungi servernya…", work, then, window, cx);
    }

    /// Orangnya sudah membaca alamat halaman masuknya.
    fn open_service_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let attempt = self.desk.as_mut().and_then(|desk| desk.services.entering.take());
        let Some(attempt) = attempt else { return };
        let (url, id) = (attempt.url().to_owned(), attempt.connector_id().to_owned());
        self.change_services(|services| services.open(Some(id)), cx);
        let feed = self.feed.clone();
        let job = self.runtime.spawn(async move {
            let finished = feed.app.finish_connector_sign_in(attempt).await;
            feed.refresh();
            match finished {
                Ok(()) => {
                    Ok(Some(Notice::new(Tone::Good, "Anda sudah masuk. Periksa pilihan tiap alatnya.")))
                }
                Err(error) => Err(text::service_failure(&error)),
            }
        });
        let headline = "Masuk ke layanan itu di browser yang baru terbuka.";
        self.await_browser((url, headline), (false, false), job, window, cx);
    }

    fn read_service(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let work = async move |feed: Arc<Feed>| feed.app.read_connector(&id).await;
        let then = |shell: &mut Self, read: Result<(), AppError>, _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(match read {
                Ok(()) => {
                    Notice::new(Tone::Good, "Daftar alatnya sudah dibaca. Periksa pilihan tiap alatnya.")
                }
                Err(error) => text::service_failure(&error),
            });
        };
        self.run_async("Membaca alatnya…", work, then, window, cx);
    }

    fn save_tools(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(services) = self.desk.as_ref().map(|desk| &desk.services) else { return };
        let Some(connector) = self.connector(&id) else { return };
        let choices = services.unsaved(connector);
        if choices.is_empty() {
            return;
        }
        let was_running = |choice: &ToolChoice| {
            let known = connector.tools.iter().find(|known| known.tool.name == choice.name);
            known.is_some_and(|known| known.choice == ToolUse::Runs)
        };
        let count = choices.iter().filter(|one| one.choice == ToolUse::Runs && !was_running(one)).count();
        if count > 0 && self.needs_pin() {
            self.open_browser(Goal::Tools(id, choices), window, cx);
            return;
        }
        let reason = running_reason(count, &connector.name);
        let work = move |feed: &Feed| {
            let proof = (count > 0).then(|| confirm(feed, connector_act(&id), &reason)).transpose()?;
            choose(feed, &id, &choices, proof)
        };
        let then = |shell: &mut Self, result: Said, _: &mut Window, cx: &mut Context<Self>| {
            if result.is_ok() {
                shell.change_services(|services| services.picked.clear(), cx);
            }
            shell.notice = said(result);
        };
        self.run(if count > 0 { "Menunggu verifikasi…" } else { "Menyimpan…" }, work, then, window, cx);
    }

    /// Klik pertama bertanya, klik kedua melepas.
    fn part_with_service(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let is_sure = self.desk.as_ref().is_some_and(|desk| desk.services.parting.as_ref() == Some(&id));
        self.change_services(|services| services.parting = (!is_sure).then(|| id.clone()), cx);
        if !is_sure {
            return;
        }
        let work = async move |feed: Arc<Feed>| feed.app.remove_connector(&id).await;
        let then = |shell: &mut Self, gone: Result<(), AppError>, _: &mut Window, cx: &mut Context<Self>| {
            if gone.is_ok() {
                shell.change_services(|services| services.open(None), cx);
            }
            shell.notice = Some(match gone {
                Ok(()) => {
                    let text = "Connector dilepas dan tokennya dihapus dari perangkat ini. Untuk mencabut aksesnya juga di \
                                layanan itu, buka pengaturan akun Anda di sana.";
                    Notice::new(Tone::Good, text)
                }
                Err(error) => text::service_failure(&error),
            });
        };
        self.run_async("Melepas…", work, then, window, cx);
    }
}

/// Hanya dipanggil dari thread yang boleh memblokir.
pub(crate) fn connect(feed: &Feed, new: &NewService, proof: Confirmation) -> Said {
    feed.app.add_connector(new, proof).map_err(|error| text::service_failure(&error))?;
    let next = match new.sign_in() {
        SignIn::Token => "Tekan Baca alatnya untuk melanjutkan.",
        SignIn::Browser => "Tekan Masuk untuk melanjutkan.",
    };
    Ok(Notice::new(Tone::Good, format!("{} tersimpan. {next}", spelled(new.name()))))
}

pub(crate) fn choose(feed: &Feed, id: &str, choices: &[ToolChoice], proof: Option<Confirmation>) -> Said {
    let choose = |app: &AppService| app.choose_tools(id, choices, proof);
    choose(&feed.app).map_err(|error| text::service_failure(&error))?;
    Ok(Notice::new(Tone::Good, "Pilihan alatnya tersimpan."))
}

/// Kalimat dialog OS. Menyebut alamatnya, karena namanya ditulis orangnya sendiri.
fn reason(new: &NewService) -> String {
    let host = new.address().host();
    let exact = format!("menghubungkan connector {} di {host}", new.name());
    if Reason::new(&exact).is_ok() { exact } else { format!("menghubungkan connector di {host}") }
}

fn running_reason(count: usize, connector: &str) -> String {
    let exact = format!("mengizinkan {count} alat {connector} berjalan tanpa ditanya");
    if Reason::new(&exact).is_ok() {
        exact
    } else {
        format!("mengizinkan {count} alat connector berjalan tanpa ditanya")
    }
}

/// Alamat yang dihubungi, tanpa `https://`.
pub(crate) fn place_of(host: &str, path: &str) -> String {
    spelled(&format!("{host}{path}")).into_owned()
}

// Gambar

impl Shell {
    pub(crate) fn services_section(&self, board: &Board, cx: &mut Context<Self>) -> Option<Div> {
        let services = &self.desk.as_ref()?.services;
        let may_change = self.may(Ability::Connect);
        let rows: Vec<_> = board
            .connectors
            .iter()
            .enumerate()
            .map(|(index, connector)| self.service_row(index, connector, services, may_change, cx))
            .collect();
        let is_ready = self.busy.is_none();
        let work =
            (self.may(Ability::Automate) && board.connectors.iter().any(Connector::is_ready)).then(|| {
                button(
                    "kerjakan-dengan-connector",
                    "Kerjakan dengan connector",
                    Look::Secondary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| {
                        shell.turn_to(Page::Workflows, window, cx);
                        shell.show_in_workflows(Shown::NewMission, cx);
                    }),
                )
            });
        let add = (may_change && !services.is_adding && board.connectors.len() < CONNECTORS).then(|| {
            button(
                "tambah-connector",
                "Tambah connector",
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, _, cx| {
                    shell.change_services(|services| services.is_adding = true, cx);
                }),
            )
        });
        let section = section("connectors-judul", "Connectors")
            .relative()
            .child(self.scroll.mark(SERVICES))
            .child(muted("connectors-bantuan", ABOUT).max_w(px(760.)))
            .when(rows.is_empty(), |section| section.child(line("tanpa-connector", "Belum ada connector.")))
            .children(rows)
            .children(services.entering.as_ref().map(|attempt| self.entering_panel(attempt, cx)))
            .when(add.is_some() || work.is_some(), |section| {
                section.child(div().flex().flex_wrap().gap_3().children(add).children(work))
            });
        Some(if !may_change {
            section.child(line(
                "connectors-pemilik",
                "Hanya pemilik dan admin ruang kerja yang bisa mengubahnya.",
            ))
        } else if services.is_adding {
            section.child(self.service_form(services, cx))
        } else {
            section
        })
    }

    /// Alamat halaman masuknya ditunjuk servernya, jadi orangnya membacanya sebelum browser dibuka.
    fn entering_panel(&self, attempt: &ServiceSignIn, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        panel()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(line("masuk-ajakan", "Halaman masuknya ada di alamat ini:"))
            .child(literal("masuk-alamat", spelled(attempt.host()).into_owned()))
            .child(muted(
                "masuk-bantuan",
                "Alamat itu ditunjuk oleh servernya. Lanjutkan hanya bila Anda mengenalnya sebagai milik layanan itu.",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "buka-halaman-masuk",
                        "Buka di browser",
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.open_service_page(window, cx)),
                    ))
                    .child(button(
                        "batal-halaman-masuk",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, _, cx| {
                            shell.change_services(|services| services.entering = None, cx);
                        }),
                    )),
            )
    }

    fn service_row(
        &self,
        index: usize,
        connector: &Connector,
        services: &ServicesDesk,
        may_change: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = spelled(&connector.name).into_owned();
        let state = text::connector_state(connector);
        let is_open = services.opened.as_ref() == Some(&connector.id);
        let door = connector.door();
        let trouble = connector.trouble.as_deref().map(trouble);
        let row = div()
            .id(("connector", index))
            .role(Role::Group)
            .aria_label(format!("{name}, {}", state.text))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(line("nama", name.clone()))
                    .child(muted("alamat", place_of(&door.host, &door.path)))
                    .child(chip("keadaan", &state)),
            )
            .when(may_change, |row| {
                row.children(self.service_actions(index, connector, services, &name, cx))
            });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(row)
            .children(trouble.map(|why| muted("sebab", why)))
            .when(may_change && is_open && connector.tools_at_ms.is_some(), |column| {
                column.child(self.tool_list(connector, services, cx))
            })
    }

    fn service_actions(
        &self,
        index: usize,
        connector: &Connector,
        services: &ServicesDesk,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Vec<Control> {
        let is_ready = self.busy.is_none();
        let is_open = services.opened.as_ref() == Some(&connector.id);
        let (is_read, id) = (connector.tools_at_ms.is_some(), connector.id.clone());
        let see = is_read.then(|| {
            let (id, label) = (id.clone(), if is_open { "Tutup" } else { "Pilih alat" });
            button(
                format!("alat-connector-{index}"),
                label,
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    let next = (!is_open).then(|| id.clone());
                    shell.change_services(|services| services.open(next), cx);
                }),
            )
            .aria_label(format!("{label}: {name}"))
        });
        let must_enter = connector.trouble.as_deref() == Some("CONNECTOR_SIGN_IN") || !is_read;
        let enter = (connector.sign_in == SignIn::Browser && must_enter).then(|| {
            let id = id.clone();
            button(
                format!("masuk-connector-{index}"),
                "Masuk",
                Look::Primary,
                is_ready && services.entering.is_none(),
                cx.listener(move |shell, _, window, cx| shell.enter_service(id.clone(), window, cx)),
            )
            .aria_label(format!("Masuk ke {name}"))
        });
        let read = enter.is_none().then(|| {
            let (id, label) = (id.clone(), if is_read { "Baca ulang" } else { "Baca alatnya" });
            button(
                format!("baca-connector-{index}"),
                label,
                Look::Plain,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.read_service(id.clone(), window, cx)),
            )
            .aria_label(format!("{label}: {name}"))
        });
        let part = if services.parting.as_ref() == Some(&id) { "Ya, lepaskan" } else { "Lepaskan" };
        let parting = button(
            format!("lepas-connector-{index}"),
            part,
            Look::Plain,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.part_with_service(id.clone(), window, cx)),
        )
        .aria_label(format!("{part} {name}"));
        enter.into_iter().chain(see).chain(read).chain([parting]).collect()
    }

    fn tool_list(&self, connector: &Connector, services: &ServicesDesk, cx: &mut Context<Self>) -> Div {
        let unsaved = services.unsaved(connector).len();
        let rows = connector.tools.iter().enumerate();
        let rows: Vec<_> = rows.map(|(index, known)| self.tool_row(index, known, services, cx)).collect();
        let every = |id: &'static str, label, choice, cx: &mut Context<Self>| {
            let tools: Vec<_> =
                connector.tools.iter().filter(|known| !known.tool.is_forbidden()).cloned().collect();
            button(
                id,
                label,
                Look::Plain,
                self.busy.is_none(),
                cx.listener(move |shell, _: &ClickEvent, _, cx| {
                    let pick = |services: &mut ServicesDesk| {
                        for known in &tools {
                            services.pick(known, choice);
                        }
                    };
                    shell.change_services(pick, cx);
                }),
            )
        };
        let id = connector.id.clone();
        let save = button(
            "simpan-alat",
            self.busy.unwrap_or("Simpan pilihan"),
            Look::Primary,
            self.busy.is_none() && unsaved > 0,
            cx.listener(move |shell, _, window, cx| shell.save_tools(id.clone(), window, cx)),
        );
        let left_out = (connector.left_out > 0).then(|| {
            let text = format!(
                "{} alat lain tidak ditampilkan karena bentuk isiannya belum didukung.",
                connector.left_out
            );
            muted("alat-lain", text)
        });
        panel()
            .p_4()
            .flex()
            .flex_col()
            .gap_4()
            .child(muted("alat-bantuan", CHOICES))
            .when(rows.is_empty(), |panel| panel.child(line("tanpa-alat", "Server ini tidak punya alat.")))
            .children(rows)
            .children(left_out)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(save)
                    .child(every("tanya-semua", "Tanya untuk semua", ToolUse::Ask, cx))
                    .child(every("matikan-semua", "Matikan semua", ToolUse::Off, cx)),
            )
            .when(unsaved > 0, |panel| {
                panel.child(muted("alat-belum", format!("{unsaved} pilihan belum disimpan.")))
            })
    }

    fn tool_row(
        &self,
        index: usize,
        known: &ConnectorTool,
        services: &ServicesDesk,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let tool = &known.tool;
        let name = spelled(&tool.name).into_owned();
        let chosen = services.choice_of(known);
        let is_explained = services.explained.as_ref() == Some(&tool.name);
        let about: String = tool.about.split_whitespace().collect::<Vec<_>>().join(" ");
        let short: String = about.chars().take(ABOUT_SHOWN).collect();
        let is_cut = short.chars().count() < about.chars().count();
        let short = if is_cut { format!("{short}…") } else { short };
        let news = match known.news {
            _ if tool.is_forbidden() => None,
            ToolNews::Known => None,
            ToolNews::New => Some(Notice::new(Tone::Attention, "Baru, belum dipilih")),
            ToolNews::Changed => Some(Notice::new(Tone::Attention, "Berubah sejak dipilih, jadi dimatikan")),
        };
        let claim = if tool.claims_to_read {
            "Menurut servernya, alat ini hanya membaca."
        } else {
            "Servernya tidak menyatakan alat ini hanya membaca."
        };
        let options = ToolUse::ALL.iter().filter(|choice| **choice != ToolUse::Runs || tool.may_run());
        let options = options.map(|choice| {
            let (choice, known) = (*choice, known.clone());
            radio(
                format!("alat-{index}-{}", choice.as_str()),
                text::tool_use(choice),
                chosen == choice,
                cx.listener(move |shell, _, _, cx| {
                    shell.change_services(|services| services.pick(&known, choice), cx);
                }),
            )
            .aria_label(format!("{}: {name}", text::tool_use(choice)))
        });
        let options: Vec<_> = options.collect();
        let key = tool.name.clone();
        let explain = button(
            format!("rincian-alat-{index}"),
            if is_explained { "Tutup rincian" } else { "Rincian" },
            Look::Plain,
            true,
            cx.listener(move |shell, _, _, cx| {
                let next = (!is_explained).then(|| key.clone());
                shell.change_services(|services| services.explained = next, cx);
            }),
        )
        .aria_label(format!("Rincian {name}"));
        let title = tool.title.as_ref().map(|title| muted("judul", spelled(title).into_owned()));
        let row = div()
            .id(("alat", index))
            .role(Role::Group)
            .aria_label(name.clone())
            .w_full()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_2()
            .child(literal("nama", name))
            .children(title)
            .children(news.as_ref().map(|news| chip("kabar", news)));
        let row = if tool.is_forbidden() {
            row.child(muted("terlarang", FORBIDDEN))
        } else {
            row.child(muted("pengakuan", claim))
                .child(group("pilihan", "Pilihan alat ini").children(options).child(explain))
        };
        if is_explained {
            row.child(outside("server connector", &tool.about, false))
                .child(muted("isian-label", "Bentuk isiannya"))
                .child(literal("isian", spelled(&format!("{:#}", tool.schema)).into_owned()))
        } else if short.is_empty() {
            row
        } else {
            row.child(muted("keterangan", format!("Kata servernya: {}", spelled(&short))))
        }
    }

    fn service_form(&self, services: &ServicesDesk, cx: &mut Context<Self>) -> Div {
        let ways = [(SignIn::Browser, "Masuk lewat browser"), (SignIn::Token, "Pakai token")];
        let ways = ways.into_iter().map(|(way, name)| {
            radio(
                format!("masuk-{}", way.as_str()),
                name,
                services.way == way,
                cx.listener(move |shell, _, _, cx| shell.change_services(|services| services.way = way, cx)),
            )
        });
        let ways: Vec<_> = ways.collect();
        let (is_token, has_own) = (services.way == SignIn::Token, services.has_own_client);
        let own = check_box(
            "klien-sendiri".into(),
            "Layanannya memberi saya ID klien",
            has_own,
            cx.listener(|shell, _, _, cx| {
                shell.change_services(|services| services.has_own_client = !services.has_own_client, cx);
            }),
        );
        let help = if is_token {
            "Buat token di layanan itu, dengan hak sesempit mungkin, lalu tempel di sini."
        } else {
            "COSMUS menanyakan halaman masuknya ke server itu, lalu menampilkan alamatnya sebelum browser dibuka. Server \
             yang tidak meminta masuk langsung dibaca alatnya."
        };
        let is_ready = self.busy.is_none();
        let add = button(
            "hubungkan-connector",
            self.busy.unwrap_or("Hubungkan"),
            Look::Primary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.add_service(window, cx)),
        );
        let close = button(
            "batal-connector",
            "Batal",
            Look::Secondary,
            is_ready,
            cx.listener(|shell, _, window, cx| {
                if let Some(desk) = &shell.desk {
                    for field in desk.services.secrets() {
                        field.update(cx, |field, cx| field.clear(window, cx));
                    }
                }
                shell.change_services(|services| services.is_adding = false, cx);
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .child(
                div()
                    .max_w(px(480.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(services.name.clone())
                    .child(services.address.clone())
                    .child(muted(
                        "alamat-connector-bantuan",
                        "Alamatnya harus HTTPS di internet publik, dan tidak bisa diganti setelah terhubung.",
                    )),
            )
            .child(labelled(
                "cara-masuk-label",
                "Cara masuk",
                group("cara-masuk", "Cara masuk").children(ways),
            ))
            .child(muted("cara-masuk-bantuan", help).max_w(px(760.)))
            .when(is_token, |form| form.child(div().max_w(px(480.)).child(services.token.clone())))
            .when(!is_token, |form| form.child(div().flex().child(own)))
            .when(!is_token && has_own, |form| {
                form.child(
                    div()
                        .max_w(px(480.))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(muted("alamat-kembali-label", "Daftarkan alamat kembali ini di layanannya:"))
                        .child(mono("alamat-kembali", &own_client_redirect()))
                        .child(services.client_id.clone())
                        .child(services.client_secret.clone()),
                )
            })
            .child(div().flex().flex_wrap().gap_3().child(add).child(close))
    }
}

/// Mengapa connectornya tidak bisa dipakai sekarang.
fn trouble(code: &str) -> &'static str {
    text::run_error(code, cosmus_app_core::rules::Route::Cloud)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dialognya menyebut alamat yang dihubungi, juga saat namanya tidak bisa ditulis di sana.
    #[test]
    fn the_system_dialog_names_the_address() {
        for name in ["Catatan", &"Nama yang sangat panjang ".repeat(6)] {
            let entrance = Entrance::Token("token-uji-12345".into());
            let new = NewService::new(name.trim(), "https://catatan.contoh.example/mcp", entrance).unwrap();
            let reason = reason(&new);
            assert!(Reason::new(&reason).is_ok(), "{reason}");
            assert!(reason.contains("catatan.contoh.example"), "{reason}");
        }
    }

    #[test]
    fn the_system_dialog_says_the_tools_will_not_ask() {
        for name in ["Catatan", &"Nama ".repeat(100)] {
            let reason = running_reason(2, name);
            assert!(Reason::new(&reason).is_ok(), "{reason}");
            assert!(reason.contains("2 alat") && reason.contains("tanpa ditanya"), "{reason}");
        }
    }
}
