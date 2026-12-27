//! Kantor virtual: denah atau daftar, dan agen terpilih.
//!
//! Panel ini hanya menggambar simulasi lokal. Ia tidak punya jalan ke jaringan, model, atau database. Pilihan tampilan
//! dan pekerjaan dikirim ke [`crate::Shell`] lewat [`Asked`].

use std::{
    collections::{HashMap, hash_map::RandomState},
    hash::BuildHasher,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use cosmus_app_core::{Agent, Assignment, Board, OfficePreferences, OfficeView, OpenedWorkspace};
use cosmus_office_sim::{Activity, AgentView, Facing, Layout, Motion, Office};
use gpui::{
    AnyElement, Bounds, Context, Corners, Div, EventEmitter, FocusHandle, Image, ImageFormat, KeyBinding,
    Role, Stateful, Task, Window, actions, canvas, div, img, point, prelude::*, px, size,
};

use crate::{
    screens::{HEADER, rail},
    sprites::{self, Look, sprite},
    text::{self, Notice, Tone},
    theme,
    widgets::{self, Icon, Look as Button, MARGIN, button, icon, icon_button, muted, panel, pill, ring},
};

/// Paling banyak 30 gambar per detik, dan hanya selama ada yang berjalan di denah yang terlihat.
const FRAME: Duration = Duration::from_millis(33);
/// Jeda yang lebih panjang, misalnya setelah perangkat tidur, tidak dikejar.
const LONGEST_STEP: Duration = Duration::from_secs(60);
/// Balon selain milik agen terpilih, untuk yang membutuhkan perhatian.
const BALLOONS: usize = 3;
const BALLOON_WIDTH: f32 = 180.;
/// Sasaran klik terkecil.
const TARGET: f32 = 40.;
/// Besar satu kotak kisi karakter, dalam piksel denah.
const GRID: f32 = 3.;
/// Bingkai gelap di tepi gambar denah, dalam piksel denah. Tidak ikut digambar.
const FRAME_EDGE: f32 = 24.;
/// Jarak antara area agen dan panel di sampingnya.
pub(crate) const GAP: f32 = 16.;
/// Di bawah lebar isi ini keduanya bertumpuk.
const SIDE_BY_SIDE: f32 = 860.;
/// Lebar terkecil kolom di samping kantor, supaya angka Monitoring tetap satu baris.
const SIDE: f32 = 320.;
const TAG_WIDTH: f32 = 96.;
/// Tinggi judul halaman di atas kantor, bersama jaraknya.
const TITLE: f32 = 80.;

static LAYOUT: LazyLock<Arc<Layout>> = LazyLock::new(|| {
    let plan = include_str!("../../../assets/office/studio.json");
    Arc::new(Layout::parse(plan).expect("denah bawaan sudah diperiksa tes office_sim"))
});
static DAY: LazyLock<Arc<Image>> =
    LazyLock::new(|| webp(include_bytes!("../../../assets/office/studio-siang.webp")));
static NIGHT: LazyLock<Arc<Image>> =
    LazyLock::new(|| webp(include_bytes!("../../../assets/office/studio-malam.webp")));

fn webp(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Webp, bytes.to_vec()))
}

/// Denah yang sama, siang untuk tema terang dan malam untuk tema gelap.
fn backdrop(palette: &theme::Palette) -> Arc<Image> {
    if palette.is_dark { NIGHT.clone() } else { DAY.clone() }
}

/// Pemeran di perkenalan sistem: penampilan dan ruangnya.
const CAST: [(&str, &str); 7] = [
    ("raka", "planner"),
    ("mira", "planner"),
    ("nara", "coder"),
    ("sari", "qa"),
    ("aruna", "meeting"),
    ("piko", "hall"),
    ("luma", "coffee"),
];

/// Kantor dengan [`CAST`], tanpa ruang kerja.
pub(crate) fn cast() -> Office {
    let seed = RandomState::new().hash_one(0);
    Office::new(LAYOUT.clone(), &CAST.map(|(_, home)| home), seed).expect("ruangnya ada di denah bawaan")
}

