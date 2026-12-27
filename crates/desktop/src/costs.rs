//! Harga koneksi dan batas biaya, di Pengaturan bagian Model cloud. Angkanya ditulis orangnya, dan mengubahnya butuh
//! bukti kehadiran karena bisa membuat lebih banyak permintaan berbayar keluar.

use cosmus_app_core::{
    Call, Confirmation, Costs, ModelProfile, NewPrice,
    cost::{CostLimits, Price, about, exact, parse_limit, parse_price},
    cost_limits_act,
    rules::UsageState,
};
use gpui::{App, Context, Div, Entity, Window, div, prelude::*, px};

use crate::{
    feed::Feed,
    safekeeping::{Said, confirm, said},
    shell::{Goal, Shell},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{Control, Look, button, heading, line, muted},
};

/// Cukup untuk `US$1.000.000,00`.
const AMOUNT_CHARS: usize = 16;
pub(crate) const PRICE_HELP: &str = "Salin harganya dari halaman harga provider, dalam dolar AS untuk satu juta token. Tulis 0 bila layanannya \
     tidak menagih per token.";
const LIMITS_HELP: &str = "Sebelum setiap pengiriman, COSMUS mencadangkan biaya terbesarnya. Bila batasnya tidak cukup, tidak ada yang \
     dikirim. Angkanya dihitung dari harga yang Anda isi, jadi yang menentukan tetap tagihan provider.";
const BAD_PRICE: &str = "Isi kedua harganya dengan angka, misalnya 2,50, tanpa pemisah ribuan. Tulis 0 bila layanannya tidak \
     menagih per token.";
const BAD_LIMIT: &str = "Tulis batasnya dengan angka, misalnya 5 atau 12,50, tanpa pemisah ribuan. Kosongkan bila tidak ingin \
     dibatasi.";

type Pair = [Entity<TextField>; 2];

pub(crate) struct Money {
    /// Harga koneksi yang sedang dibuat.
    pub new: Pair,
    price: Pair,
    limits: Pair,
    editing: Option<Editing>,
}

#[derive(PartialEq, Eq)]
enum Editing {
    /// ID koneksinya.
    Price(String),
    Limits,
}

impl Money {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let mut pair = |fields: [(&'static str, &'static str); 2]| {
            fields.map(|(id, label)| {
                cx.new(|cx| TextField::new(id, Kind::Text, label, label, AMOUNT_CHARS, cx).titled())
            })
        };
        const INPUT: &str = "Harga masukan (US$ per 1 juta token)";
        const OUTPUT: &str = "Harga jawaban (US$ per 1 juta token)";
        Self {
            new: pair([("harga-masuk", INPUT), ("harga-keluar", OUTPUT)]),
            price: pair([("ubah-harga-masuk", INPUT), ("ubah-harga-keluar", OUTPUT)]),
            limits: pair([("batas-harian", "Batas harian (US$)"), ("batas-bulanan", "Batas bulanan (US$)")]),
            editing: None,
        }
    }

    /// Harga koneksi yang sedang dibuat, atau yang perlu diperbaiki.
    pub fn new_price(&self, cx: &App) -> Result<Price, Notice> {
        price_in(&self.new, cx)
    }
}

fn price_in(fields: &Pair, cx: &App) -> Result<Price, Notice> {
    let [input, output] = fields.each_ref().map(|field| parse_price(field.read(cx).text()));
    let price = input.zip(output).and_then(|(input, output)| Price::new(input, output));
    price.ok_or_else(|| Notice::new(Tone::Attention, BAD_PRICE))
}

fn limits_in(fields: &Pair, cx: &App) -> Result<CostLimits, Notice> {
    let read = |field: &Entity<TextField>| match field.read(cx).text().trim() {
        "" => Ok(None),
        text => parse_limit(text).map(Some).ok_or(BAD_LIMIT),
    };
    let limits = |fields: &Pair| Ok(CostLimits { daily: read(&fields[0])?, monthly: read(&fields[1])? });
    match limits(fields) {
        Ok(limits) if limits.is_sensible() => Ok(limits),
        Ok(_) => Err("Batas harian tidak boleh lebih besar dari batas bulanan."),
        Err(text) => Err(text),
    }
    .map_err(|text| Notice::new(Tone::Attention, text))
}

