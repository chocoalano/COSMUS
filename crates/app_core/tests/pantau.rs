//! Pantau layar dari persetujuan sampai kabarnya, terhadap desktop tiruan. AC-47.

mod alat;

use std::{sync::Arc, time::Duration};

use alat::{
    Desk, Device, code,
    layar::{FakeDesktop, control, editor},
    pass,
};
use cosmus_app_core::{
    AppError, AppService, Board, Confirmation, Until, VigilPreview, VigilRun, can_watch, is_watching,
};
use cosmus_approval::{Action, ControlKind};
use cosmus_domain::automation::{ActionKey, VigilStatus};
use cosmus_platform_bridge::{BridgeError, OsSession, Outcome, Permission};
use cosmus_presence::{Act, Proof, Purpose};

const EVERY_MS: i64 = 15_000;
const LINE: &str = "Membangun selesai dalam 40 detik";

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

fn appears(text: &str) -> Until {
    Until::Appears { texts: vec![text.into()] }
}

fn window() -> Action {
    Action::ScreenRead { window: None }
}

fn field(label: &str) -> Action {
    Action::Read { control: control(ControlKind::TextArea, label) }
}

struct Room {
    desk: Desk,
    screen: Arc<FakeDesktop>,
    target: String,
}

impl Room {
    async fn new() -> Self {
        Self::allowing(&[ActionKey::Read, ActionKey::ScreenRead]).await
    }

    async fn allowing(keys: &[ActionKey]) -> Self {
        let desk = Desk::on(Device::new().await).await;
        let screen = desk.device.screen.clone();
        screen.screen().marks = vec!["Membangun paket 1".into()];
        let app = &desk.device.app;
        app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
        let target = app.register_app(&editor().id).await.unwrap();
        app.enable_target(&target, 1, keys, proof(Act::on(Purpose::GrantTarget, &target))).await.unwrap();
        Self { desk, screen, target }
    }

    fn app(&self) -> &Arc<AppService> {
        &self.desk.device.app
    }

    async fn preview(&self, action: &Action, until: &Until) -> Result<VigilPreview, AppError> {
        self.app().preview_vigil(&self.target, action, until, 60).await
    }

    async fn start(&self, until: &Until) -> String {
        let preview = self.preview(&window(), until).await.unwrap();
        self.app().start_vigil(&preview, proof(preview.act())).unwrap();
        preview.id().to_owned()
    }

    fn shows(&self, lines: &[&str]) {
        self.screen.screen().marks = lines.iter().copied().map(Into::into).collect();
    }

    fn seen(&self, id: &str) -> VigilRun {
        find(&self.desk.board(), id)
    }

    async fn until(&self, id: &str, done: impl Fn(&VigilRun) -> bool) -> VigilRun {
        let board = self.desk.until(|board| done(&find(board, id))).await;
        find(&board, id)
    }

    async fn looked(&self, id: &str, looks: u32) {
        self.until(id, |vigil| vigil.looks >= looks).await;
    }

    async fn ended(&self, id: &str) -> VigilRun {
        self.until(id, |vigil| !is_watching(vigil)).await
    }

    /// Waktunya cukup untuk satu kali melihat lagi.
    fn next(&self) {
        pass(&self.desk.device, EVERY_MS);
    }

    /// Memberi kesempatan kepada pekerjaan latarnya, untuk membuktikan sesuatu tidak terjadi.
    async fn rest(&self) {
        tokio::time::sleep(Duration::from_millis(1_500)).await;
    }
}

fn find(board: &Board, id: &str) -> VigilRun {
    board.vigils.iter().find(|vigil| vigil.id == id).cloned().unwrap()
}

fn end(vigil: &VigilRun) -> (VigilStatus, Option<&str>) {
    (vigil.status, vigil.code.as_deref())
}

/// AC-47: satu persetujuan, lalu tempatnya hanya dibaca sampai tulisannya muncul.
#[tokio::test]
async fn one_approval_watches_until_the_text_appears() {
    let room = Room::new().await;
    room.shows(&["Paket 0 selesai", "Membangun paket 1"]);
    let preview = room.preview(&window(), &appears("selesai")).await.unwrap();
    assert!(room.desk.board().vigils.is_empty(), "pratinjau tidak memulai apa pun");
    assert_eq!((preview.vigil().minutes, preview.vigil().target.name.as_str()), (60, "Editor kerja"));
    room.app().start_vigil(&preview, proof(preview.act())).unwrap();
    let id = preview.id();

    room.looked(id, 1).await;
    assert!(is_watching(&room.seen(id)), "yang sudah ada saat mulai tidak dihitung");
    room.next();
    room.looked(id, 2).await;
    room.shows(&["Paket 0 selesai", LINE]);
    room.next();
    let vigil = room.ended(id).await;
    assert_eq!((end(&vigil), vigil.seen.as_deref(), vigil.looks), ((VigilStatus::Met, None), Some(LINE), 3));
    assert_eq!(room.screen.effects(), [window(), window(), window()], "hanya dibaca");
    let board = room.desk.board();
    assert!(board.tasks.is_empty() && board.flows.is_empty() && board.controls.is_empty());

    room.next();
    room.rest().await;
    assert_eq!(room.screen.effects().len(), 3, "tidak dilihat lagi sesudah terpenuhi");
}