/// Denah malam dengan [`CAST`] yang berjalan, tanpa pilihan. Untuk perkenalan sistem.
pub(crate) fn scene(office: &Office, motion: Motion, width: f32, pixel: f32) -> Div {
    let [plan_width, plan_height] = office.layout().size();
    let scale = width / plan_width;
    let unit = (GRID * scale / pixel).round().max(1.) * pixel;
    let mut order: Vec<_> =
        CAST.iter().enumerate().map(|(index, (look, _))| (look, office.view(index, motion))).collect();
    order.sort_by(|(_, a), (_, b)| a.at[1].total_cmp(&b.at[1]));
    let people = order.iter().map(|(look, view)| {
        div()
            .absolute()
            .left(px(view.at[0] * scale - sprites::WIDTH * unit / 2.))
            .top(px(view.at[1] * scale - sprites::FEET * unit))
            .child(sprite(Look::of(look), view.facing, view.step, unit))
    });
    let talking = order.iter().filter(|(_, view)| matches!(view.activity, Activity::To(_))).take(BALLOONS);
    let balloons = talking.map(|(_, view)| {
        let (Activity::At(room) | Activity::To(room)) = view.activity;
        let left = (view.at[0] * scale - BALLOON_WIDTH / 2.).clamp(0., (width - BALLOON_WIDTH).max(0.));
        let top = (view.at[1] * scale - sprites::FEET * unit - 22.).max(2.);
        div().absolute().left(px(left)).top(px(top)).w(px(BALLOON_WIDTH)).flex().justify_center().child(
            div()
                .px_2()
                .py(px(2.))
                .rounded(px(8.))
                .bg(theme::now().raised)
                .border_1()
                .border_color(theme::now().border)
                .text_size(px(11.))
                .line_height(px(14.))
                .whitespace_nowrap()
                .child(text::activity(view.activity, office.layout().room(room))),
        )
    });
    div()
        .relative()
        .w(px(width))
        .h(px(plan_height * scale))
        .rounded(px(theme::RADIUS_BUTTON))
        .overflow_hidden()
        .child(img(NIGHT.clone()).absolute().size_full())
        .children(people)
        .children(balloons)
}

/// Gambar denah tanpa bingkai luarnya, dengan sudut membulat. Ukurannya mengikuti `scale`, jadi rasionya tetap.
fn plan(image: Arc<Image>, [width, height]: [f32; 2], scale: f32) -> impl IntoElement {
    canvas(
        move |_, window, cx| image.use_render_image(window, cx),
        move |bounds, image, window, _| {
            let Some(image) = image else { return };
            let edge = px(FRAME_EDGE * scale);
            let whole =
                Bounds::new(bounds.origin - point(edge, edge), size(px(width * scale), px(height * scale)));
            let corners = Corners::all(px(theme::RADIUS_BUTTON));
            // Denah yang gagal digambar hanya meninggalkan latarnya. Agen dan daftarnya tetap bisa dipakai.
            _ = window.paint_image(bounds, whole, corners, image, 0, false);
        },
    )
    .absolute()
    .size_full()
}

/// Titik di denah menjadi titik di gambarnya, sesudah bingkainya dipotong.
fn on_plan([x, y]: [f32; 2], scale: f32) -> [f32; 2] {
    [(x - FRAME_EDGE) * scale, (y - FRAME_EDGE) * scale]
}

actions!(kantor, [NextAgent, PreviousAgent, FirstAgent, LastAgent]);

pub fn bind_keys(cx: &mut gpui::App) {
    let context = Some("Agen");
    cx.bind_keys([
        KeyBinding::new("down", NextAgent, context),
        KeyBinding::new("right", NextAgent, context),
        KeyBinding::new("up", PreviousAgent, context),
        KeyBinding::new("left", PreviousAgent, context),
        KeyBinding::new("home", FirstAgent, context),
        KeyBinding::new("end", LastAgent, context),
    ]);
}

/// Permintaan pengguna yang dikerjakan di luar panel ini.
#[derive(Debug, Clone)]
pub enum Asked {
    View(OfficeView),
    Task {
        project_id: String,
        task_id: String,
    },
    /// Memulai tugasnya, atau membuka pratinjau pengirimannya.
    Start {
        task_id: String,
    },
    NewTask {
        agent_id: String,
    },
    /// Ke halaman Agen.
    Agent {
        agent_id: String,
    },
}

