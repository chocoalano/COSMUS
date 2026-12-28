//! Panel melayang: terlihat di atas aplikasi lain selama COSMUS bekerja di sana. Dari sini pekerjaannya bisa dihentikan
//! dan petunjuknya dilanjutkan. Tidak ada yang bisa disetujui di sini, karena persetujuan harus dibaca utuh di jendela
//! COSMUS.

use cosmus_app_core::{
    Action, Board, ControlRun, Flow, Theme,
    automation::{ControlStatus, FlowStatus, StepStatus},
    rules::{Ability, RunStatus},
    spelled,
};
use cosmus_platform_bridge::PANEL;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, Render, Role, Size, WeakEntity, Window,
    WindowBounds, WindowHandle, WindowKind, WindowOptions, div, point, prelude::*, px, size,
};

use crate::{
    shell::Shell,
    text::{self, Notice},
    theme,
    widgets::{Look, button, chip, line, muted},
};

const SIZE: Size<gpui::Pixels> = size(px(348.), px(196.));
/// Jaraknya dari tepi kanan dan dari bilah menu.
const ASIDE: f32 = 16.;
const BELOW_MENU: f32 = 44.;

/// Yang tampil di panelnya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Strip {
    headline: String,
    progress: String,
    state: Notice,
    step: Option<String>,
    /// Yang harus ditulis orangnya di mode penunjuk.
    value: Option<String>,
    work: Work,
    turn: Option<Turn>,
    theme: Theme,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Work {
    Control(String),
    Flow(String),
}

/// Yang ditunggu dari orangnya, dengan ID langkahnya.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Turn {
    Answer(String),
    Follow(String),
}

/// Panel yang sedang terbuka. Pegangannya kosong sampai jendelanya ada.
pub(crate) struct Float {
    view: Entity<Panel>,
    handle: Option<WindowHandle<Panel>>,
}

pub(crate) struct Panel {
    strip: Strip,
    shell: WeakEntity<Shell>,
    /// Jendela COSMUS yang sebenarnya.
    home: AnyWindowHandle,
}

impl Strip {
    fn of(board: &Board, theme: Theme, may_answer: bool, may_follow: bool) -> Option<Self> {
        let control = board.controls.iter().find(|run| run.status == RunStatus::Running);
        if let Some(run) = control {
            return Self::of_control(run, theme, may_answer, may_follow);
        }
        board
            .flows
            .iter()
            .find(|flow| flow.status == FlowStatus::Running)
            .map(|flow| Self::of_flow(flow, theme))
    }

    fn of_control(run: &ControlRun, theme: Theme, may_answer: bool, may_follow: bool) -> Option<Self> {
        let mandate = run.mandate.as_ref()?;
        let app = spelled(&mandate.target.name).into_owned();
        let step = run.steps.last();
        let action = step.and_then(|step| step.action.as_ref());
        let shown = step.filter(|step| step.status == ControlStatus::Shown);
        let turn = step.and_then(|step| match step.status {
            ControlStatus::Waiting if may_answer => Some(Turn::Answer(step.id.clone())),
            ControlStatus::Shown if may_follow => Some(Turn::Follow(step.id.clone())),
            _ => None,
        });
        Some(Self {
            headline: format!("Kendali AI di {app}"),
            progress: format!("Langkah {} dari paling banyak {}", run.steps.len(), mandate.steps),
            state: text::control_run(run),
            step: action.map(|action| text::deed(&app, action)),
            value: shown.and(action).and_then(Action::value).map(|value| spelled(value).into_owned()),
            work: Work::Control(run.run_id.clone()),
            turn,
            theme,
        })
    }

    fn of_flow(flow: &Flow, theme: Theme) -> Self {
        let is_open = |status| matches!(status, StepStatus::Ready | StepStatus::Dispatching);
        let now = flow.steps.iter().position(|step| is_open(step.status));
        let step = now.and_then(|index| flow.plan.steps.get(index));
        let done = flow.steps.iter().filter(|step| step.status == StepStatus::Verified).count();
        Self {
            headline: format!("COSMUS menjalankan {}", spelled(&flow.title)),
            progress: format!("{done} dari {} langkah selesai", flow.steps.len()),
            state: text::flow_status(flow.status),
            step: step.map(|step| text::deed(&step.target.name, &step.action)),
            value: None,
            work: Work::Flow(flow.id.clone()),
            turn: None,
            theme,
        }
    }
}

impl Shell {
    /// Membuka, memperbarui, atau menutup panelnya sesuai pekerjaan yang sedang berjalan.
    pub(crate) fn sync_float(&mut self, window: &Window, cx: &mut Context<Self>) {
        let strip = self.board().and_then(|board| {
            Strip::of(board, self.theme(), self.may(Ability::Approve), self.may(Ability::Automate))
        });
        match (&self.float, strip) {
            (None, None) => {}
            (Some(float), Some(strip)) => float.view.update(cx, |panel, cx| {
                if panel.strip != strip {
                    panel.strip = strip;
                    cx.notify();
                }
            }),
            (Some(_), None) => {
                let handle = self.float.take().and_then(|float| float.handle);
                // Yang belum selesai dibuka ditutup saat jendelanya ada.
                close(handle, cx);
            }
            (None, Some(strip)) => self.open_float(strip, window, cx),
        }
    }

