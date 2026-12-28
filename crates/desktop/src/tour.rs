//! Tur menu: satu kartu untuk tiap halaman, di samping menunya, di atas halaman yang sebenarnya. Dimulai sekali sesudah
//! persiapan selesai, bisa dilewati kapan saja, dan bisa diputar lagi dari Pengaturan. Selama tur, isi halamannya tidak
//! bisa ditekan. **Hentikan otomasi** dan **Kunci** di bilah atas tetap bekerja.

use cosmus_app_core::{GuidePart, Part};
use gpui::{Context, FocusHandle, KeyBinding, Role, Window, actions, div, prelude::*, px};

use crate::{
    screens::{HEADER, rail},
    shell::{Page, Shell},
    theme,
    widgets::{Look, button, heading, line, muted},
};

const CARD: f32 = 400.;
/// Perkiraan tinggi kartu, supaya kartunya tidak keluar dari jendela.
const TALL: f32 = 340.;

actions!(tur, [NextStop, PreviousStop]);

pub fn bind_keys(cx: &mut gpui::App) {
    let context = Some("Tur");
    cx.bind_keys([
        KeyBinding::new("right", NextStop, context),
        KeyBinding::new("left", PreviousStop, context),
    ]);
}

struct Stop {
    page: Page,
    /// ID menu yang ditandai di rail.
    menu: &'static str,
    /// Bagian yang harus ditawarkan profilnya.
    part: Option<Part>,
    title: &'static str,
    /// Kegunaannya.
    what: &'static str,
    /// Yang pertama bisa dilakukan di sana.
    first: &'static str,
}

const STOPS: &[Stop] = &[
    Stop {
        page: Page::Office,
        menu: "menu-kantor",
        part: None,
        title: "Kantor",
        what: "Di sini Anda melihat siapa sedang mengerjakan apa, dan yang menunggu jawaban Anda.",
        first: if cfg!(feature = "pilot") {
            "Lihat kolom kanan setiap kali membuka COSMUS. Yang butuh keputusan Anda selalu tampil di sana."
        } else {
            "Tekan Aktifkan otomasi di bilah atas setiap kali COSMUS baru dibuka, supaya agen boleh membaca aplikasi."
        },
    },
    Stop {
        page: Page::Crew,
        menu: "menu-agen",
        part: None,
        title: "Agen",
        what: "Anggota tim Anda. Ada yang menyusun rencana, ada yang mengerjakan, dan ada yang memeriksa hasilnya.",
        first: "Buka satu agen untuk membaca perannya, mengubah instruksinya, atau memberinya tugas.",
    },
    Stop {
        page: Page::Tasks,
        menu: "menu-tugas",
        part: None,
        title: "Tugas",
        what: "Tempat memberi pekerjaan. Tulis hasil yang Anda inginkan dengan kalimat biasa, lalu pilih agennya.",
        first: "Buat proyek, tekan Tugas baru, lalu Jalankan. Hasilnya baru selesai setelah Anda menyetujuinya.",
    },
    Stop {
        page: Page::Workflows,
        menu: "menu-tugas",
        part: Some(Part::Apps),
        title: "Workflow dan jadwal",
        what: "Dibuka dari Tugas. Di sini Anda mengatur aplikasi yang boleh dibaca, Kendali AI, dan pekerjaan yang \
               berulang.",
        first: "Pilih satu aplikasi untuk mengubah izinnya, atau tulis tujuan supaya AI mengerjakannya di aplikasi itu.",
    },
    Stop {
        page: Page::Inbox,
        menu: "menu-inbox",
        part: Some(Part::Agenda),
        title: "Kotak masuk",
        what: "Kabar dari kalender, pengingat, dan sumber lain yang Anda nyalakan, terkumpul di satu daftar.",
        first: "Nyalakan sumbernya, lalu jadikan satu kabar sebagai tugas dengan sekali tekan.",
    },
    Stop {
        page: Page::Knowledge,
        menu: "menu-pengetahuan",
        part: None,
        title: "Pengetahuan",
        what: "Bahan yang boleh dirujuk agen: dokumen yang Anda impor, dan hasil pekerjaan yang sudah selesai.",
        first: "Impor satu dokumen, misalnya daftar harga, supaya jawaban agen memakai data Anda.",
    },
    Stop {
        page: Page::History,
        menu: "menu-riwayat",
        part: None,
        title: "Riwayat",
        what: "Catatan semua yang terjadi: siapa yang mengerjakan, apa yang disetujui, dan apa yang ditolak.",
        first: "Buka saat Anda ingin tahu mengapa sebuah tugas berhenti atau siapa yang menyetujuinya.",
    },
    Stop {
        page: Page::Usage,
        menu: "menu-pemakaian",
        part: None,
        title: "Pemakaian",
        what: "Jumlah token dan biaya model AI, untuk tiap tugas dan tiap model.",
        first: "Periksa di sini bila Anda memakai model cloud dan ingin tahu berapa yang sudah terpakai.",
    },
    Stop {
        page: Page::Models,
        menu: "menu-model",
        part: None,
        title: "Model AI",
        what: "Otak agen Anda. Baris teratas selalu mengatakan apakah modelnya siap, dan apa yang masih kurang.",
        first: "Ganti atau tambah model kapan saja tanpa mengulang persiapan.",
    },
    Stop {
        page: Page::Settings,
        menu: "menu-pengaturan",
        part: None,
        title: "Pengaturan",
        what: if cfg!(feature = "pilot") {
            "Lisensi uji coba, tema, kunci otomatis, dan cadangan."
        } else {
            "Telegram, cadangan, suara, layanan lain, kunci otomatis, dan tampilan."
        },
        first: "Buat satu cadangan sekarang. Tur ini juga bisa diputar lagi dari sini.",
    },
];