/// Yang diminta dari pengguna ini untuk tiap agen, menurut ID agennya.
#[derive(Debug, Default, PartialEq)]
pub struct Calls {
    /// Permintaannya ada di antrean persetujuan, beserta keadaannya.
    pub waiting: HashMap<String, Notice>,
    /// Tugasnya bisa dimulai sekarang: ID tugasnya dan label tombolnya.
    pub ready: HashMap<String, (String, &'static str)>,
}

pub struct OfficePanel {
    agents: Vec<Agent>,
    board: Arc<Board>,
    preferences: OfficePreferences,
    os_reduces_motion: bool,
    office: Office,
    selected: usize,
    focus: Vec<FocusHandle>,
    is_paused: bool,
    /// Halaman kantor sedang tampil, dan jendelanya terlihat.
    is_shown: bool,
    is_visible: bool,
    calls: Calls,
    last_tick: Instant,
    ticker: Option<Task<()>>,
    _visibility: gpui::Subscription,
}

impl EventEmitter<Asked> for OfficePanel {}

impl OfficePanel {
    pub fn new(opened: &OpenedWorkspace, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let crew = &opened.office;
        let (office, agents) = staff(&crew.agents);
        let visibility = cx.observe_window_visibility(window, |panel, visibility, _, cx| {
            panel.change(cx, |panel| panel.is_visible = visibility.is_visible());
        });
        Self {
            focus: agents.iter().map(|_| cx.focus_handle()).collect(),
            agents,
            board: opened.board.clone(),
            preferences: crew.preferences,
            os_reduces_motion: false,
            office,
            selected: 0,
            is_paused: false,
            is_shown: false,
            is_visible: window.is_visible(),
            calls: Calls::default(),
            last_tick: cx.background_executor().now(),
            ticker: None,
            _visibility: visibility,
        }
    }

    /// Menyamakan panel dengan keadaan aplikasi.
    pub fn sync(
        &mut self,
        opened: &OpenedWorkspace,
        os_reduces_motion: bool,
        is_shown: bool,
        calls: Calls,
        cx: &mut Context<Self>,
    ) {
        let active = opened.office.agents.iter().filter(|agent| agent.is_active);
        if !active.eq(&self.agents) {
            self.replace_crew(&opened.office.agents, cx);
        }
        if self.calls != calls {
            self.calls = calls;
            cx.notify();
        }
        if self.board != opened.board {
            self.board = opened.board.clone();
            cx.notify();
        }
        let preferences = opened.office.preferences;
        if (self.preferences, self.os_reduces_motion, self.is_shown)
            != (preferences, os_reduces_motion, is_shown)
        {
            self.change(cx, |panel| {
                (panel.preferences, panel.os_reduces_motion, panel.is_shown) =
                    (preferences, os_reduces_motion, is_shown);
            });
        }
    }

    /// Yang hanya berganti nama, peran, atau karakter tetap di tempatnya. Selain itu semua kembali ke mejanya.
    fn replace_crew(&mut self, all: &[Agent], cx: &mut Context<Self>) {
        let chosen = self.agents.get(self.selected).map(|agent| agent.id.clone());
        let place = |agent: &Agent| (agent.id.clone(), agent.home_room.clone());
        let before: Vec<_> = self.agents.iter().map(place).collect();
        let (office, agents) = staff(all);
        self.change(cx, |panel| {
            if !agents.iter().map(place).eq(before) {
                panel.office = office;
            }
            panel.agents = agents;
        });
        self.focus.resize_with(self.agents.len(), || cx.focus_handle());
        self.selected = self.agents.iter().position(|agent| Some(&agent.id) == chosen.as_ref()).unwrap_or(0);
    }

    fn motion(&self) -> Motion {
        if self.preferences.reduce_motion || self.os_reduces_motion { Motion::Reduced } else { Motion::Full }
    }

    // Waktu