    fn open_float(&mut self, strip: Strip, window: &Window, cx: &mut Context<Self>) {
        let (shell, home) = (cx.weak_entity(), window.window_handle());
        let view = cx.new(|_| Panel { strip, shell, home });
        let id = view.entity_id();
        let root = view.clone();
        let options = popup(SIZE, Corner::Right, cx);
        let opening = cx.open_window(options, move |window, _| {
            window.set_window_title(PANEL);
            root
        });
        self.float = Some(Float { view, handle: None });
        cx.spawn(async move |this, cx| {
            // Tanpa panelnya pekerjaan tetap jalan, dan tetap bisa dihentikan dari bilah menu.
            let Ok(handle) = opening.await else { return };
            let _ = this.update(cx, |shell, cx| {
                cosmus_platform_bridge::keep_panel();
                match &mut shell.float {
                    Some(float) if float.view.entity_id() == id => float.handle = Some(handle),
                    _ => close(Some(handle), cx),
                }
            });
        })
        .detach();
    }

    /// Langsung, tanpa menunggu pekerjaan lain di jendela COSMUS. Bila tidak berhasil, semua otomasi dihentikan.
    fn stop_work(&mut self, work: &Work, window: &mut Window, cx: &mut Context<Self>) {
        let stopped = match work {
            Work::Control(id) => self.feed.app.cancel_run(id),
            Work::Flow(id) => self.feed.app.cancel_flow(id),
        };
        if stopped.is_err() {
            return self.stop_automation(window, cx);
        }
        self.feed.refresh();
        let latest = self.feed.latest();
        self.show(latest, window, cx);
    }
}

pub(crate) fn close<T: Render>(handle: Option<WindowHandle<T>>, cx: &mut App) {
    if let Some(handle) = handle {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// Tempat panelnya di bawah bilah menu layar utama. Keduanya tidak pernah saling menutupi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Corner {
    Middle,
    Right,
}

/// Di atas aplikasi lain, dan tidak mengambil fokus dari aplikasi yang sedang dipakai.
pub(crate) fn popup(size: Size<gpui::Pixels>, corner: Corner, cx: &App) -> WindowOptions {
    let screen = cx.primary_display().map(|display| display.bounds());
    let place = screen.map_or_else(
        || point(px(0.), px(0.)),
        |screen| {
            let left = match corner {
                // Digeser ke kiri di layar kecil, supaya panel di kanan tetap terlihat utuh.
                Corner::Middle => {
                    let free = screen.size.width - SIZE.width - px(2. * ASIDE) - size.width;
                    ((screen.size.width - size.width) / 2.).min(free).max(px(0.))
                }
                Corner::Right => screen.size.width - size.width - px(ASIDE),
            };
            point(screen.origin.x + left, screen.origin.y + px(BELOW_MENU))
        },
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(place, size))),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: true,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}

impl Panel {
    /// Menjalankan sesuatu di jendela COSMUS. `comes_forward` juga menampilkannya.
    fn at_home(
        &self,
        comes_forward: bool,
        cx: &mut App,
        work: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) {
        at_home(&self.shell, self.home, comes_forward, cx, work);
    }
}

pub(crate) fn at_home(
    shell: &WeakEntity<Shell>,
    home: AnyWindowHandle,
    comes_forward: bool,
    cx: &mut App,
    work: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) {
    let shell = shell.clone();
    // Sesudah klik ini selesai diproses, karena jendela lain ikut digambar ulang.
    cx.defer(move |cx| {
        let _ = home.update(cx, |_, window, cx| {
            if comes_forward {
                cx.activate(true);
                window.activate_window();
            }
            let _ = shell.update(cx, |shell, cx| work(shell, window, cx));
        });
    });
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strip = &self.strip;
        theme::apply(theme::palette(strip.theme, window.appearance(), false));
        let palette = theme::now();
        let work = strip.work.clone();
        let stop = button(
            "panel-hentikan",
            "Hentikan",
            Look::Secondary,
            true,
            cx.listener(move |panel, _, _, cx| {
                let work = work.clone();
                panel.at_home(false, cx, move |shell, window, cx| shell.stop_work(&work, window, cx));
            }),
        );
        let turn = strip.turn.clone().map(|turn| match turn {
            Turn::Answer(id) => button(
                "panel-tinjau",
                "Tinjau",
                Look::Primary,
                true,
                cx.listener(move |panel, _, _, cx| {
                    let id = id.clone();
                    panel
                        .at_home(true, cx, move |shell, window, cx| shell.open_control_step(&id, window, cx));
                }),
            ),
            Turn::Follow(id) => button(
                "panel-lanjut",
                "Lanjut",
                Look::Primary,
                true,
                cx.listener(move |panel, _, _, cx| {
                    let id = id.clone();
                    panel.at_home(false, cx, move |shell, window, cx| shell.follow_control(id, window, cx));
                }),
            ),
        });
        let open = button(
            "panel-buka",
            "Buka COSMUS",
            Look::Plain,
            true,
            cx.listener(|panel, _, _, cx| panel.at_home(true, cx, |_, _, _| {})),
        );
        div()
            .id("panel-melayang")
            .role(Role::Group)
            .aria_label(PANEL)
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(palette.raised)
            .border_1()
            .border_color(palette.border)
            .text_color(palette.foreground)
            .text_size(px(14.))
            .child(line("panel-judul", strip.headline.clone()).truncate())
            .child(chip("panel-keadaan", &strip.state))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .children(strip.step.clone().map(|step| line("panel-langkah", step).line_clamp(2)))
                    .children(
                        strip
                            .value
                            .clone()
                            .map(|value| line("panel-isi", format!("Tulis: {value}")).truncate()),
                    ),
            )
            .child(muted("panel-kemajuan", strip.progress.clone()))
            .child(div().flex().items_center().gap_2().child(stop).children(turn).child(open))
    }
}