/// Seperti yang bisa diketik lagi di kolomnya.
fn typed(micros: i64) -> String {
    exact(micros).replace("US$", "").replace('.', "")
}

impl Shell {
    fn edit(&mut self, editing: Editing, held: [String; 2], window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = self.desk.as_mut().filter(|_| self.busy.is_none()) else { return };
        let money = &mut desk.link.money;
        let fields = if editing == Editing::Limits { &money.limits } else { &money.price };
        for (field, text) in fields.iter().zip(&held) {
            field.update(cx, |field, cx| field.set_text(text, window, cx));
        }
        money.editing = Some(editing);
        self.notice = None;
        cx.notify();
    }

    /// Membuka isian harga sebuah koneksi yang belum punya harga.
    pub(crate) fn fill_price(&mut self, model_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(Editing::Price(model_id), Default::default(), window, cx);
    }

    fn stop_editing(&mut self, cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            desk.link.money.editing = None;
            cx.notify();
        }
    }

    fn save_price(&mut self, model: &ModelProfile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(money) = self.desk.as_ref().map(|desk| &desk.link.money).filter(|_| self.busy.is_none())
        else {
            return;
        };
        let price = match price_in(&money.price, cx) {
            Ok(price) => price,
            Err(notice) => return self.say(notice, cx),
        };
        let new = NewPrice { model: (model.id.clone(), model.version), price };
        if self.needs_pin() {
            return self.open_browser(Goal::Price(new), window, cx);
        }
        let reason = format!("memakai harga {} untuk {}", priced(price), text::connection(model));
        let work = move |feed: &Feed| set_price(feed, &new, confirm(feed, new.act(), &reason)?);
        self.run("Menunggu verifikasi…", work, Self::was_saved, window, cx);
    }

    fn save_limits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(money) = self.desk.as_ref().map(|desk| &desk.link.money).filter(|_| self.busy.is_none())
        else {
            return;
        };
        let limits = match limits_in(&money.limits, cx) {
            Ok(limits) => limits,
            Err(notice) => return self.say(notice, cx),
        };
        if self.needs_pin() {
            return self.open_browser(Goal::CostLimits(limits), window, cx);
        }
        let reason = format!("memakai batas biaya model cloud: {}", limited(limits));
        let act = cost_limits_act(limits);
        let work = move |feed: &Feed| set_limits(feed, limits, confirm(feed, act, &reason)?);
        self.run("Menunggu verifikasi…", work, Self::was_saved, window, cx);
    }

    /// Verifikasi yang dibatalkan tidak menutup isiannya.
    fn was_saved(&mut self, result: Said, _: &mut Window, cx: &mut Context<Self>) {
        if result.is_ok() {
            self.stop_editing(cx);
        }
        self.notice = said(result);
    }

    fn say(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.notice = Some(notice);
        cx.notify();
    }

    // Gambar

    pub(crate) fn price_button(&self, index: usize, model: &ModelProfile, cx: &mut Context<Self>) -> Control {
        let held = model.price.map_or_else(Default::default, |price| [price.input, price.output].map(typed));
        let id = model.id.clone();
        let label = if model.price.is_some() { "Ubah harga" } else { "Isi harga" };
        button(
            format!("harga-{index}"),
            label,
            if model.price.is_some() { Look::Plain } else { Look::Primary },
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| {
                shell.edit(Editing::Price(id.clone()), held.clone(), window, cx);
            }),
        )
        .aria_label(format!("{label} {}", text::connection(model)))
    }

    /// Isian harga di bawah koneksinya, selama sedang diubah.
    pub(crate) fn price_form(&self, model: &ModelProfile, cx: &mut Context<Self>) -> Option<Div> {
        let money = &self.desk.as_ref()?.link.money;
        if money.editing.as_ref() != Some(&Editing::Price(model.id.clone())) {
            return None;
        }
        let model = model.clone();
        let save = cx.listener(move |shell, _, window, cx| shell.save_price(&model, window, cx));
        Some(self.amounts(&money.price, PRICE_HELP, ("simpan-harga", "Simpan harga"), save, cx))
    }

    pub(crate) fn cost_section(
        &self,
        costs: &Costs,
        may_change: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let money = &self.desk.as_ref()?.link.money;
        let is_editing = money.editing == Some(Editing::Limits);
        let [today, month] = spent(costs);
        let held = [costs.limits.daily, costs.limits.monthly];
        let held = held.map(|limit| limit.map(typed).unwrap_or_default());
        let label = if costs.limits == CostLimits::default() { "Pasang batas" } else { "Ubah batas" };
        let change = button(
            "ubah-batas",
            label,
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| {
                shell.edit(Editing::Limits, held.clone(), window, cx);
            }),
        );
        let save = cx.listener(|shell, _, window, cx| shell.save_limits(window, cx));
        let section = div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .child(heading("biaya-judul", "Batas biaya"))
            .child(muted("biaya-bantuan", LIMITS_HELP).max_w(px(760.)))
            .child(line("biaya-hari", today))
            .child(line("biaya-bulan", month));
        Some(match (may_change, is_editing) {
            (false, _) => section,
            (true, false) => section.child(div().flex().child(change)),
            (true, true) => {
                let help = "Kosongkan yang tidak ingin dibatasi.";
                section.child(self.amounts(&money.limits, help, ("simpan-batas", "Simpan batas"), save, cx))
            }
        })
    }

    fn amounts(
        &self,
        fields: &Pair,
        help: &'static str,
        (id, label): (&'static str, &'static str),
        save: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_ready = self.busy.is_none();
        let close = cx.listener(|shell, _, _, cx| shell.stop_editing(cx));
        div()
            .max_w(px(480.))
            .flex()
            .flex_col()
            .gap_3()
            .children(fields.clone())
            .child(muted("angka-bantuan", help))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(button(id, self.busy.unwrap_or(label), Look::Primary, is_ready, save))
                    .child(button("batal-angka", "Batal", Look::Secondary, is_ready, close)),
            )
    }
}

