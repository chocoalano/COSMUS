//! Model cloud di halaman Model AI: daftar koneksi, izin ruang kerja, batas biaya, dan isian untuk menghubungkan yang
//! baru, dalam tiga langkah.

use std::{path::PathBuf, sync::Arc};

use cosmus_app_core::{
    AddressError, AppService, BaseUrl, CliError, Confirmation, ModelProfile, NewModel, Offered,
    OpenedWorkspace, can_check,
    cost::Price,
    read_cli,
    rules::{Ability, Provider, Region},
    spelled, whole_workspace,
};
use gpui::{Context, Div, Entity, Role, Stateful, Window, div, prelude::*, px};
use secrecy::{ExposeSecret, SecretString};

use crate::{
    costs::{Money, PRICE_HELP, priced},
    feed::Feed,
    intro::VAULT,
    preferences::switch,
    safekeeping::{Said, confirm, said},
    shell::{Goal, Shell},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{Control, Look, button, group, heading, line, muted, notice, section},
};

const MODEL_CHARS: usize = 128;
const KEY_CHARS: usize = 512;
const BASE_CHARS: usize = 200;

const BASE_HELP: &str = "Contohnya https://ai.contoh.com/v1. Alamatnya harus HTTPS di internet publik, dan tidak bisa diganti setelah \
     terhubung.";
const KEY_HELP: &str = "Isi dengan nilai OPENAI_API_KEY dari layanan itu.";
const CLI_HELP: &str = "Kuncinya sudah tertulis di konfigurasi terminal? COSMUS bisa mengambilnya. Yang dibaca hanya \
     OPENAI_API_KEY dan OPENAI_API_BASE dari file yang Anda pilih, satu kali. File itu tidak dijalankan dan tidak diubah.";
/// Dialog macOS menyembunyikan nama yang diawali titik.
const HIDDEN_HELP: &str = if cfg!(target_os = "macos") {
    " Di dialog, tekan Cmd Shift titik untuk melihat file tersembunyi."
} else {
    ""
};

/// Isian koneksi baru. Provider tidak dipilihkan, supaya kunci tidak terkirim ke provider yang salah.
/// Bagian ini di halaman Model AI.
pub(crate) const CLOUD: &str = "cloud";

pub(crate) struct Link {
    provider: Option<Provider>,
    region: Option<Region>,
    base: Entity<TextField>,
    model: Entity<TextField>,
    pub key: Entity<TextField>,
    pub money: Money,
    /// Koneksi yang diputus bila tombolnya ditekan sekali lagi.
    parting: Option<String>,
    /// Isian koneksi baru dibuka, padahal sudah ada yang terhubung.
    is_adding: bool,
}

impl Link {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let mut field =
            |id, kind, label, chars| cx.new(|cx| TextField::new(id, kind, label, label, chars, cx));
        Self {
            provider: None,
            region: None,
            base: field("alamat-dasar", Kind::Text, "Alamat dasar (OPENAI_API_BASE)", BASE_CHARS),
            model: field("id-model", Kind::Text, "ID model", MODEL_CHARS),
            key: field("kunci-api", Kind::Passphrase, "Kunci API", KEY_CHARS),
            money: Money::new(cx),
            parting: None,
            is_adding: false,
        }
    }
}

