//! Kantor di jendela sungguhan selama kira-kira satu menit: `cargo run -p cosmus-desktop --example peraga -- <folder>`.
//! Dengan `perkenalan` di belakangnya, yang diputar adalah perkenalan sistem sampai layar masuk.
//!
//! Memakai ESAS palsu, vault di memori, dan folder data sementara. Tiap babak menyimpan satu gambar dan mencetak jumlah
//! gambar per detik serta jaraknya. Waktu CPU dan memori proses ini diukur dari luar memakai nomor proses yang dicetak.

#[path = "../tests/common/mod.rs"]
mod common;

use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::atomic::Ordering::SeqCst,
    time::{Duration, Instant},
};

use common::{Backstage, window::Meter};
use cosmus_app_core::{DeviceSettings, OfficeView, Theme, new_id};
use cosmus_desktop::Shell;
use gpui::{AnyWindowHandle, App, AppContext, AsyncApp, Keystroke, WindowHandle};

struct Show {
    window: WindowHandle<Meter>,
    drawn: Rc<RefCell<Vec<Instant>>>,
    folder: PathBuf,
}

impl Show {
    async fn act(&self, name: &str, seconds: u64, cx: &mut AsyncApp) {
        // Perubahan yang membuka babak ini tidak ikut dihitung.
        cx.background_executor().timer(Duration::from_secs(1)).await;
        self.drawn.borrow_mut().clear();
        println!("mulai {name}");
        cx.background_executor().timer(Duration::from_secs(seconds)).await;
        println!("selesai {name} {}", describe(&self.drawn.borrow(), seconds));
        let image = self.window.update(cx, |_, window, _| window.render_to_image()).unwrap().unwrap();
        image.save(self.folder.join(format!("{name}.png"))).unwrap();
    }

    fn press(&self, key: &'static str, cx: &mut AsyncApp) {
        let key = Keystroke::parse(key).unwrap();
        // Lewat handle tanpa tipe, karena menekan tombol menggambar ulang isi jendelanya.
        let window = AnyWindowHandle::from(self.window);
        window.update(cx, |_, window, cx| window.dispatch_keystroke(key, cx)).unwrap();
    }

    async fn introduce(&self, cx: &mut AsyncApp) {
        self.act("pembuka", 8, cx).await;
        for chapter in ["babak-1", "babak-2", "babak-3"] {
            self.press("right", cx);
            self.act(chapter, 8, cx).await;
        }
        self.press("escape", cx);
        self.act("masuk", 5, cx).await;
    }
}

fn describe(drawn: &[Instant], seconds: u64) -> String {
    let mut gaps: Vec<_> = drawn.windows(2).map(|pair| (pair[1] - pair[0]).as_millis()).collect();
    // Jeda panjang berarti kantornya memang tidur, bukan gambar yang terlambat.
    gaps.retain(|gap| *gap < 200);
    gaps.sort_unstable();
    let at = |percent: usize| gaps.get(gaps.len() * percent / 100).copied().unwrap_or_default();
    format!(
        "gambar={} per_detik={:.1} jarak_p50={}ms p95={}ms p99={}ms",
        drawn.len(),
        drawn.len() as f64 / seconds as f64,
        at(50),
        at(95),
        at(99)
    )
}

fn main() {
    let folder = PathBuf::from(std::env::args().nth(1).expect("folder tujuan"));
    std::fs::create_dir_all(&folder).unwrap();
    println!("proses {}", std::process::id());
    let is_intro = std::env::args().nth(2).is_some_and(|act| act == "perkenalan");
    let back = Rc::new(if is_intro { Backstage::first_time() } else { Backstage::new() });
    back.os.is_glass.store(cosmus_platform_bridge::allows_transparency(), SeqCst);
    if !is_intro {
        back.sign_in(|_| {});
        let id = back.app.create_workspace("t-1", "Rencana kuartal pertama", &new_id()).unwrap();
        back.app.open_workspace(&id).unwrap();
    }

    gpui_platform::application().run(move |cx: &mut App| {
        cosmus_desktop::bind_keys(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let drawn = Rc::new(RefCell::new(Vec::new()));
        let services = back.services();
        let opening = cx.open_window(cosmus_desktop::window_options(cx), {
            let drawn = drawn.clone();
            move |window, cx| {
                let shell = cx.new(|cx| Shell::new(services, window, cx));
                cx.new(|_| Meter { shell, drawn })
            }
        });
        cx.activate(true);
        cx.spawn(async move |cx| {
            let show = Show { window: opening.await.unwrap(), drawn, folder };
            if is_intro {
                show.introduce(cx).await;
                cx.update(|cx| cx.quit());
                return;
            }
            let theme = |theme| {
                let settings = DeviceSettings { theme, ..DeviceSettings::default() };
                back.app.change_device_settings(&settings).unwrap();
            };
            theme(Theme::Light);
            show.act("denah-terang", 25, cx).await;
            theme(Theme::Dark);
            show.act("denah-gelap", 5, cx).await;
            back.app.show_office_as(OfficeView::List, false).unwrap();
            show.act("daftar", 8, cx).await;
            back.app.show_office_as(OfficeView::Map, true).unwrap();
            show.act("kurangi-gerakan", 8, cx).await;
            back.app.show_office_as(OfficeView::Map, false).unwrap();
            show.window.update(cx, |_, window, _| window.minimize_window()).unwrap();
            show.act("diperkecil", 10, cx).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
