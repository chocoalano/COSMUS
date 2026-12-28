//! Satu jendela uji, dari sudut pengguna.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use cosmus_desktop::{Screen, Shell};
use gpui::{
    AppContext, Bounds, Context, Entity, IntoElement, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, Pixels, Render, ScrollDelta, ScrollEvent, TestAppContext, VisualContext,
    VisualTestContext, point, px,
};
use url::Url;

use super::{Backstage, sso::Answers, until};

/// Isi jendela, sambil mencatat kapan jendelanya digambar.
pub struct Meter {
    pub shell: Entity<Shell>,
    pub drawn: Rc<RefCell<Vec<Instant>>>,
}

impl Render for Meter {
    fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
        self.drawn.borrow_mut().push(Instant::now());
        self.shell.clone()
    }
}

pub struct Window<'a> {
    pub back: Backstage,
    pub shell: Entity<Shell>,
    pub drawn: Rc<RefCell<Vec<Instant>>>,
    pub cx: &'a mut VisualTestContext,
}

impl<'a> Window<'a> {
    pub fn open(back: Backstage, cx: &'a mut TestAppContext) -> Self {
        cx.executor().allow_parking();
        cx.update(cosmus_desktop::bind_keys);
        let services = back.services();
        let drawn = Rc::default();
        let (meter, cx) = cx.add_window_view(|window, cx| {
            let shell = cx.new(|cx| Shell::new(services, window, cx));
            Meter { shell, drawn: Rc::clone(&drawn) }
        });
        let shell = meter.read_with(cx, |meter, _| meter.shell.clone());
        cx.simulate_accessibility_activation();
        Self { back, shell, drawn, cx }
    }

    /// Aplikasi ditutup lalu dibuka lagi di perangkat yang sama. Yang tersisa hanya yang ada di disk dan vault.
    pub fn reopen(&mut self) {
        self.back.restart();
        let services = self.back.services();
        self.shell = self.cx.update(|window, cx| {
            let shell = cx.new(|cx| Shell::new(services, window, cx));
            let meter = window.root::<Meter>().flatten().expect("akar jendela uji");
            meter.update(cx, |meter, cx| {
                meter.shell = shell.clone();
                cx.notify();
            });
            shell
        });
    }

    pub fn signed_in(cx: &'a mut TestAppContext) -> Self {
        let mut window = Self::open(Backstage::new(), cx);
        window.sign_in(|_| {});
        window
    }

    pub fn sign_in(&mut self, change: impl FnOnce(&mut Answers)) {
        self.click("masuk");
        self.finish_login(change);
        self.wait(Screen::Home);
    }

    pub fn finish_login(&mut self, change: impl FnOnce(&mut Answers)) -> Url {
        self.wait(Screen::Browser);
        let url = self.cx.opened_url().expect("browser dibuka");
        self.back.finish_in_browser(&url, change);
        url.parse().unwrap()
    }

    pub fn screen(&mut self) -> Screen {
        self.cx.run_until_parked();
        self.shell.read_with(self.cx, |shell, _| shell.screen())
    }

    /// Panel melayangnya, bila sedang terbuka.
    pub fn panel(&mut self) -> Option<VisualTestContext> {
        self.cx.run_until_parked();
        let home = self.cx.window_handle();
        let other = self.cx.windows().into_iter().find(|window| *window != home)?;
        Some(VisualTestContext::from_window(other, self.cx))
    }

