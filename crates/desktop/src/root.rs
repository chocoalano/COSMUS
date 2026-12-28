//! Menyalakan aplikasi: satu proses, satu jendela, lalu membuka penyimpanan tanpa menahan jendelanya.

use std::{process::ExitCode, sync::Arc, time::Duration};

use cosmus_app_core::{AppService, InstanceLock, Part, Settings, Theme};
use cosmus_platform_bridge::StopSwitch;
use gpui::{
    App, Bounds, Context, Entity, Focusable, Menu, MenuItem, Render, TitlebarOptions, Window, WindowBounds,
    WindowOptions, point, prelude::*, px, size,
};
use tokio::{
    runtime::{Builder, Handle, Runtime},
    sync::mpsc,
};

use crate::{
    feed::Native,
    recovery::{self, Choice, Failure, Rescue},
    screens::Quit,
    shell::{About, FarStop, Services, Shell},
    text, theme,
};

/// Pengenal aplikasi untuk OS yang tidak membacanya dari paketnya.
const IDENTITY: &str = "id.cosmus.desktop";
const CALL_EVERY: Duration = Duration::from_secs(1);

/// Yang dibutuhkan setelah jendela terbuka.
struct Start {
    settings: Settings,
    instance: InstanceLock,
    runtime: Runtime,
}

enum Stage {
    Opening,
    Failed(Entity<Rescue>),
    Ready(Entity<Shell>),
}

struct Root {
    stage: Stage,
    storage: Option<Storage>,
}

/// Yang diperlukan untuk membuka penyimpanan, juga untuk mengulanginya. Runtime-nya hidup selama jendela hidup.
struct Storage {
    settings: Arc<Settings>,
    runtime: Runtime,
}

/// Menjalankan COSMUS sampai jendelanya ditutup.
pub fn run() -> ExitCode {
    // Proses penjaga runtime memakai binary yang sama, dan tidak pernah sampai ke konfigurasi, data, atau jendela.
    let manifest = cosmus_local_runtime::manifest::Manifest::embedded();
    if let Some(code) = cosmus_local_runtime::guard::run_if_asked(manifest, cosmus_platform_bridge::memory_of)
    {
        return ExitCode::from(code);
    }

    // Pesan kesalahan program bisa memuat isi pekerjaan, jadi build rilis hanya menyebut tempatnya di kode.
    #[cfg(not(debug_assertions))]
    std::panic::set_hook(Box::new(|panic| {
        if let Some(place) = panic.location() {
            eprintln!("COSMUS: kesalahan program di {place}");
        }
    }));

    #[cfg(feature = "baseline")]
    let started = std::time::Instant::now();

    let start = match prepare(cosmus_platform_bridge::is_elevated()) {
        Ok(Some(start)) => Ok(start),
        // Jendela yang sudah ada diminta tampil. Proses ini tidak menyentuh data.
        Ok(None) => return ExitCode::SUCCESS,
        Err(message) => Err(message),
    };
    gpui_platform::application().run(move |cx: &mut App| {
        crate::bind_keys(cx);
        cx.set_app_identity(IDENTITY, "COSMUS");
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus([Menu::new("COSMUS").items([MenuItem::action("Tutup COSMUS", Quit)])]);
        // Panel melayang yang ditutup tidak menutup aplikasinya.
        cx.on_window_closed(|cx, _| {
            if !cx.windows().iter().any(|window| window.downcast::<Root>().is_some()) {
                cx.quit();
            }
        })
        .detach();
        let opening = cx.open_window(window_options(cx), move |window, cx| {
            #[cfg(feature = "baseline")]
            window
                .on_next_frame(move |_, _| eprintln!("frame pertama: {} ms", started.elapsed().as_millis()));
            cx.new(|cx| Root::new(start, window, cx))
        });
        cx.spawn(async move |_| {
            if let Err(error) = opening.await {
                eprintln!("COSMUS tidak bisa membuka jendela: {error}");
                std::process::exit(1);
            }
        })
        .detach();
        cx.activate(true);
    });
    ExitCode::SUCCESS
}

/// Jendela COSMUS. Contoh yang mengukur jendela sungguhan memakai opsi yang sama.
pub fn window_options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(720.), px(560.))),
        // Di macOS header COSMUS menjadi bilah judulnya. OS lain memakai bilah judulnya sendiri.
        titlebar: Some(TitlebarOptions {
            title: Some("COSMUS".into()),
            appears_transparent: cfg!(target_os = "macos"),
            traffic_light_position: Some(point(px(26.), px(29.))),
        }),
        app_owns_titlebar_drag: true,
        ..Default::default()
    }
}

/// Ikon Dock dan item bilah menu, atau tombol di bilah tugas, tetap menunjukkan bahwa COSMUS menyala.
fn put_away(window: &mut Window, cx: &mut App) {
    if cfg!(target_os = "macos") { cx.hide() } else { window.minimize_window() }
}

