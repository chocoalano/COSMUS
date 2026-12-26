//! Model cloud di Pengaturan: izin ruang kerja, daftar koneksi, dan isian untuk menghubungkan yang baru.

use std::sync::Arc;

use cosmus_app_core::{
    AddressError, AppService, BaseUrl, Confirmation, ModelProfile, NewModel, OpenedWorkspace, can_check,
    rules::{Ability, Provider, Region},
    whole_workspace,
};
use gpui::{Context, Div, Entity, Role, Stateful, Window, div, prelude::*, px};
use secrecy::{ExposeSecret, SecretString};

use crate::{
    feed::Feed,
    preferences::switch,
    safekeeping::{Said, confirm, said},
    shell::{Goal, Shell},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{Control, Look, button, group, line, muted, notice, section},
};

const MODEL_CHARS: usize = 128;
const KEY_CHARS: usize = 512;
const BASE_CHARS: usize = 200;

const BASE_HELP: &str = "Contohnya https://ai.contoh.com/v1. Alamatnya harus HTTPS di internet publik, dan tidak bisa diganti setelah \
     terhubung.";
const KEY_HELP: &str = "Isi dengan nilai OPENAI_API_KEY dari layanan itu.";

/// Isian koneksi baru. Provider tidak dipilihkan, supaya kunci tidak terkirim ke provider yang salah.
pub(crate) struct Link {
    provider: Option<Provider>,
    region: Option<Region>,
    base: Entity<TextField>,
    model: Entity<TextField>,
    pub key: Entity<TextField>,
    /// Koneksi yang diputus bila tombolnya ditekan sekali lagi.
    parting: Option<String>,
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
            parting: None,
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
        let key = link.key.update(cx, |field, cx| field.take_secret(window, cx));
        // Isian yang salah diketahui sebelum orangnya diminta membuktikan diri.
        let new = match NewModel::new(provider, region, base.as_deref(), &model, &key) {
            Ok(new) => new,
            Err(error) => {
                self.give_back_key(&key, window, cx);
                self.note(&error);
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
                for field in [&desk.link.model, &desk.link.base] {
                    field.update(cx, |field, cx| field.clear(window, cx));
                }
                (desk.link.provider, desk.link.region) = (None, None);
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
    fn fill_offered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(desk), Some(offered)) = (&mut self.desk, self.feed.app.offered()) else { return };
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

    fn turn_cloud(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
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
                row.children(self.connection_actions(index, model, link, is_allowed, cx))
            } else {
                row
            }
        });
        let rows: Vec<_> = rows.collect();
        let section = section("cloud-judul", "Model cloud")
            .child(muted(
                "cloud-bantuan",
                "Isi hanya keluar dari perangkat ini setelah Anda melihat seluruhnya dan menyetujuinya, satu \
                 persetujuan untuk satu pengerjaan. Kunci API tersimpan di penyimpanan kunci milik OS.",
            ))
            .child(switch(
                "izin-cloud",
                "Izinkan model cloud",
                "Berlaku untuk ruang kerja ini. Mematikannya menghentikan pengiriman yang sedang berjalan.",
                is_allowed,
                self.busy.is_none() && may_change,
                cx.listener(move |shell, _, window, cx| shell.turn_cloud(!is_allowed, window, cx)),
            ))
            .when(rows.is_empty(), |section| section.child(line("tanpa-cloud", "Belum ada model cloud.")))
            .children(rows);
        Some(if may_change {
            section.child(self.link_form(link, cx))
        } else {
            section.child(line("cloud-pemilik", "Hanya pemilik dan admin ruang kerja yang bisa mengubahnya."))
        })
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
                cx.listener(|shell, _, window, cx| shell.fill_offered(window, cx)),
            )
        });
        let regions: Vec<_> = regions.filter(|_| has_region).collect();
        let warning = link.provider.and_then(text::provider_note);
        let example = link.provider.map_or("Pilih providernya dulu.", text::model_example);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .child(muted("hubungkan-label", "Hubungkan model dengan kunci API Anda sendiri"))
            .children(offer.map(|offer| div().flex().child(offer)))
            .child(group("penyedia", "Provider").children(providers))
            .when(has_region, |form| form.child(group("region", "Region").children(regions)))
            .children(warning.map(|text| notice("penyedia-catatan", &Notice::new(Tone::Attention, text))))
            .child(
                div()
                    .max_w(px(480.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .when(is_open, |fields| {
                        fields.child(link.base.clone()).child(muted("alamat-contoh", BASE_HELP))
                    })
                    .child(link.model.clone())
                    .child(muted("id-model-contoh", example))
                    .child(link.key.clone())
                    .when(is_open, |fields| fields.child(muted("kunci-contoh", KEY_HELP))),
            )
            .child(div().flex().child(button(
                "hubungkan",
                self.busy.unwrap_or("Hubungkan"),
                Look::Primary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.connect_model(window, cx)),
            )))
    }
}

/// Kalimat dialog OS. Menyebut tujuan dan modelnya, karena dialog itu bisa muncul di atas aplikasi lain.
fn reason(new: &NewModel) -> String {
    let to = new.connection();
    format!(
        "menghubungkan model {} di {}",
        to.model_ref,
        text::place(to.provider, to.region, to.base.as_ref())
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
    div()
        .id(("koneksi", index))
        .role(Role::Group)
        .aria_label(name.clone())
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(div().flex_1().min_w(px(220.)).child(line("nama", name)).child(muted("keterangan", about)))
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