    /// Mengubah sesuatu yang memengaruhi jadwal, tanpa kehilangan waktu yang sudah berjalan.
    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self)) {
        if self.is_running() {
            self.catch_up(cx);
        }
        change(self);
        self.last_tick = cx.background_executor().now();
        self.ticker = self.is_running().then(|| {
            cx.spawn(async move |this, cx| {
                while let Ok(wait) = this.read_with(cx, |panel, _| panel.wait()) {
                    cx.background_executor().timer(wait).await;
                    let ticked = this.update(cx, |panel, cx| {
                        let (was_moving, before) = (panel.is_moving(), panel.activities());
                        panel.catch_up(cx);
                        if was_moving || panel.activities() != before {
                            cx.notify();
                        }
                    });
                    if ticked.is_err() {
                        return;
                    }
                }
            })
        });
        cx.notify();
    }

    fn is_running(&self) -> bool {
        self.is_shown && self.is_visible && !self.is_paused
    }

    /// Ada yang terlihat berjalan.
    fn is_moving(&self) -> bool {
        let is_animated = self.preferences.view == OfficeView::Map && self.motion() == Motion::Full;
        is_animated && self.office.is_anyone_walking()
    }

    /// Selama tidak ada yang terlihat berjalan, layarnya hanya berubah bersama nilai ini.
    fn activities(&self) -> Vec<Activity> {
        (0..self.agents.len()).map(|index| self.view_of(index).activity).collect()
    }

    /// Lama tidur sampai mungkin ada yang perlu digambar.
    fn wait(&self) -> Duration {
        if self.is_moving() { FRAME } else { self.office.next_change().max(FRAME) }
    }

    fn catch_up(&mut self, cx: &mut Context<Self>) {
        // Simulasi menghitung dalam milidetik. Sisanya dibawa ke langkah berikutnya.
        let elapsed = cx.background_executor().now() - self.last_tick;
        let elapsed = Duration::from_millis(elapsed.as_millis() as u64);
        self.last_tick += elapsed;
        self.office.advance(elapsed.min(LONGEST_STEP));
    }

    // Pilihan

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        self.focus[index].focus(window, cx);
        cx.notify();
    }

    /// Bergeser sejauh `step`, berhenti di ujung.
    fn step(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.agents.len().saturating_sub(1);
        self.select(self.selected.saturating_add_signed(step).min(last), window, cx);
    }

    fn view_of(&self, index: usize) -> AgentView {
        self.office.view(index, self.motion())
    }

    fn activity_of(&self, view: &AgentView) -> (String, &str) {
        let (Activity::At(room) | Activity::To(room)) = view.activity;
        let room = self.office.layout().room(room);
        (text::activity(view.activity, room), &room.name)
    }

    fn work_of(&self, index: usize) -> Option<&Assignment> {
        self.board.assignments.get(&self.agents[index].id)
    }

    /// Permintaannya di antrean persetujuan.
    fn wants(&self, index: usize) -> Option<&Notice> {
        self.calls.waiting.get(&self.agents[index].id)
    }

    /// Permintaan dan kerja nyata didahulukan dari kegiatan di denah.
    fn doing(&self, index: usize, view: &AgentView) -> (String, &str) {
        let (activity, room) = self.activity_of(view);
        let wants = self.wants(index).map(|notice| notice.text.clone());
        let work = || self.work_of(index).and_then(text::work).map(str::to_owned);
        (wants.or_else(work).unwrap_or(activity), room)
    }

    /// Yang dibacakan untuk satu agen. Sama di denah dan di daftar.
    fn label_of(&self, index: usize) -> String {
        let agent = &self.agents[index];
        let (activity, room) = self.doing(index, &self.view_of(index));
        format!("{}, {}, {room}, {activity}", agent.name, agent.role_name)
    }

    /// Satu agen yang bisa dipilih. Hanya yang terpilih yang disinggahi Tab, lalu panah berpindah ke yang lain.
    fn option(&self, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let sprite = self.agents[index].sprite.clone();
        div()
            .id(("agen", index))
            .debug_selector(move || format!("agen-{sprite}"))
            .track_focus(&self.focus[index].clone().tab_stop(index == self.selected))
            .role(Role::ListBoxOption)
            .aria_label(self.label_of(index))
            .aria_selected(index == self.selected)
            .aria_position_in_set(index + 1)
            .aria_size_of_set(self.agents.len())
            .cursor_pointer()
            .focus_visible(ring)
            .on_click(cx.listener(move |panel, _, window, cx| panel.select(index, window, cx)))
            .child(widgets::beacon(self.focus[index].clone()))
    }

    fn options(&self, label: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("agen-semua")
            .key_context("Agen")
            .role(Role::ListBox)
            .aria_label(label)
            .on_action(cx.listener(|panel, _: &NextAgent, window, cx| panel.step(1, window, cx)))
            .on_action(cx.listener(|panel, _: &PreviousAgent, window, cx| panel.step(-1, window, cx)))
            .on_action(cx.listener(|panel, _: &FirstAgent, window, cx| panel.step(isize::MIN, window, cx)))
            .on_action(cx.listener(|panel, _: &LastAgent, window, cx| panel.step(isize::MAX, window, cx)))
    }

    // Gambar

    fn map(&self, width: f32, pixel: f32, cx: &mut Context<Self>) -> AnyElement {
        let whole = self.office.layout().size();
        let [plan_width, plan_height] = whole.map(|side| side - 2. * FRAME_EDGE);
        let scale = width / plan_width;
        // Satu kotak kisi selalu genap piksel layar, supaya karakternya tidak buram.
        let unit = (GRID * scale / pixel).round().max(1.) * pixel;
        let mut order: Vec<(usize, AgentView)> =
            (0..self.agents.len()).map(|index| (index, self.view_of(index))).collect();
        // Yang lebih dekat ke bawah berdiri di depan.
        order.sort_by(|(_, a), (_, b)| a.at[1].total_cmp(&b.at[1]));

        let pins =
            order.iter().map(|(index, view)| self.pin(*index, view, scale, unit, cx)).collect::<Vec<_>>();
        // Yang butuh perhatian dan yang terpilih digambar terakhir, supaya namanya tidak tertutup nama lain.
        let (chosen, others): (Vec<_>, Vec<_>) = order.iter().partition(|(index, _)| *index == self.selected);
        let (calling, others): (Vec<_>, Vec<_>) =
            others.into_iter().partition(|(index, _)| self.wants(*index).is_some());
        let named = others.iter().chain(&calling).chain(&chosen);
        let area = [width, plan_height * scale];
        let tags: Vec<_> = named.map(|(index, view)| self.tag(*index, view, scale, unit, area)).collect();
        // Keterangan perjalanan hanya milik agen terpilih, yang juga memegang fokus. Selain itu hanya yang butuh
        // perhatian.
        let balloons = calling.iter().take(BALLOONS).chain(&chosen).map(|(index, view)| {
            let text = self.doing(*index, view).0;
            self.balloon(text, view, self.wants(*index).is_some(), scale, unit, width)
        });
        let balloons: Vec<_> = balloons.collect();
        self.options("Denah kantor", cx)
            .debug_selector(|| "denah".into())
            .relative()
            .w(px(width))
            .h(px(plan_height * scale))
            .rounded(px(theme::RADIUS_BUTTON))
            .overflow_hidden()
            .child(plan(backdrop(&theme::now()), whole, scale))
            .children(pins)
            .children(tags)
            .children(balloons)
            .into_any_element()
    }

    fn pin(
        &self,
        index: usize,
        view: &AgentView,
        scale: f32,
        unit: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let look = Look::of(&self.agents[index].sprite);
        let (width, height) = (sprites::WIDTH * unit, sprites::HEIGHT * unit);
        let [left, top] = on_plan(view.at, scale);
        let (hit_width, hit_height) = (width.max(TARGET), height.max(TARGET));
        self.option(index, cx)
            .absolute()
            .left(px(left - hit_width / 2.))
            .top(px(top + (sprites::HEIGHT - sprites::FEET) * unit - hit_height))
            .w(px(hit_width))
            .h(px(hit_height))
            .rounded(px(8.))
            .flex()
            .items_end()
            .justify_center()
            // Bayangan, supaya kakinya terlihat menapak di lantai yang terang maupun gelap.
            .child(
                div()
                    .absolute()
                    .bottom(px(unit))
                    .left(px((hit_width - 16. * unit) / 2.))
                    .w(px(16. * unit))
                    .h(px(4. * unit))
                    .rounded_full()
                    .bg(gpui::Rgba { r: 0., g: 0., b: 0.05, a: 0.32 }),
            )
            .when(index == self.selected, |pin| {
                pin.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left(px((hit_width - 20. * unit) / 2.))
                        .w(px(20. * unit))
                        .h(px(6. * unit))
                        .rounded_full()
                        .bg(gpui::Rgba { a: 0.35, ..theme::DARK.focus })
                        .border_2()
                        .border_color(theme::DARK.focus),
                )
            })
            .child(sprite(look, view.facing, view.step, unit))
    }

    /// Nama di bawah kaki. Yang terpilih berlatar warna utama, dan yang butuh perhatian bertanda segitiga. Selain itu
    /// titiknya menurut tugasnya yang sebenarnya.
    fn tag(&self, index: usize, view: &AgentView, scale: f32, unit: f32, [width, height]: [f32; 2]) -> Div {
        const LINE: f32 = 15.;
        let palette = theme::now();
        let [x, y] = on_plan(view.at, scale);
        let left = (x - TAG_WIDTH / 2.).clamp(0., (width - TAG_WIDTH).max(0.));
        // Di tepi bawah denah, namanya naik ke kakinya supaya tidak terpotong.
        let top = (y + (sprites::HEIGHT - sprites::FEET) * unit + 1.).min(height - LINE - 6.);
        let (is_selected, is_calling) = (index == self.selected, self.wants(index).is_some());
        let (background, color, border) = match (is_selected, is_calling) {
            (true, _) => (palette.primary, palette.primary_foreground, palette.primary),
            (false, true) => (theme::opaque(palette.caution), palette.foreground, palette.warning),
            (false, false) => (palette.raised, palette.foreground, palette.border),
        };
        let work = self.work_of(index).filter(|_| !is_calling);
        let work = work.map(|work| text::task_status(work.status).tone.color());
        let name = div().min_w_0().truncate().child(self.agents[index].name.clone());
        div().absolute().left(px(left)).top(px(top)).w(px(TAG_WIDTH)).flex().justify_center().child(
            div()
                .max_w_full()
                .px(px(6.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded_full()
                .bg(background)
                .border_1()
                .border_color(border)
                .text_color(color)
                .text_size(px(11.))
                .line_height(px(LINE))
                .children(work.map(|color| div().size(px(6.)).flex_none().rounded_full().bg(color)))
                .when(is_calling, |tag| {
                    let color = if is_selected { palette.primary_foreground } else { palette.warning };
                    tag.child(icon(Icon::Alert, 11., color))
                })
                .child(name),
        )
    }

    fn balloon(
        &self,
        activity: String,
        view: &AgentView,
        is_calling: bool,
        scale: f32,
        unit: f32,
        width: f32,
    ) -> Div {
        let palette = theme::now();
        let [x, y] = on_plan(view.at, scale);
        let left = (x - BALLOON_WIDTH / 2.).clamp(0., (width - BALLOON_WIDTH).max(0.));
        let top = (y - sprites::FEET * unit - 24.).max(2.);
        let (background, border) = if is_calling {
            (theme::opaque(palette.caution), palette.warning)
        } else {
            (palette.raised, palette.focus)
        };
        div().absolute().left(px(left)).top(px(top)).w(px(BALLOON_WIDTH)).flex().justify_center().child(
            div()
                .px_2()
                .py(px(2.))
                .rounded(px(8.))
                .bg(background)
                .border_1()
                .border_color(border)
                .text_color(palette.foreground)
                .text_size(px(12.))
                .line_height(px(16.))
                .whitespace_nowrap()
                .child(activity),
        )
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = theme::now();
        let line = |row: Stateful<Div>| row.w_full().px_3().flex().items_center().gap_3();
        let cell = |content: String| div().flex_1().min_w_0().truncate().child(content);
        // Isi tiap kolom sudah ada di nama aksesibel barisnya, jadi judul kolom hanya untuk mata.
        let columns = ["Agen", "Peran", "Ruang", "Aktivitas"].map(|name| cell(name.to_owned()));
        let columns = line(div().id("kolom"))
            .text_size(px(12.))
            .text_color(palette.muted_foreground)
            .child(div().w(px(sprites::WIDTH)).flex_none())
            .children(columns);
        let rows = (0..self.agents.len()).map(|index| {
            let agent = &self.agents[index];
            let (activity, room) = self.doing(index, &self.view_of(index));
            line(self.option(index, cx))
                .h(px(44.))
                .rounded(px(theme::RADIUS_BUTTON))
                .text_size(px(14.))
                .when(index == self.selected, |row| row.bg(palette.tint))
                .hover(|row| row.bg(palette.hovered))
                .child(sprite(Look::of(&agent.sprite), Facing::Down, None, 1.))
                .child(cell(agent.name.clone()).font_weight(gpui::FontWeight::MEDIUM))
                .child(cell(agent.role_name.clone()))
                .child(cell(room.to_owned()))
                .child(
                    cell(activity).when(self.wants(index).is_some(), |cell| cell.text_color(palette.warning)),
                )
        });
        let rows: Vec<_> = rows.collect();
        let rows = self
            .options("Daftar agen", cx)
            .debug_selector(|| "daftar".into())
            .w_full()
            .flex()
            .flex_col()
            .gap_1()
            .children(rows);
        div().w_full().flex().flex_col().gap_1().child(columns).child(rows).into_any_element()
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let view = self.preferences.view;
        let show = |id: &'static str, label: &'static str, icon, wanted, cx: &mut Context<Self>| {
            let look = if view == wanted { Button::Primary } else { Button::Plain };
            icon_button(
                id,
                icon,
                label,
                look,
                true,
                cx.listener(move |_, _, _, cx| cx.emit(Asked::View(wanted))),
            )
            .h(px(34.))
            .px(px(14.))
            .rounded(px(11.))
            .role(Role::RadioButton)
            .aria_toggled((view == wanted).into())
        };
        let (label, icon) =
            if self.is_paused { ("Lanjutkan animasi", Icon::Play) } else { ("Jeda animasi", Icon::Pause) };
        let title = if view == OfficeView::Map { "Denah kantor" } else { "Daftar agen" };
        let motion = if self.is_paused { "animasi dijeda" } else { "animasi 0 token" };
        let count = format!("{} agen · {motion}", self.agents.len());
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w(px(170.))
                    .child(widgets::heading("kantor-judul", title).text_size(px(20.)))
                    .child(muted("kantor-jumlah", count).text_size(px(13.)).line_height(px(18.))),
            )
            .child(
                widgets::bar()
                    .id("tampilan")
                    .role(Role::RadioGroup)
                    .aria_label("Tampilan kantor")
                    .flex_none()
                    .rounded(px(theme::RADIUS_INSET))
                    .p(px(2.))
                    .flex()
                    .gap(px(2.))
                    .child(show("tampil-denah", "Denah", Icon::Map, OfficeView::Map, cx))
                    .child(show("tampil-daftar", "Daftar", Icon::List, OfficeView::List, cx)),
            )
            .child(
                icon_button(
                    "jeda",
                    icon,
                    label,
                    Button::Secondary,
                    true,
                    cx.listener(|panel, _, _, cx| {
                        panel.change(cx, |panel| panel.is_paused = !panel.is_paused);
                    }),
                )
                .px(px(14.)),
            )
    }

    /// Agen yang terpilih: siapa, perannya, keadaannya, dan tugasnya. Tingkat dan XP ada di profilnya.
    fn inspector(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let agent = self.agents.get(self.selected)?;
        let palette = theme::now();
        let (activity, room) = self.activity_of(&self.view_of(self.selected));
        let wants = self.wants(self.selected);
        let work = self.work_of(self.selected);
        let status = wants.cloned().unwrap_or_else(|| {
            work.map_or_else(
                || Notice::new(Tone::Info, "Belum ada tugas"),
                |work| text::task_status(work.status),
            )
        });
        let task = work.map_or_else(|| format!("{activity} · {room}"), |work| work.title.clone());
        let start = self.calls.ready.get(&agent.id).map(|(task_id, label)| {
            let asked = Asked::Start { task_id: task_id.clone() };
            let ask = cx.listener(move |_, _, _, cx| cx.emit(asked.clone()));
            button("jalankan-agen", *label, Button::Primary, true, ask).h(px(36.)).px(px(13.))
        });
        // Permintaan yang ada di antrean ditinjau dari sana. Tombol keduanya tidak diulang di sini.
        let action = match work {
            _ if wants.is_some() => None,
            Some(work) => {
                let asked =
                    Asked::Task { project_id: work.project_id.clone(), task_id: work.task_id.clone() };
                Some(("buka-tugas", "Buka tugas", asked))
            }
            None => Some(("beri-tugas", "Beri tugas", Asked::NewTask { agent_id: agent.id.clone() })),
        };
        let managed = Asked::Agent { agent_id: agent.id.clone() };
        let buttons = action.into_iter().chain([("kelola-agen", "Lihat agen", managed)]);
        let buttons = buttons.map(|(id, label, asked)| {
            let ask = cx.listener(move |_, _, _, cx| cx.emit(asked.clone()));
            button(id, label, Button::Secondary, true, ask).h(px(36.)).px(px(13.)).text_color(palette.focus)
        });
        let buttons: Vec<_> = start.into_iter().chain(buttons).collect();
        let who = div()
            .flex_none()
            .max_w(px(210.))
            .child(widgets::heading("agen-nama", agent.name.clone()).text_size(px(16.)).truncate())
            .child(
                muted("agen-peran", format!("{} · Agen AI", agent.role_name))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .truncate(),
            );
        let work = div()
            .flex_1()
            .min_w(px(120.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(3.))
            .child(pill("agen-status", &status))
            .child(
                widgets::line("agen-tugas", task)
                    .w_full()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .line_clamp(2)
                    .text_ellipsis(),
            );
        Some(
            div()
                .id("inspektur")
                .debug_selector(|| "inspektur".into())
                .role(Role::Group)
                .aria_label(format!("Agen terpilih: {}", agent.name))
                .w_full()
                .px_3()
                .py_3()
                .rounded(px(theme::RADIUS_INSET))
                .bg(palette.muted)
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(sprite(Look::of(&agent.sprite), Facing::Down, None, 1.25))
                .child(who)
                .child(div().w(px(1.)).h(px(40.)).flex_none().bg(palette.border))
                .child(work)
                .child(div().flex_none().flex().gap_2().children(buttons)),
        )
    }

    /// Kantor dalam kotak selebar `width` dan, bila mungkin, setinggi `height`.
    fn draw(&self, width: f32, height: f32, pixel: f32, cx: &mut Context<Self>) -> Div {
        const PADDING: f32 = 16.;
        /// Bilah alat dan agen terpilih, bersama jaraknya.
        const CONTROLS: f32 = 160.;
        let [plan_width, plan_height] = self.office.layout().size().map(|side| side - 2. * FRAME_EDGE);
        let widest = width - 2. * (PADDING + 1.);
        let tallest = (height - CONTROLS - 2. * PADDING) * plan_width / plan_height;
        let map_width = widest.min(tallest).max(480_f32.min(widest)).floor();
        let content = if self.agents.is_empty() {
            muted("tanpa-agen", "Belum ada agen yang aktif. Tambah atau aktifkan agen di halaman Agen.")
                .into_any_element()
        } else if self.preferences.view == OfficeView::Map {
            div().w_full().flex().justify_center().child(self.map(map_width, pixel, cx)).into_any_element()
        } else {
            self.list(cx)
        };
        panel()
            .debug_selector(|| "kantor".into())
            .p(px(PADDING))
            .w(px(width))
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.toolbar(cx))
            .child(content)
            .children(self.inspector(cx))
    }
}

