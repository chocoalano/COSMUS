//! Bot, chat yang dipasangkan, update, pesan, dan keputusan dari chat di database workspace. AC-20, AC-23, AC-27,
//! AC-35, AC-36.

mod common;

use common::{DAY, Studio, T0};
use cosmus_approval::{Action, App, Control, ControlKind, Denied, Digest, Plan, Signer, Step, Target};
use cosmus_domain::{
    automation::{ActionKey, FlowStatus, Origin, Platform, StepStatus},
    new_id,
    telegram::{
        BlockReason, ConnectionState, Delivery, HISTORY_MS, MESSAGE_ATTEMPTS, MESSAGE_LIFE_MS,
        OFFSET_LIFE_MS, UpdateEnd, WAITING_MAX,
    },
    work::{TaskStatus, Template},
};
use cosmus_storage_sqlite::{
    Actor, BotLink, Button, Does, Handled, NewProof, Outgoing, ReportPolicy, SendEnd, StoreError, Verdict,
    Workspace,
};
use cosmus_telegram_bridge::{Bot, Counts, Report, Sender, Why, reference};

const MINUTE: i64 = 60_000;
const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
const EPOCH: i64 = 3;
const CHAT: i64 = 5_550_001;
const TITLE: &str = "Kampanye rahasia";

struct Room {
    studio: Studio,
    plan: Plan,
}

fn bot(id: i64) -> Bot {
    Bot { id, name: format!("contoh{id}_bot") }
}

fn person(user_id: i64) -> Sender {
    Sender { user_id, name: "Ani".into(), username: Some("ani".into()) }
}

fn control(kind: ControlKind, label: &str) -> Control {
    Control { kind, identifier: None, label: Some(label.into()), window: None, origin: None }
}