impl Shell {
    fn change_link(&mut self, change: impl FnOnce(&mut Link), cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            change(&mut desk.link);
            cx.notify();
        }
    }

    fn connect_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.desk.as_ref().map(|desk| &desk.link).filter(|_| self.busy.is_none()) else {
            return;
        };
        let missing = match link.provider {
            None => Some("Pilih provider yang menerbitkan kuncinya."),
            Some(Provider::QwenCloud) if link.region.is_none() => {
                Some("Pilih region tempat kuncinya dibuat.")
            }
            Some(_) => None,
        };
        if let Some(text) = missing {
            self.notice = Some(Notice::new(Tone::Attention, text));
            cx.notify();
            return;
        }
        let (Some(provider), region) = (link.provider, link.region) else { return };
        let model = link.model.read(cx).text().to_owned();
        let base = (provider == Provider::Compatible).then(|| link.base.read(cx).text().to_owned());
        let price = link.money.new_price(cx);
        let key = link.key.update(cx, |field, cx| field.take_secret(window, cx));
        // Isian yang salah diketahui sebelum orangnya diminta membuktikan diri.
        // Harga yang kosong ditanyakan paling akhir, sesudah tujuan dan kuncinya benar.
        let sample = price.as_ref().copied().unwrap_or(Price { input: 0, output: 0 });
        let new = NewModel::new(provider, region, base.as_deref(), &model, &key, sample);
        let new = new.map_err(|error| text::app_error(&error)).and_then(|new| price.map(|_| new));
        let new = match new {
            Ok(new) => new,
            Err(notice) => {
                self.give_back_key(&key, window, cx);
                self.notice = Some(notice);
                cx.notify();
                return;
            }
        };
        if self.needs_pin() {
            self.open_browser(Goal::Connect(new), window, cx);
            return;
        }
        let work = move |feed: &Feed| connect(feed, &new, confirm(feed, new.act(), &reason(&new))?);
        let then = move |shell: &mut Self, result: Said, window: &mut Window, cx: &mut Context<Self>| {
            if result.is_err() {
                shell.give_back_key(&key, window, cx);
            } else if let Some(desk) = &mut shell.desk {
                let [input, output] = &desk.link.money.new;
                for field in [&desk.link.model, &desk.link.base, input, output] {
                    field.update(cx, |field, cx| field.clear(window, cx));
                }
                (desk.link.provider, desk.link.region) = (None, None);
                desk.link.is_adding = false;
            }
            shell.notice = said(result);
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    /// Kunci dari isian yang belum jadi dipakai, supaya tidak perlu ditempel ulang.
    fn give_back_key(&self, key: &SecretString, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(desk) = &self.desk {
            desk.link.key.update(cx, |field, cx| field.set_text(key.expose_secret(), window, cx));
        }
    }

    /// Mengisi kolom dari `OPENAI_API_BASE` dan `OPENAI_API_KEY`. Pengguna tetap memeriksanya sebelum menghubungkan.
    fn fill_offered(&mut self, offered: &Offered, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &mut self.desk else { return };
        let base = offered.base.as_deref();
        let provider = match base.map(BaseUrl::parse) {
            None => Provider::OpenAi,
            Some(Err(AddressError::Known(known))) => known,
            Some(_) => Provider::Compatible,
        };
        let shown = base.filter(|_| provider == Provider::Compatible).unwrap_or_default();
        (desk.link.provider, desk.link.region) = (Some(provider), None);
        desk.link.base.update(cx, |field, cx| field.set_text(shown, window, cx));
        let key = offered.key.expose_secret();
        desk.link.key.update(cx, |field, cx| field.set_text(key, window, cx));
        cx.notify();
    }

    /// Membaca satu file yang dipilih orangnya. Hasilnya sama dengan mengisi kolomnya sendiri.
    fn take_from(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let name = file_name(&path);
        let then = move |shell: &mut Self, taken, window: &mut Window, cx: &mut Context<Self>| {
            shell.notice = Some(match taken {
                Ok(offered) => {
                    shell.fill_offered(&offered, window, cx);
                    let text = format!(
                        "Kolomnya terisi dari {name}. Belum ada yang tersambung. Periksa alamatnya, isi ID model, lalu \
                         tekan Hubungkan."
                    );
                    Notice::new(Tone::Good, text)
                }
                Err(error) => Notice::new(Tone::Attention, not_taken(error, &name)),
            });
        };
        self.run("Membaca file…", move |_| read_cli(&path), then, window, cx);
    }

    fn check_model(&mut self, model: &ModelProfile, window: &mut Window, cx: &mut Context<Self>) {
        let (id, version) = (model.id.clone(), model.version);
        let work = async move |feed: Arc<Feed>| feed.app.check_connection(&id, version).await;
        let then = |shell: &mut Self, result: Result<(), _>, _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(match result {
                Ok(()) => {
                    Notice::new(Tone::Good, "Kunci dan ID modelnya diterima. Tidak ada isi yang dikirim.")
                }
                Err(error) => text::app_error(&error),
            });
        };
        self.run_async("Memeriksa koneksi…", work, then, window, cx);
    }

    /// Klik pertama bertanya, klik kedua memutus.
    fn part_with(&mut self, model: &ModelProfile, window: &mut Window, cx: &mut Context<Self>) {
        let (id, version) = (model.id.clone(), model.version);
        let is_sure = self.desk.as_ref().is_some_and(|desk| desk.link.parting.as_ref() == Some(&id));
        self.change_link(|link| link.parting = (!is_sure).then(|| id.clone()), cx);
        if is_sure {
            let work = move |app: &AppService| app.disconnect_model(&id, version);
            self.act("Memutuskan…", work, |_, (), _, _| {}, window, cx);
        }
    }

    pub(crate) fn turn_cloud(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !on {
            self.act("Mematikan…", |app| app.forbid_cloud(), |_, (), _, _| {}, window, cx);
        } else if self.needs_pin() {
            self.open_browser(Goal::AllowCloud, window, cx);
        } else {
            let work = |feed: &Feed| {
                let reason = "mengizinkan ruang kerja ini mengirim isi ke model cloud";
                allow(feed, confirm(feed, whole_workspace(), reason)?)
            };
            let then = |shell: &mut Self, result, _: &mut Window, _: &mut Context<Self>| {
                shell.notice = said(result);
            };
            self.run("Menunggu verifikasi…", work, then, window, cx);
        }
    }

    // Gambar

    pub(crate) fn cloud_section(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Option<Div> {
        let link = &self.desk.as_ref()?.link;
        let (may_change, is_allowed) = (self.may(Ability::Connect), opened.board.is_cloud_allowed);
        let models = opened.board.models.iter().filter(|model| model.cloud.is_some());
        let rows = models.enumerate().map(|(index, model)| {
            let row = connection(index, model);
            if may_change {
                let row = row
                    .child(self.price_button(index, model, cx))
                    .children(self.connection_actions(index, model, link, is_allowed, cx));
                div().flex().flex_col().gap_3().child(row).children(self.price_form(model, cx))
            } else {
                div().child(row)
            }
        });
        let rows: Vec<_> = rows.collect();
        let is_first = rows.is_empty();
        let section = section("cloud-judul", if is_first { "Hubungkan model cloud" } else { "Model cloud" })
            .relative()
            .child(self.scroll.mark(CLOUD))
            .child(muted("cloud-bantuan", cloud_help()).max_w(px(760.)))
            .children(rows)
            // Tanpa koneksi belum ada yang perlu diizinkan. Izin yang sudah ada selalu bisa dimatikan.
            .when(!is_first || is_allowed, |section| {
                section.child(switch(
                    "izin-cloud",
                    "Izinkan model cloud",
                    "Berlaku untuk ruang kerja ini. Mematikannya menghentikan pengiriman yang sedang berjalan.",
                    is_allowed,
                    self.busy.is_none() && may_change,
                    cx.listener(move |shell, _, window, cx| shell.turn_cloud(!is_allowed, window, cx)),
                ))
            });
        if !may_change {
            return Some(
                section
                    .when(is_first, |section| section.child(line("tanpa-cloud", "Belum ada model cloud.")))
                    .children(self.cost_section(&opened.board.costs, false, cx))
                    .child(line(
                        "cloud-pemilik",
                        "Hanya pemilik dan admin ruang kerja yang bisa mengubahnya.",
                    )),
            );
        }
        if is_first {
            return Some(section.child(self.link_form(link, cx)));
        }
        let add = button(
            "hubungkan-lain",
            if link.is_adding { "Batal menambah" } else { "Hubungkan model lain" },
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, _, cx| shell.change_link(|link| link.is_adding = !link.is_adding, cx)),
        )
        .aria_expanded(link.is_adding);
        Some(
            section
                .children(self.cost_section(&opened.board.costs, true, cx))
                .child(div().pt_4().border_t_1().border_color(theme::now().border).flex().child(add))
                .when(link.is_adding, |section| section.child(self.link_form(link, cx))),
        )
    }

    fn connection_actions(
        &self,
        index: usize,
        model: &ModelProfile,
        link: &Link,
        is_allowed: bool,
        cx: &mut Context<Self>,
    ) -> Vec<Control> {
        let is_ready = self.busy.is_none();
        let is_checkable = is_allowed && model.cloud.as_ref().is_some_and(|cloud| can_check(cloud.provider));
        let is_asking = link.parting.as_ref() == Some(&model.id);
        let name = text::connection(model);
        let (checked, parted) = (model.clone(), model.clone());
        let check = button(
            format!("periksa-{index}"),
            "Periksa",
            Look::Secondary,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.check_model(&checked, window, cx)),
        );
        let part = if is_asking { "Ya, putuskan" } else { "Putuskan" };
        let parting = button(
            format!("putuskan-{index}"),
            part,
            Look::Plain,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.part_with(&parted, window, cx)),
        );
        let check = is_checkable.then(|| check.aria_label(format!("Periksa {name}")));
        check.into_iter().chain([parting.aria_label(format!("{part} {name}"))]).collect()
    }

    fn link_form(&self, link: &Link, cx: &mut Context<Self>) -> Div {
        let providers = Provider::ALL.iter().map(|provider| {
            let provider = *provider;
            option(
                format!("penyedia-{}", provider.as_str()),
                text::provider(provider),
                link.provider == Some(provider),
                cx.listener(move |shell, _, _, cx| {
                    shell.change_link(|link| (link.provider, link.region) = (Some(provider), None), cx);
                }),
            )
        });
        let providers: Vec<_> = providers.collect();
        let regions = Region::ALL.iter().map(|region| {
            let region = *region;
            option(
                format!("region-{}", region.as_str()),
                text::region(region),
                link.region == Some(region),
                cx.listener(move |shell, _, _, cx| shell.change_link(|link| link.region = Some(region), cx)),
            )
        });
        let has_region = link.provider == Some(Provider::QwenCloud);
        let is_open = link.provider == Some(Provider::Compatible);
        let offer = self.feed.app.offered().map(|_| {
            button(
                "isi-dari-environment",
                "Isi dari OPENAI_API_KEY",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| {
                    if let Some(offered) = shell.feed.app.offered().cloned() {
                        shell.fill_offered(&offered, window, cx);
                    }
                }),
            )
        });
        let is_ready = self.busy.is_none();
        let known = self.feed.app.cli_files().into_iter().enumerate().map(|(index, path)| {
            button(
                format!("ambil-dari-{index}"),
                format!("Ambil dari {}", file_name(&path)),
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.take_from(path.clone(), window, cx)),
            )
        });
        let known: Vec<_> = known.collect();
        let other = button(
            "ambil-dari-file",
            if known.is_empty() { "Ambil dari file" } else { "Pilih file lain" },
            Look::Plain,
            is_ready,
            cx.listener(|shell, _, window, cx| {
                shell.pick_file(
                    "Ambil",
                    |shell, path, window, cx| shell.take_from(path, window, cx),
                    window,
                    cx,
                );
            }),
        );
        let regions: Vec<_> = regions.filter(|_| has_region).collect();
        let warning = link.provider.and_then(text::provider_note);
        let example = link.provider.map_or("Pilih layanannya dulu di langkah 1.", text::model_example);
        let source = link.provider.map(text::key_source);
        let fields = || div().max_w(px(480.)).flex().flex_col().gap_3();
        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(
                stage("tahap-layanan", "1. Pilih layanan AI")
                    .child(muted("layanan-bantuan", "Layanan yang akunnya sudah Anda punya, atau yang ingin Anda pakai."))
                    .child(group("penyedia", "Layanan AI").children(providers))
                    .when(has_region, |stage| stage.child(group("region", "Region").children(regions)))
                    .children(warning.map(|text| notice("penyedia-catatan", &Notice::new(Tone::Attention, text)))),
            )
            .child(
                stage("tahap-kunci", "2. Isi kunci API dan nama modelnya")
                    .children(source.map(|text| muted("kunci-asal", text).max_w(px(760.))))
                    .child(
                        fields()
                            .when(is_open, |fields| {
                                fields.child(link.base.clone()).child(muted("alamat-contoh", BASE_HELP))
                            })
                            .child(link.key.clone())
                            .when(is_open, |fields| fields.child(muted("kunci-contoh", KEY_HELP)))
                            .child(link.model.clone())
                            .child(muted("id-model-contoh", example)),
                    )
                    .child(muted("terminal-bantuan", format!("{CLI_HELP}{HIDDEN_HELP}")).max_w(px(760.)))
                    .child(div().flex().flex_wrap().gap_3().children(offer).children(known).child(other)),
            )
            .child(
                stage("tahap-harga", "3. Salin harganya")
                    .child(
                        muted(
                            "harga-guna",
                            "Dari halaman harga layanan itu. COSMUS memakainya untuk menghitung dan membatasi biaya \
                             sebelum mengirim. Tanpa harga, tidak ada yang dikirim.",
                        )
                        .max_w(px(760.)),
                    )
                    .child(fields().children(link.money.new.clone()).child(muted("harga-bantuan", PRICE_HELP))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(button(
                        "hubungkan",
                        self.busy.unwrap_or("Hubungkan"),
                        Look::Primary,
                        self.busy.is_none(),
                        cx.listener(|shell, _, window, cx| shell.connect_model(window, cx)),
                    ))
                    .child(muted("hubungkan-sesudah", "Komputer ini akan meminta Anda membuktikan diri.")),
            )
    }
}