pub(crate) fn set_price(feed: &Feed, new: &NewPrice, proof: Confirmation) -> Said {
    feed.app.set_price(new, proof).map_err(|error| text::app_error(&error))?;
    let text = format!("Harganya sekarang {}. Berlaku mulai pengiriman berikutnya.", priced(new.price));
    Ok(Notice::new(Tone::Good, text))
}

pub(crate) fn set_limits(feed: &Feed, limits: CostLimits, proof: Confirmation) -> Said {
    feed.app.set_cost_limits(limits, proof).map_err(|error| text::app_error(&error))?;
    Ok(Notice::new(Tone::Good, format!("Batas biaya tersimpan: {}.", limited(limits))))
}

pub(crate) fn priced(price: Price) -> String {
    if price.is_free() {
        return "tanpa biaya per token".into();
    }
    format!("{} masukan dan {} jawaban per 1 juta token", exact(price.input), exact(price.output))
}

fn limited(limits: CostLimits) -> String {
    let part = |limit: Option<i64>, name: &str| {
        limit.map_or_else(|| format!("tanpa batas {name}"), |limit| format!("{} {name}", exact(limit)))
    };
    format!("{} dan {}", part(limits.daily, "per hari"), part(limits.monthly, "per bulan"))
}

/// Yang sudah terpakai hari ini dan bulan ini.
fn spent(costs: &Costs) -> [String; 2] {
    let part = |name: &str, spent: i64, limit: Option<i64>| match limit {
        Some(limit) => format!("{name} {} dari batas {}", about(spent), exact(limit)),
        None => format!("{name} {}, tanpa batas", about(spent)),
    };
    [part("Hari ini", costs.today, costs.limits.daily), part("Bulan ini", costs.month, costs.limits.monthly)]
}

/// Kalimat di pratinjau pengiriman.
pub(crate) fn expected(cost: i64, costs: &Costs) -> String {
    let [today, month] = spent(costs);
    format!("Paling banyak {}. {today}. {month}.", about(cost))
}

/// Biaya satu baris di Pemakaian.
pub(crate) fn cost_of(call: Option<&Call>) -> String {
    match call.map(|call| (call.cost, call.usage_state)) {
        Some((Some(cost), UsageState::Reported)) => about(cost),
        Some((Some(cost), _)) => format!("{} dicadangkan", about(cost)),
        Some((None, _)) if call.is_some_and(|call| call.provider_key != "llama_cpp") => {
            "Tidak dicatat".into()
        }
        _ => "Tanpa biaya".into(),
    }
}