impl Render for OfficePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let area = window.viewport_size();
        let width = content_width(area.width.into());
        let width = split(width).map_or(width, |(main, _)| main);
        let height = f32::from(area.height) - HEADER - 2. * MARGIN - TITLE;
        self.draw(width, height, 1. / window.scale_factor(), cx)
    }
}

pub(crate) fn content_width(window: f32) -> f32 {
    window - rail(window) - 2. * MARGIN
}

/// Lebar area agen dan panel di sampingnya, kira-kira dua banding satu. `None` bila keduanya harus bertumpuk.
pub(crate) fn split(content: f32) -> Option<(f32, f32)> {
    let side = ((content - GAP) / 3.).floor().max(SIDE);
    (content >= SIDE_BY_SIDE).then_some((content - GAP - side, side))
}

/// Ruang tiap agen. Yang ruangnya penuh atau tidak ada di denah ini duduk di ruang lain yang masih kosong.
fn seats<'a>(layout: &'a Layout, agents: &[Agent]) -> Vec<&'a str> {
    let mut taken: HashMap<&str, usize> = HashMap::new();
    let seat = |agent: &Agent| {
        let named = |id: &str| layout.rooms().find(|room| room.id == id);
        let rooms = named(&agent.home_room).into_iter().chain(named("hall")).chain(layout.rooms());
        let mut rooms = rooms.map(|room| (room.id.as_str(), room.spots.len()));
        let (room, _) = rooms.find(|(id, spots)| taken.get(id).copied().unwrap_or_default() < *spots)?;
        *taken.entry(room).or_default() += 1;
        Some(room)
    };
    agents.iter().map_while(seat).collect()
}

