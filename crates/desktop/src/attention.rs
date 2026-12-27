//! Pemberitahuan OS, lencana Dock, dan suara. Isinya hanya jumlah, tanpa judul dan tanpa tombol, karena bisa terbaca
//! siapa pun di depan layar yang terkunci. Menekannya hanya membuka halamannya.

use std::time::Duration;

use cosmus_app_core::{Attention, News, Waiting};
use gpui::{Context, SharedString, SystemNotification, SystemNotificationResponse, Window};

use crate::shell::{Page, Shell};

/// Selama ini tanpa input, orangnya dianggap tidak lagi melihat jendela yang terbuka.
const HERE: Duration = Duration::from_secs(60);
const SAMPLE: &str = "contoh";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Topic {
    Decisions,
    Results,
    Failures,
    Sightings,
}

impl Topic {
    const ALL: [Self; 4] = [Self::Decisions, Self::Results, Self::Failures, Self::Sightings];

    const fn tag(self) -> &'static str {
        match self {
            Self::Decisions => "keputusan",
            Self::Results => "hasil",
            Self::Failures => "gagal",
            Self::Sightings => "pantauan",
        }
    }

    const fn page(self) -> Page {
        match self {
            Self::Decisions => Page::Queue,
            Self::Results => Page::Tasks,
            Self::Failures => Page::History,
            Self::Sightings => Page::Workflows,
        }
    }

    const fn title(self) -> &'static str {
        match self {
            Self::Decisions => "Menunggu keputusan Anda",
            Self::Results => "Pekerjaan selesai",
            Self::Failures => "Ada yang berhenti",
            Self::Sightings => "Pantauan layar",
        }
    }

    /// `None` bila tidak ada kabar baru sejak `seen`, atau yang dimaksud sudah tidak menunggu.
    fn body(self, now: &Attention, seen: &News) -> Option<String> {
        let News { decisions, results, finished, failures, sighted, unsighted } = now.news;
        match self {
            Self::Decisions => (decisions > seen.decisions && now.waiting.decisions > 0).then(|| {
                format!("{} run otomasi menunggu persetujuan atau kepastian Anda.", now.waiting.decisions)
            }),
            Self::Results => {
                let (results, finished) = (results - seen.results, finished - seen.finished);
                let results = (results > 0).then(|| format!("{results} hasil tugas siap ditinjau."));
                let finished = (finished > 0).then(|| format!("{finished} run otomasi selesai."));
                let lines: Vec<_> = results.into_iter().chain(finished).collect();
                (!lines.is_empty()).then(|| lines.join(" "))
            }
            Self::Failures => (failures > seen.failures)
                .then(|| format!("{} pekerjaan gagal atau terhenti.", failures - seen.failures)),
            Self::Sightings => {
                let (met, over) = (sighted - seen.sighted, unsighted - seen.unsighted);
                let met = (met > 0).then(|| format!("{met} pantauan terpenuhi."));
                let over = (over > 0).then(|| format!("{over} pantauan berakhir sebelum terpenuhi."));
                let lines: Vec<_> = met.into_iter().chain(over).collect();
                (!lines.is_empty()).then(|| lines.join(" "))
            }
        }
    }

    /// Berapa kabar yang sudah masuk ke pemberitahuan ini. Hanya kenaikannya yang memunculkannya lagi.
    const fn count(self, news: &News) -> u64 {
        match self {
            Self::Decisions => news.decisions,
            Self::Results => news.results + news.finished,
            Self::Failures => news.failures,
            Self::Sightings => news.sighted + news.unsighted,
        }
    }
}

/// Pemberitahuan yang sedang tampil.
#[derive(Debug, Clone, Copy)]
struct Posted {
    count: u64,
    waiting: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Herald {
    seen: News,
    posted: [Option<Posted>; Topic::ALL.len()],
    badge: usize,
    /// Halaman dari pemberitahuan yang ditekan selama terkunci.
    pub(crate) wanted: Option<Page>,
}

impl Shell {
    /// Dipanggil saat keadaannya berubah, dan saat orangnya kembali ke jendelanya.
    pub(crate) fn sync_notices(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.snapshot() else { return };
        let (now, settings) = (snapshot.attention, snapshot.settings);
        let is_here = window.is_window_active()
            && !self.screen().is_outside()
            && self.feed.system.idle().is_none_or(|idle| idle < HERE);

        let Waiting { decisions, results } = now.waiting;
        let badge = if settings.notifies { decisions + results } else { 0 };
        if std::mem::replace(&mut self.herald.badge, badge) != badge {
            self.feed.system.set_badge(badge);
        }
        if is_here || !settings.notifies {
            self.herald.seen = now.news;
        }
        let mut is_new = false;
        for (index, topic) in Topic::ALL.into_iter().enumerate() {
            let posted = self.herald.posted[index];
            let Some(body) = topic.body(&now, &self.herald.seen) else {
                if posted.is_some() {
                    self.herald.posted[index] = None;
                    cx.dismiss_system_notification(topic.tag()).detach();
                }
                continue;
            };
            let count = topic.count(&now.news);
            if posted.is_none_or(|posted| posted.count < count) {
                self.herald.posted[index] = Some(Posted { count, waiting: decisions });
                cx.show_system_notification(notification(topic.tag(), topic.title(), body));
                is_new = true;
            } else if topic == Topic::Decisions && posted.is_some_and(|posted| posted.waiting > decisions) {
                // Sebagian sudah dijawab di tempat lain, jadi jumlah yang tampil tidak benar lagi. Lencananya tetap.
                self.herald.seen.decisions = now.news.decisions;
                self.herald.posted[index] = None;
                cx.dismiss_system_notification(topic.tag()).detach();
            }
        }
        if is_new && settings.notify_sound {
            self.feed.system.beep();
        }
    }

    /// Membuka halaman yang dimaksud. Selama terkunci halamannya menunggu orangnya membuka kunci sendiri.
    pub(crate) fn follow_notice(
        &mut self,
        response: &SystemNotificationResponse,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.activate(true);
        window.activate_window();
        let topic = Topic::ALL.into_iter().find(|topic| topic.tag() == &*response.tag);
        let Some(page) = topic.map(Topic::page) else { return };
        self.herald.wanted = Some(page);
        self.turn_to_wanted();
        let page = self.page;
        self.turn_to(page, window, cx);
    }

    /// Hanya memilih halaman, dan hanya di ruang kerja yang sudah terbuka.
    pub(crate) fn turn_to_wanted(&mut self) {
        let is_open = self.snapshot().is_some_and(|snapshot| snapshot.opened.is_some());
        if is_open
            && !self.screen().is_outside()
            && let Some(page) = self.herald.wanted.take()
        {
            self.page = page;
        }
    }

    /// Mengirim satu contoh, supaya dialog izin macOS muncul saat orangnya memintanya.
    pub(crate) fn send_sample_notice(&self, cx: &mut Context<Self>) {
        let body = "Pemberitahuan berfungsi. Isinya selalu hanya jumlah, tanpa judul pekerjaan.".to_owned();
        cx.show_system_notification(notification(SAMPLE, "COSMUS", body));
        if self.snapshot().is_some_and(|snapshot| snapshot.settings.notify_sound) {
            self.feed.system.beep();
        }
    }
}

fn notification(tag: &'static str, title: &'static str, body: String) -> SystemNotification {
    SystemNotification {
        tag: tag.into(),
        title: title.into(),
        body: SharedString::from(body),
        actions: Vec::new(),
    }
}