impl Room {
    /// Ruang kerja dengan satu workflow aktif, belum punya bot.
    fn new() -> Self {
        let studio = Studio::new();
        let ws = &studio.ws;
        let app = App {
            platform: Platform::MacOs,
            id: "com.contoh.editor".into(),
            signer: Signer::Team("ABCDE12345".into()),
        };
        let target = ws.add_target(&studio.at(0), &app, "Editor").unwrap();
        ws.enable_target(&studio.at(0), &target, 1, ActionKey::PLANNABLE, &HERE).unwrap();
        let id = ws.create_workflow(&studio.at(0), &studio.project, "Baca laporan", &new_id()).unwrap();
        let version = ws.save_workflow_version(&studio.at(0), &id, 1, r#"{"schema":1}"#).unwrap();
        ws.activate_workflow(&studio.at(0), &id, 2, &version).unwrap();
        let target = Target { id: target, name: "Editor".into(), app, grant_version: 2 };
        let action = Action::Read { control: control(ControlKind::TextArea, "Isi") };
        let plan = Plan {
            version_id: version,
            definition_digest: Digest::of_text(r#"{"schema":1}"#).to_string(),
            steps: vec![Step { target, action, wait_s: None, taken: None }],
            part: None,
        };
        Self { studio, plan }
    }

    /// Bot sudah terhubung dan satu chat sudah dipasangkan pemiliknya.
    fn paired() -> Self {
        let room = Self::new();
        room.connect(1, 0);
        room.pair(CHAT, 1);
        room.drain(1);
        room
    }

    /// Chat-nya juga boleh menyetujui run baca-saja.
    fn trusted() -> Self {
        let room = Self::paired();
        room.ws().allow_chat_approval(&room.at(2), &room.chat_id(), &HERE).unwrap();
        room
    }

    fn ws(&self) -> &Workspace {
        &self.studio.ws
    }

    fn at(&self, after: i64) -> Actor<'_> {
        self.studio.at(after)
    }

    fn connect(&self, id: i64, after: i64) -> Option<String> {
        self.ws().connect_bot(&self.at(after), &new_id(), &bot(id), &format!("telegram/{id}")).unwrap()
    }

    fn pair(&self, chat: i64, after: i64) {
        self.ws().pair_chat(&self.at(after), &self.bot().id, &person(chat), &HERE).unwrap();
    }

    fn bot(&self) -> BotLink {
        self.ws().bot().unwrap().unwrap()
    }

    fn chat_id(&self) -> String {
        self.bot().chat.unwrap().id
    }

    /// Mengirim semua yang antre, seolah Telegram menerima semuanya.
    fn drain(&self, after: i64) -> Vec<Report> {
        let mut sent = Vec::new();
        while let Some(message) = self.ws().next_message(T0 + after).unwrap() {
            self.ws().dispatch_message(&message, &[], T0 + after).unwrap();
            self.ws().settle_message(&message.id, SendEnd::Sent { message_id: 9 }, T0 + after).unwrap();
            sent.push(message.report);
        }
        sent
    }

    fn handle(&self, update_id: i64, replies: &[Report], after: i64) -> Result<(), StoreError> {
        let connection_id = self.bot().id;
        let handled = Handled {
            connection_id: &connection_id,
            update_id,
            end: UpdateEnd::Accepted,
            digest: "d",
            result_ref: None,
            replies,
        };
        self.ws().finish_update(&handled, T0 + after)
    }

    fn request(&self, update_id: i64, after: i64) -> Result<String, StoreError> {
        self.ws().request_from_chat(&self.at(after), &self.plan, EPOCH, update_id)
    }

    /// Mengajukan run dari chat dan mengirim pertanyaannya. Hasilnya kode tombol setuju dan tolak.
    fn asked(&self, update_id: i64, after: i64) -> (String, String, String) {
        let run = self.request(update_id, after).unwrap();
        self.ws().ask_in_chat(&self.at(after), &run).unwrap();
        let (yes, no) = self.send_question(after);
        (run, yes, no)
    }

    fn send_question(&self, after: i64) -> (String, String) {
        let (yes, no) = (new_id(), new_id());
        let message = self.ws().next_message(T0 + after).unwrap().unwrap();
        assert!(message.report.approval().is_some());
        let buttons = [Button { data: &yes, does: Does::Approve }, Button { data: &no, does: Does::Reject }];
        self.ws().dispatch_message(&message, &buttons, T0 + after).unwrap();
        self.ws().settle_message(&message.id, SendEnd::Sent { message_id: 1 }, T0 + after).unwrap();
        (yes, no)
    }

    /// Mengirim pesan yang hanya diketahui ID-nya, dengan teks yang sama seperti di antrean.
    fn dispatch(&self, id: &str, buttons: &[Button<'_>], now_ms: i64) -> Result<(), StoreError> {
        let report = self.ws().messages(50).unwrap().into_iter().find(|found| found.id == id).unwrap().report;
        let text = report.text();
        let message = Outgoing { id: id.into(), chat_id: CHAT, report, attempts: 0, text, keys: Vec::new() };
        self.ws().dispatch_message(&message, buttons, now_ms)
    }

    fn state(&self, run: &str) -> FlowStatus {
        self.ws().flow(run).unwrap().unwrap().status
    }

    fn status_of(&self, id: &str) -> Delivery {
        self.ws().messages(50).unwrap().into_iter().find(|message| message.id == id).unwrap().status
    }

    fn queue_test(&self, after: i64) -> String {
        self.ws().queue_test(&self.at(after)).unwrap()
    }

    fn text(&self, sql: &str) -> String {
        self.ws().connection().query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn sql(&self, sql: &str) {
        self.ws().connection().execute_batch(sql).unwrap();
    }
}

fn denied(result: Result<impl std::fmt::Debug, StoreError>) -> Denied {
    match result.unwrap_err() {
        StoreError::Denied(denied) => denied,
        other => panic!("ditolak alasan lain: {other}"),
    }
}

// Bot dan chat

#[test]
fn a_bot_says_nothing_until_a_present_owner_pairs_a_chat() {
    let room = Room::new();
    assert_eq!(room.ws().bot().unwrap(), None);
    assert_eq!(room.connect(1, 0), None);
    let link = room.bot();
    assert_eq!(
        (link.state, link.account_id, link.name.as_str()),
        (ConnectionState::Pairing, 1, "contoh1_bot")
    );
    assert_eq!((link.chat, link.policy), (None, ReportPolicy::default()));
    assert!(matches!(room.ws().queue_test(&room.at(1)), Err(StoreError::InvalidState)));
    assert!(matches!(room.handle(7, &[Report::Help], 1), Err(StoreError::InvalidState)));

    let late = NewProof { age_ms: 5 * MINUTE, ..HERE };
    let pair = |by: &Actor<'_>, proof| room.ws().pair_chat(by, &link.id, &person(CHAT), proof);
    assert_eq!(denied(pair(&room.at(1), &late)), Denied::PresenceRequired);
    let operator = room.studio.member("operator", "operator");
    let by = Actor { principal_id: &operator.id, ..room.at(1) };
    assert!(pair(&by, &HERE).unwrap_err().to_string().contains("owner or admin"));
    assert_eq!(room.bot().chat, None);

    pair(&room.at(1), &HERE).unwrap();
    let paired = room.bot();
    let chat = paired.chat.unwrap();
    assert_eq!(paired.state, ConnectionState::Active);
    assert_eq!((chat.user_id, chat.person.as_str(), chat.member.as_str()), (CHAT, "Ani (@ani)", "pemilik"));
    assert!(!chat.can_approve && chat.is_entitled);
    assert_eq!(room.drain(1), [Report::Paired]);
}

#[test]
fn another_bot_is_refused_and_another_chat_ends_the_first() {
    let room = Room::trusted();
    let second = room.ws().connect_bot(&room.at(3), &new_id(), &bot(2), "telegram/2");
    assert!(matches!(second, Err(StoreError::AlreadyConnected)));
    let (_, yes, _) = room.asked(1, 3);
    let waiting = room.queue_test(3);

    room.pair(CHAT + 1, 4);
    let chat = room.bot().chat.unwrap();
    assert_eq!((chat.user_id, chat.can_approve), (CHAT + 1, false));
    assert_eq!(room.status_of(&waiting), Delivery::Cancelled);
    assert_eq!(room.studio.count("telegram_callback_grants"), 0);
    assert!(matches!(room.ws().decide_from_chat(&room.at(5), &yes), Err(StoreError::Missing)));

    // Chat lama dipasangkan lagi: izin menyetujuinya tidak ikut kembali.
    room.pair(CHAT, 6);
    let chat = room.bot().chat.unwrap();
    assert_eq!((chat.user_id, chat.can_approve), (CHAT, false));
    assert_eq!(room.studio.count("telegram_pairings WHERE state = 'active'"), 1);
}

#[test]
fn disconnecting_ends_the_chat_its_buttons_and_its_messages() {
    let room = Room::trusted();
    let (run, yes, _) = room.asked(1, 3);
    let (queued, sending) = (room.queue_test(3), room.queue_test(3));
    room.sql(&format!("UPDATE telegram_outbox SET status='sending' WHERE id='{sending}'"));
    let link = room.bot();
    let policy = ReportPolicy { automatic: true, titles: true, daily_hour: Some(8) };
    room.ws().set_report_policy(&room.at(3), &link.id, &policy).unwrap();
    room.ws().disconnect_bot(&room.at(4), &link.id).unwrap();
    assert_eq!(room.ws().bot().unwrap(), None);
    assert_eq!(room.studio.count("telegram_callback_grants"), 0);
    assert_eq!((room.status_of(&queued), room.status_of(&sending)), (Delivery::Cancelled, Delivery::Unknown));
    assert_eq!(room.state(&run), FlowStatus::PendingApproval, "run-nya tetap menunggu di desktop");
    assert!(matches!(room.ws().decide_from_chat(&room.at(5), &yes), Err(StoreError::Missing)));
    assert!(room.request(2, 5).is_err());

    // Bot yang sama dihubungkan lagi. Chat-nya harus dipasangkan dari awal.
    assert_eq!(room.connect(1, 6).as_deref(), Some("telegram/1"));
    let again = room.bot();
    assert_eq!((again.id, again.state, again.chat), (link.id, ConnectionState::Pairing, None));
    assert_eq!(again.policy, ReportPolicy::default(), "izin laporannya juga dari awal");
}

#[test]
fn revoking_a_chat_leaves_the_bot_waiting_for_another() {
    let room = Room::trusted();
    let queued = room.queue_test(3);
    room.ws().revoke_chat(&room.at(3), &room.chat_id()).unwrap();
    let link = room.bot();
    assert_eq!((link.state, link.chat), (ConnectionState::Pairing, None));
    assert_eq!(room.status_of(&queued), Delivery::Cancelled);
    assert!(room.request(1, 4).is_err());
}

#[test]
fn a_blocked_bot_stops_until_someone_starts_it_again() {
    let room = Room::paired();
    let (link, queued) = (room.bot(), room.queue_test(2));
    assert!(room.ws().block_bot(&link.id, BlockReason::Conflict, T0 + 3).unwrap());
    assert!(
        !room.ws().block_bot(&link.id, BlockReason::Token, T0 + 3).unwrap(),
        "alasan pertama yang dicatat"
    );
    let blocked = room.bot();
    assert_eq!((blocked.state, blocked.blocked), (ConnectionState::Blocked, Some(BlockReason::Conflict)));
    assert_eq!(room.ws().next_message(T0 + 4).unwrap(), None);
    assert!(room.dispatch(&queued, &[], T0 + 4).is_err());
    assert!(room.request(1, 4).is_err());
    assert!(room.ws().pair_chat(&room.at(4), &link.id, &person(CHAT + 1), &HERE).is_err());

    room.ws().unblock_bot(&room.at(5), &link.id).unwrap();
    let back = room.bot();
    assert_eq!((back.state, back.blocked), (ConnectionState::Active, None));
    // Token baru untuk bot yang sama juga membukanya, dan chat-nya tetap terpasang.
    room.ws().block_bot(&link.id, BlockReason::Token, T0 + 6).unwrap();
    room.ws().connect_bot(&room.at(7), &new_id(), &bot(1), "telegram/baru").unwrap();
    let renewed = room.bot();
    assert_eq!((renewed.state, renewed.secret_ref.as_str()), (ConnectionState::Active, "telegram/baru"));
    assert!(renewed.chat.is_some());
}

#[test]
fn a_member_who_loses_the_role_also_loses_the_chat() {
    let room = Room::trusted();
    let admin = room.studio.member("admin", "admin");
    let queued = room.queue_test(3);
    let run = room.request(1, 3).unwrap();
    for change in ["role = 'reviewer'", "role = 'owner', active = 0"] {
        room.sql(&format!(
            "UPDATE workspace_members SET role = 'owner', active = 1 WHERE principal_id = '{}';
             UPDATE workspace_members SET {change} WHERE principal_id = '{}';",
            admin.id, room.studio.owner.id
        ));
        assert!(!room.bot().chat.unwrap().is_entitled, "{change}");
        assert_eq!(room.ws().next_message(T0 + 4).unwrap(), None);
        assert!(room.dispatch(&queued, &[], T0 + 4).is_err());
        assert!(room.handle(9, &[Report::Help], 4).is_err());
        assert!(room.request(2, 4).is_err());
        assert!(room.ws().ask_in_chat(&room.at(4), &run).is_err());
    }
}

// Update

#[test]
fn an_update_is_handled_once_and_moves_the_offset_with_its_result() {
    let room = Room::paired();
    let link = room.bot();
    assert_eq!(link.offset(T0), None, "belum pernah membaca update");
    assert!(!room.ws().knows_update(&link.id, 41).unwrap());
    room.handle(41, &[Report::Help, Report::Dropped { count: 2 }], 5).unwrap();
    assert!(room.ws().knows_update(&link.id, 41).unwrap());
    assert!(room.handle(41, &[Report::Help], 6).is_err(), "update yang sama tidak dijawab lagi");
    assert_eq!(room.drain(7), [Report::Help, Report::Dropped { count: 2 }]);

    let link = room.bot();
    assert_eq!((link.offset(T0 + 7), link.last_update_at_ms), (Some(42), Some(T0 + 5)));
    // Dari orang asing: dilewati, tidak dicatat, tidak dijawab.
    room.ws().skip_updates(&link.id, 55, T0 + 8).unwrap();
    assert_eq!(room.bot().offset(T0 + 9), Some(56));
    assert_eq!(room.studio.count("telegram_updates"), 1);
    // Letak baca tidak mundur, dan tidak dipakai lagi sesudah Telegram mungkin mengacak nomornya.
    room.ws().skip_updates(&link.id, 3, T0 + 9).unwrap();
    assert_eq!(room.bot().offset(T0 + 9), Some(56));
    assert_eq!(room.bot().offset(T0 + 9 + OFFSET_LIFE_MS), None);
    room.ws().skip_updates(&link.id, 3, T0 + 10 + OFFSET_LIFE_MS).unwrap();
    assert_eq!(room.bot().offset(T0 + 11 + OFFSET_LIFE_MS), Some(4));
}

#[test]
fn what_was_written_in_the_chat_is_not_kept() {
    let room = Room::paired();
    room.handle(1, &[Report::Refused { why: Why::UnknownCommand }], 2).unwrap();
    let kept =
        room.text("SELECT group_concat(quote(request_digest) || quote(result_ref)) FROM telegram_updates");
    assert_eq!(kept, "'d'NULL");
}

// Pesan

#[test]
fn a_message_is_sent_once_and_an_unknown_result_waits_for_a_person() {
    let room = Room::paired();
    let id = room.queue_test(2);
    let message = room.ws().next_message(T0 + 2).unwrap().unwrap();
    assert_eq!((message.id.as_str(), message.chat_id, &message.report), (id.as_str(), CHAT, &Report::Test));
    room.dispatch(&id, &[], T0 + 2).unwrap();
    assert!(room.dispatch(&id, &[], T0 + 2).is_err(), "pesan yang sedang dikirim tidak dikirim lagi");
    assert_eq!(room.ws().next_message(T0 + 3).unwrap(), None);
    room.ws().settle_message(&id, SendEnd::Unknown, T0 + 3).unwrap();
    assert_eq!(room.ws().next_message(T0 + MINUTE).unwrap(), None);
    assert_eq!(room.status_of(&id), Delivery::Unknown);
    assert!(room.ws().settle_message(&id, SendEnd::Failed, T0 + 4).is_err());

    room.ws().resend_message(&room.at(DAY), &id).unwrap();
    assert_eq!(room.drain(DAY), [Report::Test]);
    assert_eq!(room.status_of(&id), Delivery::Sent);
    assert!(matches!(room.ws().resend_message(&room.at(DAY), &id), Err(StoreError::InvalidState)));
}

#[test]
fn a_message_that_surely_did_not_leave_is_tried_again_a_few_times() {
    let room = Room::paired();
    let id = room.queue_test(1_000);
    for attempt in 1..=i64::from(MESSAGE_ATTEMPTS) {
        let now = T0 + attempt * 1_000;
        assert_eq!(room.ws().next_message(now - 1).unwrap(), None, "belum waktunya: {attempt}");
        assert_eq!(
            room.ws().next_message(now).unwrap().unwrap().attempts,
            u32::try_from(attempt).unwrap() - 1
        );
        room.dispatch(&id, &[], now).unwrap();
        room.ws().settle_message(&id, SendEnd::Later { at_ms: now + 1_000 }, now).unwrap();
    }
    assert_eq!(room.status_of(&id), Delivery::Failed);
}

#[test]
fn an_old_message_or_one_cut_off_midway_never_leaves() {
    let mut room = Room::paired();
    let (old, cut) = (room.queue_test(2), room.queue_test(3));
    room.dispatch(&cut, &[], T0 + 3).unwrap();
    room.studio.reopen();
    assert_eq!(room.ws().recover_messages(T0 + 4).unwrap(), 1);
    assert_eq!(room.status_of(&cut), Delivery::Unknown);
    assert_eq!(room.ws().next_message(T0 + 1 + MESSAGE_LIFE_MS).unwrap().unwrap().id, old);
    assert_eq!(room.ws().next_message(T0 + 2 + MESSAGE_LIFE_MS).unwrap(), None);
    assert_eq!(room.status_of(&old), Delivery::Cancelled);
}

#[test]
fn a_message_this_version_cannot_read_leaves_the_rest_usable() {
    let mut room = Room::paired();
    let (strange, usual) = (new_id(), room.queue_test(3));
    room.sql(&format!(
        "INSERT INTO telegram_outbox (id, pairing_id, dedupe_key, report_redacted_json, status, next_attempt_at_ms, \
         created_at_ms) SELECT '{strange}', pairing_id, 'asing', '{{\"kind\":\"dari_versi_lain\"}}', status, \
         next_attempt_at_ms, created_at_ms - 1 FROM telegram_outbox WHERE id = '{usual}'"
    ));
    room.studio.reopen();
    let ids: Vec<_> = room.ws().messages(50).unwrap().into_iter().map(|message| message.id).collect();
    assert!(ids.contains(&usual) && !ids.contains(&strange));
    assert!(matches!(room.ws().resend_message(&room.at(4), &strange), Err(StoreError::Missing)));
    assert_eq!(room.ws().next_message(T0 + 5).unwrap().unwrap().id, usual);
    assert_eq!(room.text(&format!("SELECT status FROM telegram_outbox WHERE id = '{strange}'")), "failed");
}

#[test]
fn automatic_reports_need_the_owner_to_turn_them_on() {
    let room = Room::paired();
    let link = room.bot();
    let daily = Report::Daily { counts: Counts::default() };
    assert!(!room.ws().queue_daily("2027-01-15", &daily, T0 + 2).unwrap());
    let policy = ReportPolicy { automatic: true, titles: false, daily_hour: Some(8) };
    room.ws().set_report_policy(&room.at(3), &link.id, &policy).unwrap();
    assert_eq!(room.bot().policy, policy);
    assert!(room.ws().queue_daily("2027-01-15", &daily, T0 + 4).unwrap());
    assert!(!room.ws().queue_daily("2027-01-15", &daily, T0 + 4).unwrap(), "satu kali sehari");
    // Dimatikan sebelum pesannya keluar.
    room.ws().set_report_policy(&room.at(5), &link.id, &ReportPolicy::default()).unwrap();
    assert_eq!(room.drain(6), []);
    let wrong = ReportPolicy { daily_hour: Some(24), ..policy };
    assert!(matches!(
        room.ws().set_report_policy(&room.at(7), &link.id, &wrong),
        Err(StoreError::InvalidSetting)
    ));
}

#[test]
fn old_records_are_removed_after_thirty_days() {
    let room = Room::trusted();
    room.handle(1, &[Report::Help], 3).unwrap();
    room.drain(3);
    room.asked(2, 4);
    room.ws().purge_telegram(T0 + HISTORY_MS).unwrap();
    assert!(room.studio.count("telegram_outbox") > 0 && room.studio.count("telegram_updates") == 1);
    assert_eq!(room.studio.count("telegram_callback_grants"), 0, "tombol yang kedaluwarsa");
    room.ws().purge_telegram(T0 + 5 + HISTORY_MS).unwrap();
    assert_eq!(room.studio.count("telegram_outbox") + room.studio.count("telegram_updates"), 0);
}

// Run dan keputusan

#[test]
fn a_run_from_the_chat_only_waits() {
    let room = Room::paired();
    let run = room.request(1, 2).unwrap();
    assert_eq!(room.request(1, 3).unwrap(), run, "update yang sama tidak membuat run kedua");
    let flow = room.ws().flow(&run).unwrap().unwrap();
    assert_eq!((flow.status, flow.origin), (FlowStatus::PendingApproval, Origin::Telegram));
    assert_eq!((flow.requested_by.as_deref(), flow.started_at_ms), (Some("pemilik"), None));
    assert_eq!(room.studio.count("approval_requests") + room.studio.count("model_calls"), 0);
    assert_eq!(room.ws().flow_case().unwrap().map(|case| case.run_id), None);

    for update in 2..=i64::try_from(WAITING_MAX).unwrap() {
        room.request(update, 4).unwrap();
    }
    assert!(matches!(room.request(99, 5), Err(StoreError::QueueFull)));
    room.ws().cancel_flow(&room.at(6), &run).unwrap();
    room.request(99, 7).unwrap();
}

#[test]
fn a_run_is_found_by_its_short_code_while_it_is_unfinished() {
    let room = Room::paired();
    let run = room.request(1, 2).unwrap();
    let code = reference(&run);
    assert_eq!(code.len(), 8);
    assert_eq!(room.ws().flow_by_reference(code).unwrap().as_deref(), Some(run.as_str()));
    assert_eq!(room.ws().flow_by_reference("00000000").unwrap(), None);
    // Kode yang kebetulan sama dengan run lain tidak menunjuk siapa pun.
    let twin = format!("kembar-{code}");
    room.sql(&format!(
        "INSERT INTO workflow_runs (id, workflow_version_id, requested_by, origin, status, plan_json, plan_digest,
           policy_version, kill_switch_epoch, created_at_ms)
         SELECT '{twin}', workflow_version_id, requested_by, origin, status, plan_json, plan_digest,
           policy_version, kill_switch_epoch, created_at_ms FROM workflow_runs WHERE id = '{run}'"
    ));
    assert_eq!(room.ws().flow_by_reference(code).unwrap(), None);
    room.ws().cancel_flow(&room.at(3), &twin).unwrap();
    assert_eq!(room.ws().flow_by_reference(code).unwrap().as_deref(), Some(run.as_str()));
    room.ws().cancel_flow(&room.at(3), &run).unwrap();
    assert_eq!(room.ws().flow_by_reference(code).unwrap(), None);
}

#[test]
fn only_a_chat_allowed_with_its_own_proof_can_approve() {
    let room = Room::paired();
    let run = room.request(1, 2).unwrap();
    assert_eq!(denied(room.ws().ask_in_chat(&room.at(2), &run)), Denied::ApproverNotAllowed);
    let late = NewProof { age_ms: 5 * MINUTE, ..HERE };
    let allow = |proof: &NewProof<'_>| room.ws().allow_chat_approval(&room.at(2), &room.chat_id(), proof);
    assert_eq!(denied(allow(&late)), Denied::PresenceRequired);
    assert!(!room.bot().chat.unwrap().can_approve);
    allow(&HERE).unwrap();
    assert!(room.bot().chat.unwrap().can_approve);

    room.ws().ask_in_chat(&room.at(3), &run).unwrap();
    let message = room.ws().next_message(T0 + 3).unwrap().unwrap();
    let Report::ApprovalRequest { reference: code, title, apps, steps, .. } = &message.report else {
        panic!()
    };
    assert_eq!((code.as_str(), title.as_str(), *steps), (reference(&run), "Baca laporan", 1));
    assert_eq!(apps, &["Editor"]);
    let (yes, _) = room.send_question(3);
    assert_eq!(room.ws().decide_from_chat(&room.at(4), &yes).unwrap(), (run.clone(), true));
    assert_eq!(room.state(&run), FlowStatus::Queued);
    let case = room.ws().flow_case().unwrap().unwrap();
    assert_eq!(case.run_id, run);
    // Keputusannya ada di jurnal yang sama dengan keputusan desktop.
    let journal = "SELECT group_concat(channel || decision || principal_id) FROM approval_decisions";
    assert_eq!(room.text(journal), format!("telegramapprove{}", room.studio.owner.id));
    assert_eq!(room.studio.count("audit_events WHERE action = 'approval.approve'"), 1);
}

#[test]
fn a_button_works_once_in_time_and_only_for_the_paired_member() {
    let room = Room::trusted();
    let other = room.studio.member("admin", "admin");
    let (run, yes, no) = room.asked(1, 3);
    let press = |after, data: &str| room.ws().decide_from_chat(&room.at(after), data);
    assert!(matches!(press(4, "tebakan"), Err(StoreError::Missing)));
    let stranger = Actor { principal_id: &other.id, ..room.at(4) };
    assert!(matches!(room.ws().decide_from_chat(&stranger, &yes), Err(StoreError::Missing)));
    assert_eq!(room.state(&run), FlowStatus::PendingApproval);

    assert_eq!(press(5, &no).unwrap(), (run.clone(), false));
    assert_eq!(room.state(&run), FlowStatus::Cancelled);
    for data in [&no, &yes] {
        assert!(press(6, data).is_err(), "keputusannya sudah diambil");
    }
    assert_eq!(room.studio.count("approval_decisions"), 1);

    let (late, yes, _) = room.asked(2, 10);
    assert_eq!(denied(press(10 + 5 * MINUTE, &yes)), Denied::ApprovalExpired);
    assert_eq!(room.state(&late), FlowStatus::PendingApproval, "bisa ditanyakan lagi");

    // Pertanyaan baru mematikan tombol di pesan lama.
    room.ws().ask_in_chat(&room.at(20 * MINUTE), &late).unwrap();
    let (first, _) = room.send_question(20 * MINUTE);
    room.ws().ask_in_chat(&room.at(20 * MINUTE + 1), &late).unwrap();
    let (second, _) = room.send_question(20 * MINUTE + 1);
    assert!(press(20 * MINUTE + 2, &first).is_err());
    room.ws().forbid_chat_approval(&room.at(20 * MINUTE + 3), &room.chat_id()).unwrap();
    assert!(press(20 * MINUTE + 4, &second).is_err(), "izinnya sudah dicabut");
    assert_eq!(room.state(&late), FlowStatus::PendingApproval);
}

#[test]
fn a_decision_belongs_to_the_session_that_asked() {
    let room = Room::trusted();
    let (run, yes, _) = room.asked(1, 3);
    let later = Actor { session_id: "s-2", ..room.at(4) };
    assert_eq!(denied(room.ws().decide_from_chat(&later, &yes)), Denied::SessionChanged);
    assert_eq!(room.state(&run), FlowStatus::PendingApproval);
}

#[test]
fn a_run_that_writes_is_never_asked_in_the_chat() {
    let mut room = Room::trusted();
    let step = room.plan.steps[0].clone();
    let field = control(ControlKind::TextField, "Judul");
    let write = Action::SetText { control: field, value: "NILAI".into() };
    room.plan.steps.push(Step { action: write, ..step });
    let run = room.request(1, 3).unwrap();
    assert_eq!(denied(room.ws().ask_in_chat(&room.at(3), &run)), Denied::PresenceRequired);
    assert_eq!(room.studio.count("approval_requests") + room.studio.count("telegram_callback_grants"), 0);
    assert_eq!(room.ws().next_message(T0 + 3).unwrap(), None);
    assert_eq!(room.ws().flow(&run).unwrap().unwrap().steps[0].status, StepStatus::Pending);
}

/// Orang yang sedang membaca persetujuannya di komputer tidak diganggu dari chat, tetapi ia boleh mengambil alih.
#[test]
fn the_desktop_answer_wins_over_the_chat() {
    let room = Room::trusted();
    let run = room.request(1, 3).unwrap();
    let ask = room.ws().ask_approval(&room.at(3), &run).unwrap();
    assert!(matches!(room.ws().ask_in_chat(&room.at(4), &run), Err(StoreError::InvalidState)));
    let verdict = Verdict {
        approval_id: &ask.id,
        plan_digest: ask.plan_digest,
        scope_digest: ask.scope_digest,
        approve: false,
    };
    room.ws().decide(&room.at(5), &verdict, None).unwrap();

    let (run, yes, _) = room.asked(2, 6);
    room.ws().ask_approval(&room.at(7), &run).unwrap();
    assert!(room.ws().decide_from_chat(&room.at(8), &yes).is_err());
    assert_eq!(room.state(&run), FlowStatus::PendingApproval);
}

#[test]
fn a_question_is_not_sent_or_repeated_once_it_is_answered() {
    let room = Room::trusted();
    let run = room.request(1, 3).unwrap();
    room.ws().ask_in_chat(&room.at(3), &run).unwrap();
    room.ws().cancel_flow(&room.at(4), &run).unwrap();
    assert_eq!(room.ws().next_message(T0 + 5).unwrap(), None);

    let run = room.request(2, 6).unwrap();
    room.ws().ask_in_chat(&room.at(6), &run).unwrap();
    let message = room.ws().next_message(T0 + 6).unwrap().unwrap();
    assert!(room.ws().dispatch_message(&message, &[], T0 + 6).is_err(), "pertanyaan tanpa tombol");
    let (data, no) = (new_id(), new_id());
    let half = [Button { data: &data, does: Does::Approve }];
    assert!(room.ws().dispatch_message(&message, &half, T0 + 6).is_err(), "tanpa tombol tolak");
    let buttons = [half[0], Button { data: &no, does: Does::Reject }];
    room.ws().dispatch_message(&message, &buttons, T0 + 6).unwrap();
    assert!(room.text("SELECT max(opaque_id_digest) FROM telegram_callback_grants").len() == 64);
    assert_eq!(room.studio.count(&format!("telegram_callback_grants WHERE opaque_id_digest = '{data}'")), 0);
    room.ws().settle_message(&message.id, SendEnd::Unknown, T0 + 7).unwrap();
    assert!(matches!(room.ws().resend_message(&room.at(8), &message.id), Err(StoreError::InvalidState)));
    let plain = room.queue_test(9);
    assert!(room.dispatch(&plain, &buttons, T0 + 9).is_err(), "tombol di pesan biasa");
}

// Isi laporan

#[test]
fn the_counts_are_read_from_the_work_that_exists() {
    let room = Room::paired();
    let studio = &room.studio;
    let (done, open) =
        (studio.task(TITLE, Template::General, &[]), studio.task("B", Template::Checklist, &[]));
    studio.start(&done, 10);
    studio.work(20, Some((1_200, 50)));
    room.request(1, 30).unwrap();
    let counts = room.ws().report_counts(T0 + 40).unwrap();
    let expected =
        Counts { waiting_tasks: 1, in_review: 1, waiting_runs: 1, tokens: 1_250, ..Counts::default() };
    assert_eq!(counts, expected);
    assert_eq!(room.ws().report_counts(T0 + 20 + DAY).unwrap().tokens, 0);
    let tasks = room.ws().open_tasks(1).unwrap();
    assert_eq!(
        tasks.iter().map(|task| (task.status, task.title.as_str())).collect::<Vec<_>>(),
        [(TaskStatus::Review, TITLE)]
    );
    let version = studio.seen(&open).version;
    room.ws().archive_task(&room.at(50), &open, version, &[]).unwrap();
    assert_eq!(room.ws().open_tasks(10).unwrap().len(), 1);
}

/// Ringkasan menyebut run yang selesai, yang gagal, dan yang harus dipastikan. Yang tertahan karena kunci bukan
/// kegagalan, dan yang lebih lama dari sehari tidak ikut.
#[test]
fn the_counts_say_how_yesterdays_runs_ended() {
    let room = Room::paired();
    let ended = |status: &str, code: Option<&str>, at: i64| {
        let run = room.request(at, 30).unwrap();
        let sql = "UPDATE workflow_runs SET status = ?2, error_code = ?3, finished_at_ms = ?4 WHERE id = ?1";
        room.ws().connection().execute(sql, (&run, status, code, T0 + at)).unwrap();
    };
    ended("succeeded", None, 40);
    ended("succeeded", None, 41);
    ended("failed", Some("app_gone"), 42);
    ended("blocked", Some("paused"), 43);
    ended("blocked", Some("stopped"), 44);
    ended("needs_confirmation", None, 45);
    let counts = room.ws().report_counts(T0 + 50).unwrap();
    assert_eq!((counts.finished_runs, counts.failed_runs, counts.unsure_runs), (2, 1, 1));
    let later = room.ws().report_counts(T0 + 50 + DAY).unwrap();
    assert_eq!((later.finished_runs, later.failed_runs, later.unsure_runs), (0, 0, 1));
}