pub(crate) struct Tour {
    stop: usize,
    session_id: Option<String>,
    next: FocusHandle,
    back: FocusHandle,
    skip: FocusHandle,
}

impl Shell {
    fn stops(&self) -> Vec<&'static Stop> {
        STOPS.iter().filter(|stop| stop.part.is_none_or(|part| self.offers(part))).collect()
    }

    /// Memulai tur sesudah persiapan, dan menjaga halamannya tetap sama dengan kartunya. Selama terkunci turnya menunggu.
    pub(crate) fn sync_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else { return };
        let session_id = snapshot.status.session_id.clone();
        if self.tour.as_ref().is_some_and(|tour| tour.session_id != session_id) || snapshot.opened.is_none() {
            // Terkunci menyembunyikan ruang kerjanya, tetapi tidak menutupnya.
            if snapshot.status.lock.is_none() {
                self.tour = None;
            }
            return;
        }
        let is_wanted = !snapshot.guide.is_toured && !self.was_toured && !self.leaves_guide;
        if self.guide.is_some() || self.intro.is_some() {
            return;
        }
        if self.tour.is_none() && is_wanted {
            self.begin_tour(window, cx);
        }
        if let Some(stop) = self.tour.as_ref().and_then(|tour| self.stops().get(tour.stop).copied()) {
            self.page = stop.page;
        }
    }

    fn begin_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session_id = self.snapshot().and_then(|snapshot| snapshot.status.session_id.clone());
        let [next, back, skip] = std::array::from_fn(|_| cx.focus_handle());
        next.focus(window, cx);
        self.tour = Some(Tour { stop: 0, session_id, next, back, skip });
    }

    /// Dari Pengaturan, kapan saja.
    pub(crate) fn play_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_tour(window, cx);
        self.go_to_stop(0, window, cx);
    }

    fn go_to_stop(&mut self, stop: usize, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.screen();
        let Some(tour) = &mut self.tour else { return };
        tour.stop = stop;
        self.enter(before, false, window, cx);
        if let Some(tour) = &self.tour {
            tour.next.focus(window, cx);
        }
        cx.notify();
    }

    fn turn_stop(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(stop) = self.tour.as_ref().and_then(|tour| tour.stop.checked_add_signed(by)) else { return };
        if stop >= self.stops().len() {
            self.end_tour(Page::Tasks, window, cx);
        } else {
            self.go_to_stop(stop, window, cx);
        }
    }

    /// Selesai atau dilewati. Keduanya berarti tidak ditawarkan lagi.
    pub(crate) fn end_tour(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.tour.take().is_none() {
            return;
        }
        let is_recorded = self.snapshot().is_some_and(|snapshot| snapshot.guide.is_toured);
        if !std::mem::replace(&mut self.was_toured, true) && !is_recorded {
            self.record(GuidePart::Tour);
        }
        self.turn_to(page, window, cx);
        self.focus.focus(window, cx);
    }

    /// Ditutup tanpa dicatat selesai.
    pub(crate) fn pause_tour(&mut self) {
        if self.tour.take().is_some() {
            self.was_toured = true;
        }
    }

    pub(crate) fn tour_focus(&self) -> Option<&FocusHandle> {
        self.tour.as_ref().map(|tour| &tour.next)
    }

    /// Tab hanya berpindah di antara tombol turnya, supaya tidak menekan yang ada di belakang kartunya.
    pub(crate) fn tab_in_tour(&self, is_forward: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(tour) = self.tour.as_ref().filter(|_| !self.screen().is_outside()) else { return false };
        let ring: Vec<&FocusHandle> = if tour.stop == 0 {
            vec![&tour.next, &tour.skip]
        } else {
            vec![&tour.next, &tour.skip, &tour.back]
        };
        let here = ring.iter().position(|handle| handle.is_focused(window));
        let to = match (here, is_forward) {
            (None, _) => 0,
            (Some(at), true) => (at + 1) % ring.len(),
            (Some(at), false) => (at + ring.len() - 1) % ring.len(),
        };
        ring[to].focus(window, cx);
        true
    }

    /// Menu yang sedang dijelaskan.
    pub(crate) fn toured_menu(&self) -> Option<&'static str> {
        let tour = self.tour.as_ref()?;
        Some(self.stops().get(tour.stop)?.menu)
    }

    // Gambar

    /// `menus` memuat ID menu di rail, berurutan, dan `row` jarak antar menunya.
    pub(crate) fn tour_card(
        &self,
        menus: &[&str],
        row: f32,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let tour = self.tour.as_ref()?;
        let stops = self.stops();
        let stop = *stops.get(tour.stop)?;
        let palette = theme::now();
        let index = menus.iter().position(|menu| *menu == stop.menu).unwrap_or_default();
        let room = (self.height - HEADER - TALL - 16.).max(8.);
        let top = (index as f32 * row + 8.).min(room);
        let left = rail(self.width) + 12.;
        let width = CARD.min(self.width - left - 16.);
        let (count, is_last) = (stops.len(), tour.stop + 1 == stops.len());
        let label =
            format!("Tur, {} dari {count}. {}. {} {}", tour.stop + 1, stop.title, stop.what, stop.first);
        let dots = (0..count).map(|at| {
            div().size(px(6.)).rounded_full().bg(if at == tour.stop {
                palette.primary
            } else {
                palette.input
            })
        });
        let forward = button(
            "tur-lanjut",
            if is_last { "Selesai, buka Tugas" } else { "Lanjut" },
            Look::Primary,
            true,
            cx.listener(|shell, _, window, cx| shell.turn_stop(1, window, cx)),
        )
        .focused_by(&tour.next);
        let back = button(
            "tur-kembali",
            "Kembali",
            Look::Secondary,
            true,
            cx.listener(|shell, _, window, cx| shell.turn_stop(-1, window, cx)),
        )
        .focused_by(&tour.back);
        let skip = button(
            "tur-lewati",
            "Lewati tur",
            Look::Plain,
            true,
            cx.listener(|shell, _, window, cx| shell.end_tour(Page::Office, window, cx)),
        )
        .focused_by(&tour.skip);
        let card = div()
            .id("tur")
            .debug_selector(|| "tur".into())
            .role(Role::Dialog)
            .aria_label(label)
            .key_context("Tur")
            .on_action(cx.listener(|shell, _: &NextStop, window, cx| shell.turn_stop(1, window, cx)))
            .on_action(cx.listener(|shell, _: &PreviousStop, window, cx| shell.turn_stop(-1, window, cx)))
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(width))
            .p_5()
            .rounded(px(theme::RADIUS_PANEL))
            .bg(theme::opaque(palette.raised))
            .border_2()
            .border_color(palette.focus)
            .shadow(theme::lift(36.))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        muted("tur-ke", format!("Tur menu, {} dari {count}", tour.stop + 1))
                            .text_size(px(13.)),
                    )
                    .child(div().flex().items_center().gap_1().children(dots.collect::<Vec<_>>())),
            )
            .child(heading("tur-judul", stop.title).text_size(px(20.)))
            .child(line("tur-guna", stop.what))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(theme::RADIUS_INSET))
                    .bg(palette.tint)
                    .child(line("tur-awal", format!("Mulai dari sini: {}", stop.first))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(forward)
                    .when(tour.stop > 0, |row| row.child(back))
                    .when(!is_last, |row| row.child(skip)),
            );
        // Halamannya tetap terlihat di belakang kartunya, tetapi tidak bisa ditekan.
        let veil = div().absolute().top_0().left(px(rail(self.width))).right_0().bottom_0().bg(gpui::Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: if palette.is_dark { 0.45 } else { 0.18 },
        });
        Some(
            div()
                .id("tur-lapisan")
                .occlude()
                .absolute()
                .top(px(HEADER))
                .left_0()
                .right_0()
                .bottom_0()
                .child(veil)
                .child(card),
        )
    }
}