fn cloud_help() -> String {
    format!(
        "Isi tugas hanya keluar dari komputer ini dengan persetujuan Anda. Kunci API tersimpan di {VAULT} komputer ini, \
         dan tidak pernah ditulis di log atau cadangan."
    )
}

/// Satu langkah isian, dengan judulnya sendiri.
fn stage(id: &'static str, name: &'static str) -> Div {
    div()
        .pt_4()
        .border_t_1()
        .border_color(theme::now().border)
        .flex()
        .flex_col()
        .gap_3()
        .child(heading(id, name).text_size(px(15.)).line_height(px(22.)))
}

/// Nama file tanpa letaknya. `auth.json` sendiri tidak mengatakan milik siapa.
fn file_name(path: &std::path::Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = spelled(&name).into_owned();
    if path.ends_with(".codex/auth.json") { format!("{name} milik Codex") } else { name }
}

fn not_taken(error: CliError, name: &str) -> String {
    match error {
        CliError::NoKey => format!("Tidak ada OPENAI_API_KEY di {name}."),
        CliError::Computed => format!(
            "Nilai di {name} ditulis sebagai perintah atau variabel lain. COSMUS tidak menjalankannya, jadi tempel \
             kuncinya di kolom."
        ),
        CliError::TooLarge => format!("{name} terlalu besar untuk sebuah konfigurasi. Paling besar 256 KB."),
        CliError::Unreadable => format!("{name} tidak bisa dibaca."),
    }
}