/// `None` bila COSMUS sudah berjalan di profil OS ini.
fn prepare(is_elevated: bool) -> Result<Option<Start>, String> {
    if is_elevated {
        return Err(text::ELEVATED.into());
    }
    cosmus_platform_bridge::forbid_core_dumps()
        .map_err(|_| "Sistem menolak melindungi memori COSMUS. Buka lagi aplikasinya.")?;
    let settings = Settings::load().map_err(|error| text::settings_error(&error))?;
    let instance =
        InstanceLock::acquire(&settings.data_dir).map_err(|error| text::store_error(&error).to_owned())?;
    let Some(instance) = instance else {
        InstanceLock::call(&settings.data_dir).map_err(|error| text::store_error(&error).to_owned())?;
        return Ok(None);
    };
    let runtime =
        Builder::new_multi_thread().worker_threads(2).thread_name("cosmus").enable_all().build().map_err(
            |_| "Sistem menolak menjalankan pekerjaan latar. Tutup beberapa aplikasi, lalu coba lagi.",
        )?;
    Ok(Some(Start { settings, instance, runtime }))
}

impl Root {
    fn new(start: Result<Start, String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Start { settings, instance, runtime } = match start {
            Ok(start) => start,
            Err(message) => {
                let rescue = cx.new(|cx| Rescue::new(Failure::fatal(message), cx));
                return Self { stage: Stage::Failed(rescue), storage: None };
            }
        };
        cx.spawn_in(window, async move |_, cx| {
            loop {
                cx.background_executor().timer(CALL_EVERY).await;
                if instance.was_called()
                    && cx
                        .update(|window, cx| {
                            cx.activate(true);
                            window.activate_window();
                        })
                        .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let storage = Some(Storage { settings: Arc::new(settings), runtime });
        let mut root = Self { stage: Stage::Opening, storage };
        root.open(Choice::Again, window, cx);
        root
    }

    /// Membuka penyimpanan. Yang gagal bisa dicoba lagi dari jendela yang sama.
    fn open(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Storage { settings, runtime }) = &self.storage else { return };
        self.stage = Stage::Opening;
        cx.notify();
        let (handle, settings) = (runtime.handle().clone(), settings.clone());
        let about = About {
            server: settings.issuer.as_str().to_owned(),
            version: env!("CARGO_PKG_VERSION"),
            is_development: settings.is_development,
        };
        // Vault OS bisa menampilkan dialog izin, jadi penyimpanan dibuka di luar thread jendela.
        let opening = handle.spawn_blocking(move || match choice {
            Choice::Again => AppService::start(&settings),
            Choice::StartOver => AppService::start_over(&settings),
        });
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            let _ = this.update_in(cx, |root, window, cx| {
                let failure = match opened {
                    Ok(Ok(app)) => {
                        root.stage = Self::ready(Arc::new(app), handle, about, window, cx);
                        cx.notify();
                        return;
                    }
                    Ok(Err(error)) => Failure::of(&error),
                    Err(_) => Failure {
                        text: "COSMUS berhenti saat membuka penyimpanan.".into(),
                        can_retry: true,
                        can_start_over: false,
                    },
                };
                let rescue = cx.new(|cx| Rescue::new(failure, cx));
                cx.subscribe_in(&rescue, window, |root, _, choice, window, cx| {
                    root.open(*choice, window, cx);
                })
                .detach();
                rescue.focus_handle(cx).focus(window, cx);
                root.stage = Stage::Failed(rescue);
                cx.notify();
            });
        })
        .detach();
    }

    fn ready(
        app: Arc<AppService>,
        runtime: Handle,
        about: About,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stage {
        let stopping = app.clone();
        // Penghentian yang belum bisa ditulis pun sudah berlaku.
        let is_offered = app.offers(Part::Apps);
        let install = || StopSwitch::install(move || drop(stopping.stop_automation()));
        let (call, mut called) = mpsc::unbounded_channel();
        let switch = is_offered.then(install).flatten().map(|switch| {
            let has_voice = app.offers(Part::Voice);
            if has_voice { switch.offering_talk(move || _ = call.send(())) } else { switch }
        });
        let far_stop = match &switch {
            Some(switch) if switch.has_shortcut() => FarStop::MenuAndShortcut,
            Some(_) => FarStop::MenuOnly,
            None => FarStop::Missing,
        };
        let hears_from_afar = switch.as_ref().is_some_and(StopSwitch::has_talk_shortcut);
        let system = Arc::new(Native);
        let services = Services { app, system, runtime, about, far_stop, hears_from_afar, put_away };
        let shell = cx.new(|cx| Shell::new(services, window, cx));
        let talking = shell.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            while called.recv().await.is_some() {
                let talk = |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
                    shell.converse_from_afar(window, cx);
                };
                if talking.update_in(cx, talk).is_err() {
                    return;
                }
            }
        })
        .detach();
        if let Some(switch) = switch {
            let follow = move |_: &mut Root, shell: Entity<Shell>, cx: &mut Context<Root>| {
                switch.show(shell.read(cx).is_automation_stopped());
            };
            cx.observe(&shell, follow).detach();
        }
        Stage::Ready(shell)
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if !matches!(self.stage, Stage::Ready(_)) {
            theme::apply(theme::palette(Theme::System, window.appearance(), false));
        }
        match &self.stage {
            Stage::Opening => recovery::opening().into_any_element(),
            Stage::Failed(rescue) => rescue.clone().into_any_element(),
            Stage::Ready(shell) => shell.clone().into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    /// Diperiksa sebelum konfigurasi dibaca dan sebelum folder data disentuh.
    #[test]
    fn root_is_refused_before_anything_is_opened() {
        let refused = super::prepare(true);
        assert!(refused.is_err_and(|message| message == crate::text::ELEVATED));
    }
}