/// Mengunci COSMUS tidak menghentikannya, sedangkan layar Mac yang terkunci membuatnya menunggu.
#[tokio::test]
async fn it_goes_on_while_the_app_is_locked_and_waits_while_the_mac_is() {
    let room = Room::new().await;
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    room.screen.screen().session = OsSession::Locked;
    let searches = room.screen.screen().searches;
    room.next();
    let vigil = room.until(&id, |vigil| vigil.code.is_some()).await;
    assert_eq!((end(&vigil), vigil.looks), ((VigilStatus::Watching, Some("device_locked")), 1));
    assert_eq!(room.screen.effects().len(), 1, "layar yang terkunci tidak dibaca");
    assert_eq!(room.screen.screen().searches, searches, "dan jendelanya tidak dicari");

    room.screen.screen().session = OsSession::Interactive;
    room.app().lock();
    room.shows(&[LINE]);
    room.next();
    for _ in 0..400 {
        if room.screen.effects().len() > 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    room.desk.device.unlock();
    let vigil = room.ended(&id).await;
    assert_eq!((vigil.status, vigil.seen.as_deref()), (VigilStatus::Met, Some(LINE)));
}

/// Jendela yang tertutup ditunggu, dan izin yang hilang mengakhirinya.
#[tokio::test]
async fn a_closed_window_is_waited_for_and_a_lost_permission_ends_it() {
    let room = Room::new().await;
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    room.screen.screen().copies = 0;
    room.next();
    let vigil = room.until(&id, |vigil| vigil.code.is_some()).await;
    assert_eq!(end(&vigil), (VigilStatus::Watching, Some("target_missing")));
    room.screen.screen().copies = 1;
    room.next();
    room.looked(&id, 2).await;
    assert_eq!(room.seen(&id).code, None);

    room.app().disable_target(&room.target, 2).unwrap();
    room.next();
    assert_eq!(end(&room.ended(&id).await), (VigilStatus::Stopped, Some("target_disabled")));
    assert_eq!(room.screen.effects().len(), 2);
}

#[tokio::test]
async fn another_app_with_the_same_name_is_never_read() {
    let room = Room::new().await;
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    room.screen.screen().signer = None;
    room.next();
    assert_eq!(end(&room.ended(&id).await), (VigilStatus::Stopped, Some("target_changed")));
    assert_eq!(room.screen.effects().len(), 1);

    room.desk.device.screen.reset();
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    room.screen.screen().screen_permission = Permission::Missing;
    room.next();
    let vigil = room.ended(&id).await;
    assert_eq!(end(&vigil), (VigilStatus::Stopped, Some("screen_permission_missing")));
}

/// **Hentikan otomasi** mengakhiri semuanya, dan melepasnya tidak menghidupkannya lagi.
#[tokio::test]
async fn the_stop_button_ends_every_watch() {
    let room = Room::new().await;
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    room.app().stop_automation().unwrap();
    room.next();
    assert_eq!(end(&room.ended(&id).await), (VigilStatus::Stopped, Some("stopped")));
    assert_eq!(room.screen.effects().len(), 1);
    assert_eq!(code(room.preview(&window(), &appears("selesai")).await), "AUTOMATION_PAUSED");

    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    let preview = room.preview(&window(), &appears("selesai")).await.unwrap();
    room.app().stop_automation().unwrap();
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    let late = room.app().start_vigil(&preview, proof(preview.act()));
    assert_eq!(code(late), "AUTOMATION_PAUSED", "disiapkan sebelum penghentian");
}

/// Dihentikan selagi tempatnya sedang dibaca: bacaannya dibuang.
#[tokio::test]
async fn stopping_one_watch_drops_what_it_was_reading() {
    let room = Room::new().await;
    room.shows(&["Membangun"]);
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    room.shows(&[LINE]);
    let (app, watched) = (room.app().clone(), id.clone());
    room.screen.screen().before_effect = Some(Box::new(move || app.stop_vigil(&watched).unwrap()));
    room.next();
    let vigil = room.ended(&id).await;
    room.rest().await;
    assert_eq!((end(&vigil), vigil.seen.as_deref()), ((VigilStatus::Stopped, Some("cancelled")), None));
    assert_eq!(room.seen(&id), vigil, "yang sudah terlanjur dibaca tidak dipakai");
}

#[tokio::test]
async fn it_ends_when_its_time_is_over_and_when_cosmus_was_closed() {
    let mut room = Room::new().await;
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    // Layar yang terkunci sepanjang malam tidak memperpanjangnya.
    room.screen.screen().session = OsSession::Locked;
    pass(&room.desk.device, 60 * 60_000);
    // Selama itu COSMUS mengunci dirinya sendiri.
    room.app().verify().await.unwrap();
    room.desk.device.unlock();
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    let vigil = room.ended(&id).await;
    assert_eq!(vigil.status, VigilStatus::Expired);

    room.screen.screen().session = OsSession::Interactive;
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    room.desk.restart();
    assert_eq!(end(&room.seen(&id)), (VigilStatus::Stopped, Some("restarted")));
    room.next();
    room.rest().await;
    assert_eq!(room.seen(&id).looks, 1);
}

#[tokio::test]
async fn it_starts_only_with_its_own_proof() {
    let room = Room::new().await;
    let (one, two) = (
        room.preview(&window(), &appears("selesai")).await.unwrap(),
        room.preview(&window(), &appears("gagal")).await.unwrap(),
    );
    assert_ne!(code(room.app().start_vigil(&one, proof(two.act()))), "diizinkan");
    assert_ne!(code(room.app().start_vigil(&one, proof(Purpose::ReleaseStop))), "diizinkan");
    room.desk.become_role("operator");
    assert_eq!(code(room.app().start_vigil(&one, proof(one.act()))), "FORBIDDEN");
    room.desk.become_role("owner");
    assert!(room.desk.board().vigils.is_empty());
    room.app().start_vigil(&one, proof(one.act())).unwrap();
    assert_eq!(room.desk.board().vigils.len(), 1);
}

/// Yang ditawarkan hanya jendela dan kolom yang boleh dibaca. Kolom rahasia dan aksi lain ditolak.
#[tokio::test]
async fn only_what_may_be_read_can_be_watched() {
    let room = Room::new().await;
    let places = room.app().vigil_places(&room.target).await.unwrap();
    let title = Action::Read { control: control(ControlKind::TextField, "Judul") };
    assert_eq!(places, [window(), field("Isi"), title], "tombol tidak ditawarkan");
    let button = Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect: None };
    assert_eq!(code(room.preview(&button, &appears("selesai")).await), "PERMISSION_REQUIRED");
    assert_eq!(code(room.preview(&field("Tidak ada"), &appears("selesai")).await), "TARGET_CHANGED");
    assert_ne!(code(room.preview(&window(), &appears("?")).await), "diizinkan");
    room.screen.screen().is_secret = true;
    assert_eq!(code(room.preview(&field("Isi"), &appears("selesai")).await), "TARGET_BLOCKED");
    assert!(room.screen.effects().is_empty(), "belum ada yang dibaca");

    let room = Room::allowing(&[ActionKey::Launch, ActionKey::Read]).await;
    assert_eq!(code(room.preview(&window(), &appears("selesai")).await), "PERMISSION_REQUIRED");
    assert!(can_watch(&[ActionKey::Read]) && !can_watch(&[ActionKey::Launch, ActionKey::ScreenType]));
}

