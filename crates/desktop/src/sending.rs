//! Pratinjau pengiriman ke model cloud. Yang tampil di sini persis yang dikirim, dan hanya tombol **Kirim** di sini
//! yang mengirimnya. Aturan membacanya ada di `review.rs`.

use std::sync::Arc;

use cosmus_app_core::{AppService, CloudPreview, Confirmation, Costs, Source, cost::about, spelled};
use gpui::{AnyElement, ClickEvent, Context, SharedString, Window, div, prelude::*, px};

use crate::{
    costs::expected,
    feed::Feed,
    review::{Review, detail, literal},
    safekeeping::{Said, confirm},
    shell::{Goal, Screen, Shell},
    text::{self, Notice, Tone},
    widgets::{Look, button, muted, notice, title},
};

/// Satu pratinjau yang menunggu keputusan.
pub(crate) struct Sending {
    preview: Arc<CloudPreview>,
    /// Biaya terbesarnya dan yang sudah terpakai, saat pratinjaunya dibuat.
    cost: String,
    system: SharedString,
    prompt: SharedString,
    has_hidden: bool,
    pub review: Review,
}

impl Sending {
    fn new(preview: CloudPreview, costs: &Costs, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let (system, prompt) = (spelled(&preview.system), spelled(&preview.prompt));
        let has_hidden = system != preview.system || prompt != preview.prompt;
        let chars = preview.system.chars().count() + preview.prompt.chars().count();
        let (system, prompt) = (system.into_owned().into(), prompt.into_owned().into());
        let review = Review::new(Some(format!("{} karakter", text::count(chars))), window, cx);
        let cost = expected(preview.cost, costs);
        Self { preview: Arc::new(preview), cost, system, prompt, has_hidden, review }
    }
}

impl Shell {
    /// Menyusun isi yang akan dikirim, lalu menampilkannya. Belum ada yang dikirim.
    pub(crate) fn preview_sending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.chosen_cloud().map(|model| (model.id.clone(), model.version));
        let task = self.chosen_task().map(|task| (task.id.clone(), task.version));
        let (Some((model, model_version)), Some((task, version))) = (model, task) else { return };
        let sources: Vec<Source> = self.excerpts().into_iter().map(|excerpt| excerpt.source).collect();
        let work =
            move |app: &AppService| app.preview_cloud(&task, version, &sources, (&model, model_version));
        let then = |shell: &mut Self, preview, window: &mut Window, cx: &mut Context<Self>| {
            // Selama disusun, pengguna bisa sudah pindah tugas atau halaman.
            if shell.screen() != Screen::Tasks {
                return;
            }
            let costs = shell.board().map(|board| board.costs).unwrap_or_default();
            if let Some(desk) = &mut shell.desk {
                desk.sending = Some(Sending::new(preview, &costs, window, cx));
            }
        };
        self.act("Menyusun pratinjau…", work, then, window, cx);
    }

    pub(crate) fn close_sending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.desk.as_mut().and_then(|desk| desk.sending.take()).is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn send(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(sending) = self.desk.as_ref().and_then(|desk| desk.sending.as_ref()) else { return };
        if !sending.review.accepts(event, now) {
            return;
        }
        let preview = sending.preview.clone();
        if self.needs_pin() {
            self.close_sending(window, cx);
            self.open_browser(Goal::Send(preview), window, cx);
            return;
        }
        let task = preview.task_id.clone();
        let work = move |feed: &Feed| {
            let proof = confirm(feed, preview.act(), &reason(&preview))?;
            Ok(deliver(feed, &preview, proof))
        };
        let then = move |shell: &mut Self,
                         result: Result<Said, Notice>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            // Verifikasi yang dibatalkan tidak mengubah apa pun, jadi pratinjaunya tetap terbuka.
            let sent = match result {
                Ok(sent) => sent,
                Err(refusal) => return shell.notice = Some(refusal),
            };
            shell.close_sending(window, cx);
            match sent {
                Ok(_) => shell.was_started(&task, window, cx),
                Err(refusal) => shell.notice = Some(refusal),
            }
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    pub(crate) fn sending_page(&self, sending: &Sending, cx: &mut Context<Self>) -> AnyElement {
        let preview = &sending.preview;
        let to = &preview.connection;
        let name = text::service(to.provider, to.base.as_ref());
        let about = format!(
            "Seluruh isi di bawah ini keluar dari perangkat Anda dan diproses {name} di {}. COSMUS mengirimnya satu \
             kali, dan biayanya ditagih ke pemilik kunci API.",
            preview.host
        );
        let refuse = button(
            "batal-kirim",
            "Batal",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.close_sending(window, cx)),
        );
        let send = cx.listener(|shell, event, window, cx| shell.send(event, window, cx));
        let label = self.busy.map_or_else(|| format!("Kirim ke {name}"), Into::into);
        let accept = |may_send| button("kirim", label, Look::Primary, may_send, send);
        self.review_page("pratinjau", format!("Pratinjau pengiriman ke {name}"), cx)
            .child(title("judul", format!("Kirim ke {name}?")).flex_none())
            .child(muted("tentang", about).flex_none().max_w(px(760.)))
            .child(sending.review.pane("isi-kirim", "Isi yang akan dikirim", content(sending)))
            .child(self.review_actions(&sending.review, "mengirim", refuse, None, accept, cx))
            .into_any_element()
    }
}