/// Agen yang duduk di kantor, dan simulasinya.
fn staff(all: &[Agent]) -> (Office, Vec<Agent>) {
    let mut agents: Vec<Agent> = all.iter().filter(|agent| agent.is_active).cloned().collect();
    let homes = seats(&LAYOUT, &agents);
    let office = Office::new(LAYOUT.clone(), &homes, RandomState::new().hash_one(0));
    agents.truncate(homes.len());
    (office.expect("tiap agen mendapat kursi yang kosong"), agents)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ukuran di header VP8, sesudah 26 byte pembungkusnya.
    fn size(image: &Image) -> [f32; 2] {
        let side = |at: usize| f32::from(u16::from_le_bytes([image.bytes[at], image.bytes[at + 1]]) & 0x3fff);
        [side(26), side(28)]
    }

    #[test]
    fn everyone_still_stands_inside_the_trimmed_plan() {
        let office = cast();
        let [width, height] = office.layout().size();
        for index in 0..CAST.len() {
            let [x, y] = on_plan(office.view(index, Motion::Full).at, 1.);
            assert!(x > 0. && x < width - 2. * FRAME_EDGE, "{x}");
            assert!(y > 0. && y < height - 2. * FRAME_EDGE, "{y}");
        }
    }

    #[test]
    fn the_floor_plan_is_lit_for_the_theme_and_fits_its_paths() {
        let (day, night) = (backdrop(&theme::LIGHT), backdrop(&theme::DARK));
        assert_ne!(day.id, night.id);
        for plan in [day, night] {
            assert_eq!(size(&plan), LAYOUT.size(), "koordinat di studio.json memakai piksel gambarnya");
            assert!(plan.bytes.len() <= 350 * 1024, "{} byte", plan.bytes.len());
        }
    }
}