/// Kalimat dialog OS. Menyebut tujuan dan modelnya, karena dialog itu bisa muncul di atas aplikasi lain.
fn reason(new: &NewModel) -> String {
    let to = new.connection();
    format!(
        "menghubungkan model {} di {}, {}",
        to.model_ref,
        text::place(to.provider, to.region, to.base.as_ref()),
        priced(new.price())
    )
}

pub(crate) fn connect(feed: &Feed, new: &NewModel, proof: Confirmation) -> Said {
    feed.app.connect_model(new, proof).map_err(|error| text::app_error(&error))?;
    let to = new.connection();
    let text = format!(
        "Model {} di {} terhubung. Belum ada isi yang dikirim.",
        to.model_ref,
        text::place(to.provider, to.region, to.base.as_ref())
    );
    Ok(Notice::new(Tone::Good, text))
}

pub(crate) fn allow(feed: &Feed, proof: Confirmation) -> Said {
    feed.app.allow_cloud(proof).map_err(|error| text::app_error(&error))?;
    Ok(Notice::new(Tone::Good, "Model cloud diizinkan. Setiap pengiriman tetap menunggu persetujuan Anda."))
}

fn connection(index: usize, model: &ModelProfile) -> Stateful<Div> {
    let name = text::connection(model);
    let is_checkable = model.cloud.as_ref().is_some_and(|cloud| can_check(cloud.provider));
    let about = if is_checkable {
        "Kunci API tersimpan di perangkat ini."
    } else {
        "Kunci API tersimpan di perangkat ini. Sambungannya diuji saat pengiriman pertama."
    };
    let base = model.cloud.as_ref().and_then(|cloud| cloud.base.as_ref());
    let about = base.map_or_else(|| about.to_owned(), |base| format!("Isi dikirim ke {base}. {about}"));
    let price = model.price.map_or_else(
        || "Harganya belum diisi, jadi COSMUS belum mengirim apa pun ke model ini.".to_owned(),
        |price| format!("Harga {}.", priced(price)),
    );
    div()
        .id(("koneksi", index))
        .role(Role::Group)
        .aria_label(name.clone())
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w(px(220.))
                .child(line("nama", name))
                .child(muted("keterangan", about))
                .child(muted("harga", price)),
        )
}

fn option(
    id: String,
    label: &'static str,
    is_chosen: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Control {
    button(id, label, if is_chosen { Look::Chosen } else { Look::Secondary }, true, on_click)
        .role(Role::RadioButton)
        .aria_toggled(is_chosen.into())
}