    /// Yang tampil di panelnya. Kosong bila panelnya tidak ada.
    pub fn panel_seen(&mut self) -> String {
        let Some(mut panel) = self.panel() else { return String::new() };
        panel.simulate_accessibility_activation();
        panel.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.debug_a11y_tree_json().expect("pohon aksesibilitas")
        })
    }

    pub fn wait_in_panel(&mut self, text: &str) {
        until(&format!("panel menampilkan {text}"), || self.panel_seen().contains(text));
    }

    pub fn click_in_panel(&mut self, id: &'static str) {
        let mut panel = self.panel().expect("panelnya terbuka");
        let place = panel.debug_bounds(id).expect("tombol di panel").center();
        panel.simulate_click(place, Modifiers::default());
        self.settle();
    }

    #[track_caller]
    pub fn wait(&mut self, screen: Screen) {
        until(&format!("layar {screen:?}"), || {
            let now = self.screen();
            if now != screen && std::env::var_os("LIHAT").is_some() {
                eprintln!("{now:?} {:?}", self.back.app.status());
            }
            now == screen
        });
        self.settle();
    }

    /// Menunggu tombol hidup lagi.
    pub fn settle(&mut self) {
        until("pekerjaan selesai", || {
            self.cx.run_until_parked();
            self.shell.read_with(self.cx, |shell, _| !shell.is_busy())
        });
    }

    /// Semua yang tampil, seperti yang diterima pembaca layar.
    pub fn seen(&mut self) -> String {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.debug_a11y_tree_json().expect("pohon aksesibilitas")
        })
    }

    #[track_caller]
    pub fn wait_for(&mut self, text: &str) {
        let mut seen = String::new();
        let started = std::time::Instant::now();
        while !seen.contains(text) {
            assert!(started.elapsed() < super::PATIENCE, "tidak tampil: {text}\n{}", labels(&seen));
            std::thread::sleep(Duration::from_millis(5));
            seen = self.seen();
        }
    }

    pub fn assert_hidden(&mut self, text: &str) {
        self.settle();
        let seen = self.seen();
        assert!(!seen.contains(text), "tampil: {text}\n{}", labels(&seen));
    }

    /// Nama dan tempat tombol atau kolom yang difokus.
    pub fn focused(&mut self) -> Option<(String, Bounds<Pixels>)> {
        let tree: serde_json::Value = serde_json::from_str(&self.seen()).unwrap();
        let node = &tree["nodes"][tree["gpui_focus"].as_str()?];
        let id = node["element_id"].as_str()?.strip_prefix("Name(\"")?.strip_suffix("\")")?.to_owned();
        let bounds = self.cx.debug_bounds(id.leak())?;
        Some((node["aria"]["label"].as_str()?.to_owned(), bounds))
    }

    pub fn has(&mut self, id: &'static str) -> bool {
        self.cx.run_until_parked();
        self.cx.debug_bounds(id).is_some()
    }

    #[track_caller]
    pub fn click(&mut self, id: &'static str) {
        self.settle();
        until(&format!("tombol {id}"), || {
            self.cx.run_until_parked();
            self.cx.debug_bounds(id).is_some()
        });
        let place = self.scroll_to(id).center();
        self.cx.simulate_click(place, Modifiers::default());
    }

    /// Dua klik di titik yang sama, seperti yang dikirim OS untuk klik ganda. Layarnya sempat berubah di antaranya.
    pub fn double_click(&mut self, id: &'static str) {
        self.settle();
        let position = self.scroll_to(id).center();
        for click_count in [1, 2] {
            let (button, modifiers) = (MouseButton::Left, Modifiers::default());
            self.cx.simulate_event(MouseDownEvent {
                position,
                button,
                modifiers,
                click_count,
                first_mouse: false,
            });
            self.cx.simulate_event(MouseUpEvent { position, button, modifiers, click_count });
            self.settle();
        }
    }

    /// Menggulir halaman dengan roda sampai `id` terlihat, seperti yang dilakukan pengguna.
    fn scroll_to(&mut self, id: &'static str) -> Bounds<Pixels> {
        let size = self.cx.update(|window, _| window.viewport_size());
        let mut before = None;
        for _ in 0..40 {
            let bounds = self.cx.debug_bounds(id).unwrap();
            // Yang berada di balik header atau pesan di atas halaman sama dengan tidak terlihat. Header, pesan, dan
            // rail sendiri tidak ikut bergulir.
            let top = self.cx.debug_bounds("halaman").map_or(px(0.), |page| page.top());
            let is_above = bounds.left() > px(80.) && bounds.top() < top;
            let is_fixed = is_above && before.replace(bounds) == Some(bounds);
            if is_fixed || (!is_above && bounds.bottom() <= size.height) {
                return bounds;
            }
            self.cx.simulate_event(ScrollEvent {
                position: point(size.width - px(8.), size.height / 2.),
                delta: ScrollDelta::Pixels(point(px(0.), px(if is_above { 200. } else { -200. }))),
                ..ScrollEvent::default()
            });
        }
        panic!("{id} tidak bisa dilihat dengan menggulir");
    }

    pub fn fill(&mut self, id: &'static str, text: &str) {
        self.click(id);
        self.cx.simulate_input(text);
    }

    /// Tombol ditekan lalu dilepas. Klik lewat papan ketik terjadi saat dilepas.
    pub fn press(&mut self, key: &str) {
        self.cx.simulate_keystrokes(key);
        self.cx
            .simulate_event(KeyUpEvent { keystroke: Keystroke { key: key.into(), ..Keystroke::default() } });
    }

    /// Membuka isian model cloud. Di platform tanpa runtime model, isiannya langsung tampil tanpa pilihan cara.
    #[track_caller]
    pub fn choose_cloud(&mut self) {
        if super::lokal::has_runtime() {
            self.click("cara-cloud");
        } else {
            self.wait_for("Runtime model belum tersedia untuk platform ini");
            assert!(!self.has("cara-cloud"), "satu-satunya cara tidak perlu dipilih");
        }
    }

    /// Menutup ruang kerja lewat menunya di halaman Kantor.
    pub fn leave(&mut self) {
        self.click("menu-ruang");
        self.click("tutup");
    }

    pub fn create(&mut self, title: &str) {
        self.fill("nama-ruang", title);
        self.click("buat");
        self.wait(Screen::Workspace);
    }
}

fn labels(seen: &str) -> String {
    let lines = seen.lines().filter(|line| line.contains("label") || line.contains("value"));
    lines.collect::<Vec<_>>().join("\n")
}