/// Tulisan yang hilang, dan isi yang diam, juga bisa ditunggu.
#[tokio::test]
async fn it_waits_for_text_to_go_and_for_silence() {
    let room = Room::new().await;
    let gone = room.start(&Until::Gone { text: "membangun".into() }).await;
    let still = room.start(&Until::Still { minutes: 1 }).await;
    room.looked(&gone, 1).await;
    room.looked(&still, 1).await;
    room.shows(&["Siap"]);
    for looks in 2..=3 {
        room.next();
        room.looked(&still, looks).await;
        room.until(&gone, |vigil| vigil.looks >= looks).await;
    }
    assert_eq!(room.ended(&gone).await.seen.as_deref(), Some("membangun"));
    for looks in 4..=6 {
        room.next();
        room.looked(&still, looks).await;
    }
    let vigil = room.ended(&still).await;
    assert_eq!((vigil.status, vigil.seen.as_deref()), (VigilStatus::Met, Some("Siap")));
}

/// Pengenal tulisan yang sebentar tidak bekerja tidak mengakhirinya.
#[tokio::test]
async fn an_unreadable_moment_does_not_end_it() {
    let room = Room::new().await;
    let id = room.start(&appears("selesai")).await;
    room.looked(&id, 1).await;
    room.screen.screen().end = Some(Outcome::NotDone(BridgeError::Unreadable));
    room.next();
    room.until(&id, |vigil| vigil.code.is_some()).await;
    assert!(is_watching(&room.seen(&id)));
    room.screen.screen().end = None;
    room.shows(&[LINE]);
    room.next();
    assert_eq!(room.ended(&id).await.status, VigilStatus::Met);
}