/// Kalimat dialog OS untuk satu pengiriman.
fn reason(preview: &CloudPreview) -> String {
    let to = &preview.connection;
    format!(
        "mengirim isi tugas yang baru Anda baca ke model {} di {}, paling banyak {}",
        to.model_ref,
        text::place(to.provider, to.region, to.base.as_ref()),
        about(preview.cost)
    )
}

/// Hanya dipanggil dari thread yang boleh memblokir.
pub(crate) fn deliver(feed: &Feed, preview: &CloudPreview, proof: Confirmation) -> Said {
    feed.app.send_to_cloud(preview, proof).map_err(|error| text::app_error(&error))?;
    let to = &preview.connection;
    let place = text::place(to.provider, to.region, to.base.as_ref());
    Ok(Notice::new(Tone::Info, format!("Isi tugas masuk antrean pengiriman ke {place}.")))
}

/// Tujuan, batas, dan seluruh isinya. Semuanya harus pernah terlihat sebelum bisa dikirim.
fn content(sending: &Sending) -> gpui::Div {
    let preview = &sending.preview;
    let to = &preview.connection;
    let limits = format!(
        "{} panggilan, paling banyak {} token masukan dan {} token jawaban",
        if preview.limits.model_calls == 1 {
            "Satu".into()
        } else {
            text::number(preview.limits.model_calls)
        },
        text::number(preview.input_ceiling),
        text::number(preview.limits.output_tokens)
    );
    div()
        .child(detail("kirim-tugas", "Tugas", spelled(&preview.task_title).into_owned()))
        .child(detail("kirim-provider", "Provider", text::provider(to.provider)))
        .children(to.region.map(|region| {
            detail("kirim-region", "Region", format!("{} ({})", text::region(region), region.as_str()))
        }))
        .child(detail("kirim-model", "Model", to.model_ref.clone()))
        .child(detail("kirim-alamat", "Alamat", preview.host.clone()))
        .child(detail("kirim-batas", "Batas", limits))
        .child(detail("kirim-biaya", "Biaya", sending.cost.clone()))
        .when(sending.has_hidden, |inner| inner.child(notice("karakter", &hidden())))
        .child(muted("sistem-label", "Petunjuk untuk model").pt_2())
        .child(literal("sistem", sending.system.clone()))
        .child(muted("pesan-label", "Isi tugas dan bahannya").pt_2())
        .child(literal("pesan-isi", sending.prompt.clone()))
}

pub(crate) fn hidden() -> Notice {
    let text = "Ada karakter yang tidak terlihat atau mengubah arah teks. Kodenya ditulis seperti [U+202E].";
    Notice::new(Tone::Attention, text)
}
