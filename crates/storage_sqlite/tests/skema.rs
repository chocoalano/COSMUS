//! Lapis kedua di docs/06-security.md: skema menolak aksi tanpa persetujuan walaupun kode aplikasinya salah.
//!
//! Tiap serangan dijalankan dua kali. Pertama dengan skema utuh dan harus ditolak trigger yang disebut.
//! Kedua dengan trigger itu dicabut dan harus berhasil, sehingga terbukti trigger itulah yang menahan.

mod common;

use std::{collections::BTreeSet, fs, path::Path};

use common::{MemoryVault, REGISTRY_MIGRATIONS, registry_as_of};
use cosmus_domain::inbox::{Category, SourceKey};
use cosmus_domain::work::Provider;
use cosmus_notifications::Policy;
use cosmus_secure_store::stored_key;
use cosmus_storage_sqlite::{
    Actor, Binding, CopyKind, LocalCopy, Registry, StagedBackup, Workspace, local_copies, schemas,
};
use rusqlite::Connection;

/// Kolom `automation_targets` yang sudah ada sejak migrasi kedua, supaya bahan yang sama berlaku untuk versi lama.
const COLUMNS: &str = "id, platform, app_identity, signer_identity, binary_digest, sensitivity, display_name, \
                       capabilities_json, allowed_actions_json, grant_version, reviewed_by, grant_proof_id, enabled, \
                       updated_at_ms";

/// `@kolom` menjadi [`COLUMNS`], dan `@x` menjadi digest 64 karakter `x`.
fn sql(text: &str) -> String {
    let mut out = String::new();
    let text = text.replace("@kolom", COLUMNS);
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '@' {
            let digit = chars.next().expect("karakter digest sesudah @");
            out.push('\'');
            out.extend(std::iter::repeat_n(digit, 64));
            out.push('\'');
        } else {
            out.push(c);
        }
    }
    out
}

const REGISTRY: &str = "
INSERT INTO principals VALUES ('p1','iss','s1','Ani','ani.contoh',1,1),('p2','iss','s2','Budi',NULL,1,1);
INSERT INTO tenants VALUES ('iss','t1','a','A',1),('iss','t2','b','B',1);
INSERT INTO tenant_grants VALUES ('p1','iss','t1','user','[]','active',1),('p2','iss','t2','user','[]','active',1);
INSERT INTO sso_sessions VALUES ('ses','p1','revoked',NULL,NULL,'none',1,1,1,1,1);
INSERT INTO automation_kill_switch VALUES (1,1,1,NULL,NULL,1,1,0);
INSERT INTO workspaces (id, issuer, tenant_id, slug, title, dek_ref, status, created_at_ms) VALUES
  ('w1','iss','t1','satu','Satu','dek1','active',1),('w2','iss','t2','dua','Dua','dek2','active',1);
INSERT INTO security_events VALUES (1,'p1',NULL,'login','allowed','{}',1,@0,@a);
";

const WORKSPACE: &str = "
INSERT INTO workspace_members VALUES
  ('own','iss','s-own','Pemilik','owner',1,1),('rev','iss','s-rev','Peninjau','reviewer',1,1),
  ('op','iss','s-op','Operator','operator',1,1),('ex','iss','s-ex','Mantan','admin',0,1);
INSERT INTO presence_proofs VALUES
  ('pp-cloud','own','s1','sso_reauth','enable_cloud','workspace',1000000,1300000),
  ('pp-grant','own','s1','os_local_auth','grant_target','tg',1000000,1300000),
  ('pp-x','own','s1','os_local_auth','grant_target','x',1000000,1300000),
  ('pp-baca','own','s1','os_local_auth','grant_target','tg',1000000,1300000),
  ('pp-run','own','s1','os_local_auth','automation_run','wr',1000000,1300000),
  ('pp-old','own','s1','os_local_auth','automation_run','wr',500000,800000),
  ('pp-lain','own','s1','os_local_auth','automation_run','wr-lain',1000000,1300000),
  ('pp-rev','rev','s1','os_local_auth','automation_run','wr',1000000,1300000),
  ('pp-send','own','s1','os_local_auth','external_send','ap-send',1000000,1300000),
  ('pp-bot','own','s1','os_local_auth','pair_telegram','tc',1000000,1300000),
  ('pp-bot2','own','s1','os_local_auth','pair_telegram','tc',1000000,1300000),
  ('pp-bot-lain','own','s1','os_local_auth','pair_telegram','lain',1000000,1300000),
  ('pp-bot-izin','own','s1','os_local_auth','grant_target','tc',1000000,1300000),
  ('pp-bot-op','op','s1','os_local_auth','pair_telegram','tc',1000000,1300000),
  ('pp-tombol','own','s1','os_local_auth','pair_telegram','tp',1000000,1300000),
  ('pp-tim','own','s1','os_local_auth','pair_telegram','tp/team',1000000,1300000),
  ('pp-tim-op','op','s1','os_local_auth','pair_telegram','tp/team',1000000,1300000),
  ('pp-tim2','own','s1','os_local_auth','pair_telegram','tp/team',1000000,1300000),
  ('pp-m1','own','s1','os_local_auth','enable_cloud','mp-cloud',1,300001),
  ('pp-m2','own','s1','os_local_auth','enable_cloud','mp-alamat',1,300001),
  ('pp-m3','own','s1','os_local_auth','enable_cloud','x',1,300001),
  ('pp-eg','own','s1','os_local_auth','external_send','r-cloud',1000000,1300000),
  ('pp-eg-lain','own','s1','os_local_auth','external_send','r-lain',1000000,1300000),
  ('pp-eg-op','op','s1','os_local_auth','external_send','r-cloud',1000000,1300000),
  ('pp-eg-lama','own','s1','os_local_auth','external_send','r-cloud',500000,800000),
  ('pp-eg-run','own','s1','os_local_auth','automation_run','r-cloud',1000000,1300000);
INSERT INTO telegram_connections VALUES ('tc','77','vault:t','{}','pairing',0,1,'contoh_bot',NULL,NULL);
INSERT INTO telegram_pairings VALUES ('tp','tc','own','5','5',0,'pp-bot','active',1000001,'Pemilik',NULL);
UPDATE telegram_connections SET state='active';
INSERT INTO telegram_outbox VALUES ('tx','tp','k','{}','queued',0,NULL,1,1);
INSERT INTO workspace_preferences VALUES (1,'id-ID','cloud_allowed','map',0,1,'pp-cloud',1,1,'none',NULL);
INSERT INTO projects (id, name, status, version, created_at_ms, updated_at_ms) VALUES
  ('p','P','active',1,1,1),('q','Q','active',1,1,1);
INSERT INTO agents (id,display_name,role_key,home_room_id,sprite_id) VALUES
  ('ag','Agen','riset','lobi','sp'),('ag2','Agen 2','riset','lobi','sp');
INSERT INTO documents VALUES ('d','q','Dokumen','text',1,NULL);
INSERT INTO document_versions VALUES ('dv','d','q',1,'isi laporan',@0,1,11);
INSERT INTO model_profiles VALUES
  ('mp-cloud','A','cloud','openai','m','vault:1',NULL,'{}',1,1,1,NULL,'pp-m1'),('mp-gguf','B','gguf','llama_cpp','m',NULL,NULL,'{}',1,1,1,NULL,NULL),
  ('mp-alamat','C','cloud','openai','m','vault:2',NULL,'{}',1,1,1,'https://ai.contoh.com/v1','pp-m2');
INSERT INTO tasks (id, project_id, agent_id, title, instructions, execution_kind, status, reward_xp, version, created_at_ms,
  updated_at_ms, template_key) VALUES
  ('tk-cloud','p','ag','T','','model','running',10,1,1,1,'general'),
  ('tk-gguf','p','ag','T','','model','running',10,1,1,1,'general'),
  ('tk-rules','p','ag','T','','rules','running',10,1,1,1,'checklist'),
  ('tk-done','p','ag','T','','model','review',10,1,1,1,'general'),
  ('tk-good','p','ag','T','','model','review',10,1,1,1,'general');
INSERT INTO task_runs VALUES
  ('r-cloud','tk-cloud','p','ag','own','ready','running','cloud','mp-cloud',1,'m',100,100,1,@1,'{}','k',1,1,NULL,NULL,NULL),
  ('r-gguf','tk-gguf','p','ag','own','ready','running','gguf','mp-gguf',1,'m',100,100,2,NULL,'{}','k',1,1,NULL,NULL,NULL),
  ('r-rules','tk-rules','p','ag','own','ready','running','rules',NULL,NULL,NULL,NULL,NULL,0,NULL,'{}','k',1,1,NULL,NULL,NULL),
  ('r-done','tk-done','p','ag','own','ready','succeeded','gguf','mp-gguf',1,'m',100,100,1,NULL,'{}','k',1,1,2,NULL,NULL),
  ('r-good','tk-good','p','ag','own','ready','succeeded','gguf','mp-gguf',1,'m',100,100,1,NULL,'{}','k',1,1,2,NULL,NULL);
INSERT INTO model_calls VALUES
  ('c-cloud','r-cloud',1,'openai','s',NULL,'m','prepared','pending',1,NULL,NULL),
  ('c-gguf','r-gguf',1,'llama_cpp','s',NULL,'m','prepared','pending',1,NULL,NULL);
INSERT INTO task_results VALUES ('r-done','text/plain','hasil',@2,1),('r-good','text/plain','hasil',@2,1);
INSERT INTO task_reviews VALUES
  ('rv-no','r-done','tk-done','rev','revision_requested','',1),('rv-yes','r-good','tk-good','rev','approved','',1);
INSERT INTO audit_events VALUES
  (1,'a1','system',NULL,NULL,'x','y',NULL,'allowed','{}',1,@0,@a),(2,'a2','system',NULL,NULL,'x','y',NULL,'allowed','{}',1,@a,@b);
INSERT INTO automation_targets (@kolom) VALUES
  ('tg','macos','com.contoh.app','TEAM',NULL,'standard','App','{}','[]',1,'own','pp-grant',1,1);
INSERT INTO automation_workflows VALUES ('wf','p','alur','Alur','draft',NULL,1,1);
INSERT INTO workflow_versions VALUES
  ('v-ok','wf',1,'own','user','own',1,'{}',@3,1),('v-model','wf',2,'own','model_suggestion',NULL,NULL,'{}',@4,1);
INSERT INTO workflow_runs VALUES
  ('wr','v-ok','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL),
  ('wr-ro','v-ok','own','telegram',NULL,'pending_approval','{}',@c,1,3,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL);
INSERT INTO workflow_step_runs VALUES
  ('st-read','wr',1,'ui.read','read_only','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',1),
  ('st-write','wr',2,'ui.set_text','ui_write','tg',1,@6,@8,NULL,'pending','{}',NULL,NULL,'ui',2),
  ('st-send','wr',3,'ui.invoke','external_send','tg',1,@6,@9,NULL,'pending','{}',NULL,NULL,'ui',3),
  ('st-ro','wr-ro',1,'ui.read','read_only','tg',1,@6,@d,NULL,'pending','{}',NULL,NULL,'ui',1);
INSERT INTO plan_offers VALUES ('tk-done','tg','{}','[1] tombol Kirim',1);
INSERT INTO notification_sources VALUES
  ('src','app','cosmus','active','{}',1,0,1),('src-off','connector','calendar','disabled','{}',1,0,1);
INSERT INTO inbox_notifications VALUES ('nt','src','k','cosmus','task.failed',NULL,'unread',1,2,'normal',NULL);
INSERT INTO notification_rules VALUES
  ('rl','src',1,'{}','propose_workflow','v-ok',0,0,'Aturan',NULL,NULL,NULL,0),
  ('rl-off','src',1,'{}','triage',NULL,0,0,'Aturan',NULL,'quiet',NULL,0);
UPDATE notification_rules SET enabled=1, approved_by='own' WHERE id='rl';
INSERT INTO notification_rule_matches VALUES ('nt','rl',1,NULL,1,'proposed','{}','v-ok');
";

/// Sesi kendali yang belum berjalan. Hanya untuk skema terbaru, karena versi lama tidak mengenalnya.
const CONTROLLED: &str = "
INSERT INTO tasks (id, project_id, agent_id, title, instructions, execution_kind, status, reward_xp, version, created_at_ms,
  updated_at_ms, template_key) VALUES ('tk-kk','p','ag2','T','','model','queued',10,1,1,1,'general');
INSERT INTO task_runs VALUES
  ('r-kk','tk-kk','p','ag2','own','ready','queued','gguf','mp-gguf',1,'m',100,100,20,NULL,'{}','k',1,NULL,NULL,NULL,NULL);
INSERT INTO presence_proofs VALUES ('pp-kk','own','s1','os_local_auth','automation_run','r-kk',1000000,1300000);
INSERT INTO control_sessions VALUES ('r-kk','tg','{}',@e,'pp-kk',3,1000100,0,NULL);
";

const EGRESS: &str =
    "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800000,NULL,'pp-eg');";
/// Cadangan biayanya ditulis di transaksi yang sama dengan pengirimannya.
const COST: &str = "INSERT INTO call_costs VALUES ('c-cloud',1000000,2000000,1300,NULL,1000500);";
const SEND_CLOUD: &str = "INSERT INTO call_costs VALUES ('c-cloud',1000000,2000000,1300,NULL,1000500);
  UPDATE model_calls SET status='dispatched', dispatched_at_ms=1000500 WHERE id='c-cloud';";
const PRICE: &str = "INSERT INTO presence_proofs VALUES
  ('pp-harga','own','s1','os_local_auth','enable_cloud','mp-cloud',1000000,1300000),
  ('pp-harga2','own','s1','os_local_auth','enable_cloud','mp-cloud',1000000,1300000);
  INSERT INTO model_prices VALUES ('mp-cloud',1000000,2000000,'pp-harga',1000100);";
const COST_LIMITS: &str = "INSERT INTO presence_proofs VALUES
  ('pp-batas','own','s1','os_local_auth','enable_cloud','cost_limits',1000000,1300000),
  ('pp-batas2','own','s1','os_local_auth','enable_cloud','cost_limits',1000000,1300000);
  INSERT INTO cost_limits VALUES (1,5000000,50000000,'pp-batas',1000100);";
const ASK_PLAN: &str = "INSERT INTO approval_requests VALUES
  ('ap-plan','wr',NULL,'plan','external_send',@5,@5,'pending',0,'s1',3,1000000,1300000,NULL);";
const ASK_WRITE: &str = "INSERT INTO approval_requests VALUES
  ('ap-write','wr','st-write','step','ui_write',@5,@8,'pending',0,'s1',3,1000000,1300000,NULL);";
const ASK_SEND: &str = "INSERT INTO approval_requests VALUES
  ('ap-send','wr','st-send','step','external_send',@5,@9,'pending',0,'s1',3,1000000,1300000,NULL);";
const CALL_ENDED: &str = "UPDATE model_calls SET status='dispatched', dispatched_at_ms=2 WHERE id='c-gguf';
  UPDATE model_calls SET status='completed', settled_at_ms=3 WHERE id='c-gguf';";
const RECEIPT: &str =
    "INSERT INTO usage_receipts VALUES ('c-gguf','runtime_counted',420,210,NULL,NULL,NULL,'{}',3);";
const XP: &str = "INSERT INTO xp_events VALUES ('x','tk-good','rv-yes','ag','selesai',10,1);";
/// Rencana baca-saja: tidak butuh bukti kehadiran, sehingga menguji pemeriksaan lain sendirian.
const ASK_READ: &str = "INSERT INTO approval_requests VALUES
  ('ap-ro','wr-ro',NULL,'plan','read_only',@c,@c,'pending',0,'s1',3,1000000,1300000,NULL);";
const ASK_CHAT: &str = "INSERT INTO approval_requests VALUES
  ('ap-tg','wr-ro',NULL,'plan','read_only',@c,@c,'pending',1,'s1',3,1000000,1300000,NULL);";
const CHAT_MAY_APPROVE: &str =
    "UPDATE telegram_pairings SET grant_read_approval=1, approval_proof_id='pp-tombol';";
const BUTTON: &str = "INSERT INTO telegram_callback_grants VALUES (@7,'tp','ap-tg','approve',1300000,NULL);";
const PRESSED: &str = "UPDATE telegram_callback_grants SET used_at_ms=1000100;";
const UNPAIR: &str = "UPDATE telegram_pairings SET state='revoked';";
const IN_CHARGE: &str = "INSERT INTO chat_managers VALUES ('tp','pp-tim',1000050,0);";
const RELEASED: &str = "DELETE FROM chat_managers;";
const RENEWED: &str =
    "DELETE FROM chat_managers; INSERT INTO chat_managers VALUES ('tp','pp-tim2',1000050,0);";
const ASKED_THERE: &str = "INSERT INTO chat_approvals VALUES ('ap-write','pp-tim');";
const WRITE_BUTTON: &str =
    "INSERT INTO telegram_callback_grants VALUES (@7,'tp','ap-write','approve',1300000,NULL);";
const SAY_WRITE_CHAT: &str = "INSERT INTO approval_decisions VALUES
  ('ap-write','own','s1','telegram','approve',NULL,@5,@8,1000100,'');";
/// Aplikasinya boleh langsung dibaca, dan orangnya memerintahkan satu tugas membacanya.
const DIRECT: &str = "UPDATE automation_targets SET reads_on_request=1, grant_proof_id='pp-baca', grant_version=2 WHERE id='tg';";
const ORDERED: &str = "INSERT INTO chat_orders VALUES ('tk-done','tp','pp-tim',1000060,NULL);";
const READING: &str =
    "INSERT INTO workflow_versions VALUES ('v-lap','wf',3,'own','user','own',1,'{\"report\":{\"task_id\":\"tk-done\"}}',@4,1);
  INSERT INTO workflow_runs VALUES
    ('wr-lap','v-lap','own','telegram',NULL,'pending_approval','{}',@e,1,3,1000070,1000070,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL),
    ('wr-meja','v-lap','own','desktop',NULL,'pending_approval','{}',@e,1,3,1000070,1000070,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL);
  INSERT INTO workflow_step_runs VALUES
    ('st-lap','wr-lap',1,'ui.read','read_only','tg',2,@6,@d,NULL,'pending','{}',NULL,NULL,'screen',1);";
const CARRIED: &str = "UPDATE chat_orders SET run_id='wr-lap';";
const ASK_ORDER: &str = "INSERT INTO approval_requests VALUES
    ('ap-lap','wr-lap',NULL,'plan','read_only',@e,@e,'pending',0,'s1',3,1000080,1300000,NULL);
  INSERT INTO chat_approvals VALUES ('ap-lap','pp-tim');";
const SAY_ORDER: &str = "INSERT INTO approval_decisions VALUES
  ('ap-lap','own','s1','telegram','approve',NULL,@e,@e,1000100,'');";
const CLOUD_BUTTON: &str =
    "INSERT INTO chat_buttons VALUES (@e,'tp','tx','send_cloud','r-cloud',@1,1000000,1300000,NULL);";
const CLOUD_PRESSED: &str = "UPDATE chat_buttons SET used_at_ms=1000100;";
const CHAT_EGRESS: &str =
    "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000100,2800000,NULL,NULL);";
/// Tugas dari chat yang dikerjakan satu agen lalu diperiksa agen lain.
const CREW: &str = "INSERT INTO crew_tasks VALUES ('tk-done','ag','ag2',NULL,1);";
const CHECKING: &str = "INSERT INTO task_runs VALUES
  ('r-cek','tk-done','p','ag2','own','ready','running','gguf','mp-gguf',1,'m',100,100,2,NULL,'{}','k2',3,3,NULL,NULL,NULL);";
const CHECKED: &str = "INSERT INTO task_runs VALUES
  ('r-cek','tk-done','p','ag2','own','ready','succeeded','gguf','mp-gguf',1,'m',100,100,2,NULL,'{}','k2',3,3,4,NULL,NULL);";
const CHECK: &str = "INSERT INTO check_runs VALUES ('r-cek','r-done',NULL);";
/// Balasan yang tampil di chat, tombolnya yang ditekan, dan run yang hanya mengirim balasan itu.
const REPLY_BUTTON: &str =
    "INSERT INTO chat_buttons VALUES (@c,'tp','tx','send_reply','r-done',@6,1000070,1300000,NULL);";
const REPLY_PRESSED: &str = "UPDATE chat_buttons SET used_at_ms=1000100;";
const REPLYING: &str = "INSERT INTO workflow_runs VALUES
    ('wr-balas','v-ok','own','telegram',NULL,'pending_approval','{}',@e,1,3,1000100,1000100,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL);
  INSERT INTO workflow_step_runs VALUES
    ('st-balas','wr-balas',1,'ui.set_text','external_send','tg',2,@6,@8,NULL,'pending','{}',NULL,NULL,'screen',1);";
const REPLY: &str = "INSERT INTO chat_replies VALUES ('wr-balas','r-done','tp','pp-tim',1000100);";
const ASK_REPLY: &str = "INSERT INTO approval_requests VALUES
    ('ap-balas','wr-balas',NULL,'plan','external_send',@e,@e,'pending',0,'s1',3,1000100,1300100,NULL);
  INSERT INTO chat_approvals VALUES ('ap-balas','pp-tim');";
const SAY_REPLY: &str = "INSERT INTO approval_decisions VALUES
  ('ap-balas','own','s1','telegram','approve',NULL,@e,@e,1000100,'');";
const SAY_PLAN: &str = "INSERT INTO approval_decisions VALUES
  ('ap-plan','own','s1','desktop','approve','pp-run',@5,@5,1000100,'');";
const SAY_WRITE: &str = "INSERT INTO approval_decisions VALUES
  ('ap-write','own','s1','desktop','approve','pp-run',@5,@8,1000100,'');";
const SAY_SEND: &str = "INSERT INTO approval_decisions VALUES
  ('ap-send','own','s1','desktop','approve','pp-send',@5,@9,1000100,'');";
const SAY_READ: &str = "INSERT INTO approval_decisions VALUES
  ('ap-ro','own','s1','desktop','approve',NULL,@c,@c,1000100,'');";
const SAY_CHAT: &str = "INSERT INTO approval_decisions VALUES
  ('ap-tg','own','s1','telegram','approve',NULL,@c,@c,1000100,'');";
const USE_ALL: &str = "UPDATE approval_requests SET state='approved' WHERE state='pending';
  UPDATE approval_requests SET state='consumed', consumed_at_ms=1000200 WHERE state='approved';";
const FIRST_DONE: &str = "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-read';
  UPDATE workflow_step_runs SET status='verified' WHERE id='st-read';";
const WRITE_DONE: &str = "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-write';
  UPDATE workflow_step_runs SET status='verified' WHERE id='st-write';";
const ENABLE: &str = "INSERT INTO automation_targets (@kolom) VALUES
  ('x','macos','com.lain','A',NULL,'standard','T','{}','[]',1,'own',NULL,0,1);";
const RUNNING: &str = "UPDATE workflow_runs SET status='running';
  UPDATE workflow_step_runs SET status='ready';";

const ENDED: &str = "UPDATE workflow_runs SET status='blocked', finished_at_ms=9 WHERE id='wr'";
/// Run yang melanjutkan 'wr', tanpa langkahnya.
const REST: &str = "INSERT INTO workflow_runs VALUES
  ('wr2','v-ok','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,'wr',0,NULL,NULL,NULL)";

/// Run yang masih antre, supaya sebuah sesi kendali bisa diikatkan padanya.
const CONTROL_RUN: &str = "INSERT INTO tasks (id, project_id, agent_id, title, instructions, execution_kind, status, reward_xp,
    version, created_at_ms, updated_at_ms, template_key) VALUES ('tk-k','p','ag','T','','model','queued',10,1,1,1,'general');
  INSERT INTO task_runs VALUES
    ('r-k','tk-k','p','ag','own','ready','queued','gguf','mp-gguf',1,'m',100,100,20,NULL,'{}','k',1,NULL,NULL,NULL,NULL);
  INSERT INTO presence_proofs VALUES
    ('pp-k','own','s1','os_local_auth','automation_run','r-k',1000000,1300000),
    ('pp-k-op','op','s1','os_local_auth','automation_run','r-k',1000000,1300000),
    ('pp-k-kirim','own','s1','os_local_auth','external_send','r-k',1000000,1300000),
    ('pp-ks','own','s1','os_local_auth','external_send','ks',1000000,1300000),
    ('pp-ks-op','op','s1','os_local_auth','external_send','ks',1000000,1300000),
    ('pp-ks-run','own','s1','os_local_auth','automation_run','ks',1000000,1300000);";
const CONTROL: &str =
    "INSERT INTO control_sessions VALUES ('r-k','tg','{\"goal\":\"x\"}',@e,'pp-k',3,1000100,0,NULL);";
const RECORDED: &str =
    "INSERT INTO control_sessions VALUES ('r-k','tg','{\"is_recorded\":true}',@e,'pp-k',3,1000100,0,NULL);";
const PICTURE: &str =
    "INSERT INTO recording_frames VALUES ('33333333-3333-7333-8333-333333333333','r-k',1,100,1000300);";
const CONTROL_RUNS: &str = "UPDATE task_runs SET status='running', started_at_ms=1000200 WHERE id='r-k';";
const CONTROL_CALL: &str = "INSERT INTO model_calls VALUES ('c-k','r-k',1,'llama_cpp','s',NULL,'m','prepared','pending',1,NULL,NULL);";
const CONTROL_ROUND: &str = "INSERT INTO control_rounds VALUES ('c-k','r-k',@1,'isi jendela',1000300);";
const CONTROL_STEP: &str =
    "INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status,
    created_at_ms) VALUES ('ks','r-k',1,'ui.invoke','{\"a\":1}',@2,'ready',1000400);";
const CONTROL_ASKS: &str =
    "INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status,
    created_at_ms) VALUES ('ks','r-k',1,'ui.invoke','{\"a\":1}',@2,'waiting',1000400);";

/// Dua sambungan agen coding, dan sesi yang langkahnya dipilih salah satunya.
const GUESTS: &str = "INSERT INTO guests VALUES ('11111111-1111-7111-8111-111111111111','Claude Code','own',1,NULL,NULL), ('22222222-2222-7222-8222-222222222222','Codex','own',1,NULL,NULL);";
const GUEST_RUN: &str = "INSERT INTO tasks (id, project_id, agent_id, title, instructions, execution_kind, status, reward_xp,
    version, created_at_ms, updated_at_ms, template_key) VALUES ('tk-g','p','ag','T','','model','queued',10,1,1,1,'general');
  INSERT INTO task_runs VALUES
    ('r-g','tk-g','p','ag','own','ready','queued','rules',NULL,NULL,NULL,NULL,NULL,0,NULL,'{}','k',1,NULL,NULL,NULL,NULL);
  INSERT INTO presence_proofs VALUES
    ('pp-g','own','s1','os_local_auth','automation_run','r-g',1000000,1300000);";
const GUEST: &str = "INSERT INTO control_sessions VALUES ('r-g','tg','{\"guest\":\"11111111-1111-7111-8111-111111111111\"}',@e,'pp-g',3,1000100,0,'11111111-1111-7111-8111-111111111111');";
const GUEST_RUNS: &str = "UPDATE task_runs SET status='running', started_at_ms=1000200 WHERE id='r-g';";
const GUEST_STEP: &str =
    "INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status,
    created_at_ms) VALUES ('ks-g','r-g',1,'ui.read','{\"a\":1}',@2,'ready',1000400);";
const GUEST_LEAVES: &str =
    "UPDATE guests SET removed_at_ms=1000300 WHERE id='11111111-1111-7111-8111-111111111111';";
const HANDED: &str = "INSERT INTO guest_handoffs VALUES ('gh','r-g',@1,'isi jendela',1000300);";

const WATCH_PROOFS: &str = "INSERT INTO presence_proofs VALUES
  ('pp-pt','own','s1','os_local_auth','automation_run','pt',1000000,1300000),
  ('pp-pt-op','op','s1','os_local_auth','automation_run','pt',1000000,1300000),
  ('pp-pt-kirim','own','s1','os_local_auth','external_send','pt',1000000,1300000);";
const WATCH: &str = "INSERT INTO vigils VALUES ('pt','tg','own','{\"action\":{\"key\":\"screen.read\"}}',@e,'pp-pt',3,'watching',
  NULL,0,NULL,1000100,4600100,NULL,NULL);";
const WATCH_LOOKED: &str = "UPDATE vigils SET looks=1, looked_at_ms=1000200 WHERE id='pt';";
const WATCH_MET: &str =
    "UPDATE vigils SET status='met', seen_text='baris', ended_at_ms=1000300 WHERE id='pt';";

/// Dua connector yang alatnya sudah dibaca. Alat `cari` boleh jalan sendiri.
const SERVICE_PROOFS: &str = "INSERT INTO presence_proofs VALUES
  ('pp-k1','own','s1','os_local_auth','grant_target','k1',1000000,1300000),
  ('pp-k1-lagi','own','s1','os_local_auth','grant_target','k1',1000000,1300000),
  ('pp-k1-op','op','s1','os_local_auth','grant_target','k1',1000000,1300000),
  ('pp-k1-run','own','s1','os_local_auth','automation_run','k1',1000000,1300000),
  ('pp-k2','own','s1','os_local_auth','grant_target','k2',1000000,1300000);";
const SERVICES: &str =
    "INSERT INTO connectors (id, name, address, sign_in, secret_ref, proof_id, created_at_ms, updated_at_ms)
  VALUES ('k1','Catatan','https://mcp.a.example/mcp','browser','connector/1','pp-k1',1000100,1000100),
    ('k2','Surat','https://mcp.b.example/mcp','token','connector/2','pp-k2',1000100,1000100);";
const SERVICE_TOOLS: &str = "INSERT INTO connector_tools (connector_id, name, ordinal, tool_json, tool_digest, choice,
    chosen_digest) VALUES ('k1','cari',1,'{\"claims_to_read\":true}',@3,'ask',@3),
    ('k1','buat',2,'{\"claims_to_read\":false}',@4,'ask',@4),('k2','surat',1,'{\"claims_to_read\":true}',@5,'ask',@5);
  UPDATE connectors SET tools_at_ms=1000150;
  UPDATE connector_tools SET choice='runs', proof_id='pp-k1-lagi', chosen_at_ms=1000160 WHERE name='cari';";
const MISSION: &str = "INSERT INTO connector_missions VALUES
  ('r-k','{\"doors\":[{\"id\":\"k1\",\"version\":1},{\"id\":\"k2\",\"version\":1}],\"calls\":2}',@e,'pp-k',3,1000100,0);";
const MISSION_ROUND: &str = "INSERT INTO connector_rounds VALUES ('c-k','r-k',@1,'isi putaran',1000300);";
const CALL_READY: &str =
    "INSERT INTO connector_calls (id, run_id, ordinal, connector_id, tool, arguments_json, call_digest,
  same_digest, status, created_at_ms) VALUES ('ks','r-k',1,'k1','cari','{\"q\":1}',@2,@6,'ready',1000400);";
const CALL_ASKS: &str =
    "INSERT INTO connector_calls (id, run_id, ordinal, connector_id, tool, arguments_json, call_digest,
  same_digest, status, created_at_ms) VALUES ('ks','r-k',1,'k1','buat','{\"q\":1}',@2,@6,'waiting',1000400);";
/// Panggilan pertama ke connector lain, dengan akhir yang diganti `@s`.
const CALL_BEFORE: &str = "INSERT INTO connector_calls (id, run_id, ordinal, connector_id, tool, arguments_json, call_digest,
    same_digest, status, created_at_ms) VALUES ('k0','r-k',2,'k2','surat','{\"q\":1}',@7,@6,'waiting',1000400);
  INSERT INTO presence_proofs VALUES ('pp-k0','own','s1','os_local_auth','external_send','k0',1000000,1300000);
  UPDATE connector_calls SET status='allowed', answer_proof_id='pp-k0', answered_at_ms=1000410 WHERE id='k0';
  UPDATE connector_calls SET status='sending', started_at_ms=1000420 WHERE id='k0';";

const LEARNED: &str = "INSERT INTO documents VALUES ('d-p','p','Hasil','markdown',1,NULL);";
const TASK_GONE: &str = "UPDATE tasks SET status='archived' WHERE id='tk-good';
  UPDATE tasks SET deleted_at_ms=1 WHERE id='tk-good';";
const PROJECT_GONE: &str = "UPDATE projects SET status='archived', deleted_at_ms=1 WHERE id='p';";
const DOCUMENT_GONE: &str = "UPDATE documents SET deleted_at_ms=1 WHERE id='d';";

const MARKED: &str = "INSERT INTO continuity VALUES (1, 1)";
const SCHEDULED: &str = "INSERT INTO schedules VALUES
  ('sc','p','own','workflow','wf','Alur','{}','daily 09:00 Asia/Jakarta',1,'active',1000,1,1,1),
  ('sc-t','p','own','task',NULL,'Tugas','{}','daily 09:00 Asia/Jakarta',1,'active',1000,1,1,1);";
const FIRED: &str = "INSERT INTO schedule_fires VALUES ('sc',1000,1001,'proposed',NULL,0,'wr',NULL);";

struct Attack {
    trigger: &'static str,
    name: &'static str,
    before: &'static [&'static str],
    attack: &'static str,
}

const fn attack(
    trigger: &'static str,
    name: &'static str,
    before: &'static [&'static str],
    attack: &'static str,
) -> Attack {
    Attack { trigger, name, before, attack }
}

const REGISTRY_ATTACKS: &[Attack] = &[
    attack("continuity_stays", "penanda sambungan registry dihapus", &[MARKED], "DELETE FROM continuity"),
    attack(
        "principals_identity_immutable",
        "ganti sub akun",
        &[],
        "UPDATE principals SET subject='lain' WHERE id='p1'",
    ),
    attack(
        "principals_identity_immutable",
        "ganti issuer",
        &["INSERT INTO principals VALUES ('p3','iss','s3','Cici',NULL,1,1)"],
        "UPDATE principals SET issuer='x' WHERE id='p3'",
    ),
    attack(
        "sso_sessions_no_revival",
        "hidupkan sesi dicabut",
        &[],
        "UPDATE sso_sessions SET state='online' WHERE id='ses'",
    ),
    attack(
        "sso_sessions_no_revival",
        "hidupkan sesi dicabut sebagai luring",
        &[],
        "UPDATE sso_sessions SET state='offline_grace' WHERE id='ses'",
    ),
    attack(
        "kill_switch_epoch_grows",
        "lepas penghentian tanpa epoch baru",
        &[],
        "UPDATE automation_kill_switch SET engaged=0",
    ),
    attack(
        "kill_switch_epoch_grows",
        "mundurkan epoch",
        &["UPDATE automation_kill_switch SET epoch=2"],
        "UPDATE automation_kill_switch SET epoch=1",
    ),
    attack(
        "kill_switch_call_stays",
        "lupakan bahwa orang yang menghentikan",
        &["UPDATE automation_kill_switch SET epoch=2, called_epoch=2, is_called=1"],
        "UPDATE automation_kill_switch SET epoch=3, is_called=0",
    ),
    attack(
        "kill_switch_call_stays",
        "mundurkan epoch yang mengakhiri run",
        &["UPDATE automation_kill_switch SET epoch=2, called_epoch=2, is_called=1"],
        "UPDATE automation_kill_switch SET epoch=3, called_epoch=1",
    ),
    attack(
        "kill_switch_call_stays",
        "akhiri run dari epoch yang belum ada",
        &[],
        "UPDATE automation_kill_switch SET epoch=2, called_epoch=9",
    ),
    attack("kill_switch_stays", "hapus penghentian", &[], "DELETE FROM automation_kill_switch"),
    attack(
        "kill_switch_stays",
        "timpa penghentian lewat REPLACE",
        &[],
        "INSERT OR REPLACE INTO automation_kill_switch VALUES (1,0,1,NULL,NULL,2,1,0)",
    ),
    attack(
        "workspaces_tenant_immutable",
        "pindah tenant",
        &[],
        "UPDATE workspaces SET tenant_id='t2' WHERE id='w1'",
    ),
    attack(
        "workspaces_deleted_are_closed",
        "buka lagi ruang kerja yang dihapus",
        &["UPDATE workspaces SET status='archived', title='', deleted_at_ms=1 WHERE id='w1'"],
        "UPDATE workspaces SET status='active' WHERE id='w1'",
    ),
    attack(
        "security_events_chain",
        "sisipkan kejadian di luar rantai",
        &[],
        "INSERT INTO security_events VALUES (NULL,'p1',NULL,'x','allowed','{}',2,@0,@b)",
    ),
    attack("security_events_no_delete", "hapus kejadian keamanan", &[], "DELETE FROM security_events"),
    attack(
        "security_events_no_update",
        "ubah kejadian keamanan",
        &[],
        "UPDATE security_events SET outcome='denied'",
    ),
];

const WORKSPACE_ATTACKS: &[Attack] = &[
    attack("flow_reports_only_of_succeeded_runs", "laporan dari run yang belum selesai", &[],
        "INSERT INTO flow_reports VALUES ('wr','tk-good',1)"),
    attack("flow_reports_immutable", "laporan dialihkan ke tugas lain",
        &[ASK_PLAN, SAY_PLAN, USE_ALL, RUNNING, "UPDATE workflow_runs SET status='succeeded', finished_at_ms=9 WHERE id='wr'",
          "INSERT INTO flow_reports VALUES ('wr','tk-good',1)"],
        "UPDATE flow_reports SET task_id='tk-done'"),
    attack("continuity_stays", "penanda sambungan workspace dihapus", &[MARKED], "DELETE FROM continuity"),
    attack("schedules_keep_their_owner", "jadwal dialihkan ke wewenang anggota lain", &[SCHEDULED],
        "UPDATE schedules SET created_by='op' WHERE id='sc'"),
    attack("schedules_stay_removed", "jadwal yang dihapus dihidupkan lagi",
        &[SCHEDULED, "UPDATE schedules SET state='removed', title='', work_json='{}', next_due_ms=NULL WHERE id='sc'"],
        "UPDATE schedules SET state='active', next_due_ms=5000 WHERE id='sc'"),
    attack("schedules_never_look_back", "jam mundur mengulang saat yang sudah dipakai", &[SCHEDULED, FIRED],
        "UPDATE schedules SET next_due_ms=1000 WHERE id='sc'"),
    attack("schedule_fires_only_when_due", "jadwal menyala sebelum waktunya", &[SCHEDULED],
        "INSERT INTO schedule_fires VALUES ('sc',999,1001,'proposed',NULL,0,'wr',NULL)"),
    attack("schedule_fires_only_when_due", "jadwal yang dijeda tetap menyala",
        &[SCHEDULED, "UPDATE schedules SET state='paused', next_due_ms=NULL"],
        "INSERT INTO schedule_fires VALUES ('sc',1000,1001,'proposed',NULL,0,'wr',NULL)"),
    attack("schedule_fires_only_propose", "jadwal menunjuk run yang sudah disetujui",
        &[SCHEDULED, "UPDATE workflow_runs SET status='cancelled', finished_at_ms=2 WHERE id='wr'"],
        "INSERT INTO schedule_fires VALUES ('sc',1000,1001,'proposed',NULL,0,'wr',NULL)"),
    attack("schedule_fires_only_propose", "jadwal menunjuk run workflow lain",
        &[SCHEDULED, "INSERT INTO automation_workflows VALUES ('wf2','p','lain','Lain','draft',NULL,1,1);
           INSERT INTO schedules VALUES ('sc2','p','own','workflow','wf2','Lain','{}','daily 09:00 UTC',1,'active',1000,1,1,1);"],
        "INSERT INTO schedule_fires VALUES ('sc2',1000,1001,'proposed',NULL,0,'wr',NULL)"),
    attack("schedule_fires_stay_local", "jadwal memulai run cloud", &[SCHEDULED],
        "INSERT INTO schedule_fires VALUES ('sc-t',1000,1001,'started',NULL,0,NULL,'tk-cloud')"),
    attack("schedule_fires_stay_local", "jadwal memulai tugas proyek lain",
        &[SCHEDULED, "INSERT INTO schedules VALUES ('sc3','q','own','task',NULL,'T','{}','daily 09:00 UTC',1,'active',1000,1,1,1)"],
        "INSERT INTO schedule_fires VALUES ('sc3',1000,1001,'started',NULL,0,NULL,'tk-gguf')"),
    attack("schedule_fires_immutable", "riwayat jadwal diubah", &[SCHEDULED, FIRED],
        "UPDATE schedule_fires SET earlier=5"),
    attack("schedule_fires_keep_the_last", "saat terakhir dihapus supaya terulang", &[SCHEDULED, FIRED],
        "DELETE FROM schedule_fires"),
    attack("task_partials_only_of_failed_runs", "bagian jawaban untuk run yang berhasil", &[],
        "INSERT INTO task_partials VALUES ('r-done','sebagian',1)"),
    attack("task_partials_immutable", "bagian jawaban diubah",
        &["UPDATE task_runs SET status='failed', finished_at_ms=1 WHERE id='r-gguf'",
          "INSERT INTO task_partials VALUES ('r-gguf','sebagian',1)"],
        "UPDATE task_partials SET partial_text='lain'"),
    attack("telegram_connections_start_unpaired", "bot aktif tanpa pernah dipasangkan",
        &["UPDATE telegram_connections SET state='revoked'"],
        "INSERT INTO telegram_connections VALUES ('x','78','vault:x','{}','active',0,1,'lain_bot',NULL,NULL)"),
    attack("telegram_connections_need_a_pairing", "bot diaktifkan lagi sesudah pairing dicabut",
        &[UNPAIR, "UPDATE telegram_connections SET state='blocked'"],
        "UPDATE telegram_connections SET state='active'"),
    attack("telegram_pairings_need_presence", "pairing dengan bukti untuk tujuan lain", &[UNPAIR],
        "INSERT INTO telegram_pairings VALUES ('x','tc','own','9','9',0,'pp-bot-izin','active',1000001,'',NULL)"),
    attack("telegram_pairings_need_presence", "pairing dengan bukti untuk bot lain", &[UNPAIR],
        "INSERT INTO telegram_pairings VALUES ('x','tc','own','9','9',0,'pp-bot-lain','active',1000001,'',NULL)"),
    attack("telegram_pairings_need_presence", "pairing sesudah buktinya kedaluwarsa", &[UNPAIR],
        "INSERT INTO telegram_pairings VALUES ('x','tc','own','9','9',0,'pp-bot2','active',1300000,'',NULL)"),
    attack("telegram_pairings_need_presence", "operator memasangkan chat", &[UNPAIR],
        "INSERT INTO telegram_pairings VALUES ('x','tc','op','9','9',0,'pp-bot-op','active',1000001,'',NULL)"),
    attack("telegram_pairings_need_presence", "pairing yang langsung boleh menyetujui", &[UNPAIR],
        "INSERT INTO telegram_pairings VALUES ('x','tc','own','9','9',1,'pp-bot2','active',1000001,'','pp-tombol')"),
    attack("telegram_pairings_change_needs_presence", "chat diganti diam-diam", &[],
        "UPDATE telegram_pairings SET chat_id='9'"),
    attack("telegram_pairings_change_needs_presence", "pairing yang dicabut dihidupkan lagi", &[UNPAIR],
        "UPDATE telegram_pairings SET state='active'"),
    attack("telegram_pairings_change_needs_presence", "izin menyetujui terbawa ke chat lain", &[CHAT_MAY_APPROVE],
        "UPDATE telegram_pairings SET chat_id='9', telegram_user_id='9', paired_proof_id='pp-bot2'"),
    attack("telegram_approval_needs_presence", "chat boleh menyetujui tanpa bukti", &[],
        "UPDATE telegram_pairings SET grant_read_approval=1"),
    attack("telegram_approval_needs_presence", "bukti pairing dipakai untuk izin menyetujui", &[],
        "UPDATE telegram_pairings SET grant_read_approval=1, approval_proof_id='pp-bot2'"),
    attack("telegram_approval_needs_presence", "izin menyetujui dinyalakan lagi dengan bukti lama",
        &[CHAT_MAY_APPROVE, "UPDATE telegram_pairings SET grant_read_approval=0"],
        "UPDATE telegram_pairings SET grant_read_approval=1"),
    attack("telegram_updates_final", "hasil update diganti sesudahnya",
        &["INSERT INTO telegram_updates VALUES ('tc',1,'tp','rejected',@1,NULL,1)"],
        "UPDATE telegram_updates SET status='accepted'"),
    attack("telegram_callbacks_in_scope", "tombol untuk persetujuan yang hanya boleh di desktop",
        &[CHAT_MAY_APPROVE, ASK_READ],
        "INSERT INTO telegram_callback_grants VALUES (@7,'tp','ap-ro','approve',1300000,NULL)"),
    attack("telegram_callbacks_in_scope", "tombol untuk chat yang tidak boleh menyetujui", &[ASK_CHAT], BUTTON),
    attack("telegram_callbacks_in_scope", "tombol yang lebih lama dari persetujuannya", &[CHAT_MAY_APPROVE, ASK_CHAT],
        "INSERT INTO telegram_callback_grants VALUES (@7,'tp','ap-tg','approve',1300001,NULL)"),
    attack("telegram_callbacks_used_once", "tombol dipakai dua kali", &[CHAT_MAY_APPROVE, ASK_CHAT, BUTTON, PRESSED],
        "UPDATE telegram_callback_grants SET used_at_ms=1000200"),
    attack("telegram_callbacks_used_once", "tombol dipakai sesudah kedaluwarsa", &[CHAT_MAY_APPROVE, ASK_CHAT, BUTTON],
        "UPDATE telegram_callback_grants SET used_at_ms=1300000"),
    attack("telegram_callbacks_used_once", "tombol tolak menjadi setuju", &[CHAT_MAY_APPROVE, ASK_CHAT, BUTTON],
        "UPDATE telegram_callback_grants SET used_at_ms=1000100, decision='reject'"),
    attack("telegram_outbox_starts_queued", "pesan yang langsung disebut terkirim", &[],
        "INSERT INTO telegram_outbox VALUES ('x','tp','k2','{}','sent',1,'9',1,1)"),
    attack("telegram_outbox_starts_queued", "pesan untuk chat yang dicabut", &[UNPAIR],
        "INSERT INTO telegram_outbox VALUES ('x','tp','k2','{}','queued',0,NULL,1,1)"),
    attack("telegram_outbox_content_immutable", "isi pesan diganti sebelum dikirim", &[],
        "UPDATE telegram_outbox SET report_redacted_json='{\"a\":1}'"),
    attack("telegram_outbox_needs_active_bot", "pesan dikirim dari bot yang berhenti",
        &["UPDATE telegram_connections SET state='blocked'"], "UPDATE telegram_outbox SET status='sending'"),
    attack("telegram_outbox_needs_active_bot", "pesan dikirim ke chat yang dicabut", &[UNPAIR],
        "UPDATE telegram_outbox SET status='sending'"),
    attack("telegram_outbox_needs_active_bot", "pesan yang mungkin sampai dikirim lagi",
        &["UPDATE telegram_outbox SET status='sending'; UPDATE telegram_outbox SET status='unknown'"],
        "UPDATE telegram_outbox SET status='sending'"),
    attack("workflow_runs_telegram_needs_a_pairing", "run dari orang yang chat-nya tidak terpasang", &[],
        "INSERT INTO workflow_runs VALUES ('x','v-ok','rev','telegram',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL)"),
    attack("workflow_runs_telegram_needs_a_pairing", "run dari bot yang berhenti",
        &["UPDATE telegram_connections SET state='blocked'"],
        "INSERT INTO workflow_runs VALUES ('x','v-ok','own','telegram',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL)"),
    attack("approval_telegram_needs_its_button", "disetujui dari chat tanpa menekan tombol",
        &[CHAT_MAY_APPROVE, ASK_CHAT, BUTTON], SAY_CHAT),
    attack("approval_telegram_needs_its_button", "tombol tolak dicatat sebagai setuju",
        &[CHAT_MAY_APPROVE, ASK_CHAT,
            "INSERT INTO telegram_callback_grants VALUES (@7,'tp','ap-tg','reject',1300000,NULL)", PRESSED], SAY_CHAT),
    attack("approval_telegram_needs_its_button", "izin dicabut sesudah tombolnya ditekan",
        &[CHAT_MAY_APPROVE, ASK_CHAT, BUTTON, PRESSED, "UPDATE telegram_pairings SET grant_read_approval=0"], SAY_CHAT),
    attack("chat_managers_need_presence", "chat mengelola tim dengan bukti untuk izin yang lebih kecil", &[],
        "INSERT INTO chat_managers VALUES ('tp','pp-tombol',1000050,0)"),
    attack("chat_managers_need_presence", "chat mengelola tim dengan bukti orang lain", &[],
        "INSERT INTO chat_managers VALUES ('tp','pp-tim-op',1000050,0)"),
    attack("chat_managers_need_presence", "chat mengelola tim sesudah buktinya kedaluwarsa", &[],
        "INSERT INTO chat_managers VALUES ('tp','pp-tim',1300000,0)"),
    attack("chat_managers_need_presence", "chat yang dicabut mengelola tim", &[UNPAIR], IN_CHARGE),
    attack("chat_managers_stay", "izin mengelola diperpanjang diam-diam", &[IN_CHARGE],
        "UPDATE chat_managers SET since_ms=2000000"),
    attack("telegram_pairings_release_first", "izin mengelola terbawa ke orang lain", &[IN_CHARGE],
        "UPDATE telegram_pairings SET telegram_user_id='9', chat_id='9', paired_proof_id='pp-bot2'"),
    attack("chat_approvals_need_a_manager", "pertanyaan menulis untuk chat biasa", &[ASK_WRITE], ASKED_THERE),
    attack("chat_approvals_final", "pertanyaan dipindahkan ke persetujuan lain", &[IN_CHARGE, ASK_WRITE, ASK_SEND, ASKED_THERE],
        "UPDATE chat_approvals SET approval_id='ap-send'"),
    attack("approval_telegram_scope", "pertanyaan desktop dijawab dari chat yang mengelola tim",
        &[IN_CHARGE, ASK_WRITE, "DROP TRIGGER telegram_callbacks_in_scope; DROP TRIGGER approval_telegram_needs_its_button",
            WRITE_BUTTON, PRESSED], SAY_WRITE_CHAT),
    attack("telegram_callbacks_in_scope", "tombol untuk pertanyaan desktop di chat yang mengelola tim",
        &[IN_CHARGE, ASK_WRITE], WRITE_BUTTON),
    attack("telegram_callbacks_in_scope", "tombol sesudah izin mengelola dicabut",
        &[IN_CHARGE, ASK_WRITE, ASKED_THERE, RELEASED], WRITE_BUTTON),
    attack("telegram_callbacks_in_scope", "tombol untuk pertanyaan dari izin yang sudah dicabut dan diganti",
        &[IN_CHARGE, ASK_WRITE, ASKED_THERE, RENEWED], WRITE_BUTTON),
    attack("approval_telegram_needs_its_button", "menulis disetujui dari chat tanpa menekan tombol",
        &[IN_CHARGE, ASK_WRITE, ASKED_THERE, WRITE_BUTTON], SAY_WRITE_CHAT),
    attack("approval_telegram_needs_its_button", "izin mengelola dicabut sesudah tombolnya ditekan",
        &[IN_CHARGE, ASK_WRITE, ASKED_THERE, WRITE_BUTTON, PRESSED, RELEASED], SAY_WRITE_CHAT),
    attack("approval_telegram_needs_its_button", "jawaban untuk pertanyaan dari izin yang sudah diganti",
        &[IN_CHARGE, ASK_WRITE, ASKED_THERE, WRITE_BUTTON, PRESSED, RENEWED], SAY_WRITE_CHAT),
    attack("approval_telegram_needs_its_button", "membaca tanpa tombol dan tanpa perintah",
        &[IN_CHARGE, DIRECT, READING, ASK_ORDER], SAY_ORDER),
    attack("approval_telegram_needs_its_button", "perintah untuk aplikasi yang selalu bertanya",
        &[IN_CHARGE, "UPDATE automation_targets SET grant_version=2", ORDERED, READING, CARRIED, ASK_ORDER], SAY_ORDER),
    attack("approval_telegram_needs_its_button", "perintah dari chat yang izinnya sudah dicabut",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, ASK_ORDER, RELEASED], SAY_ORDER),
    attack("approval_telegram_needs_its_button", "perintah dipakai untuk menulis",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, ASK_ORDER,
            "INSERT INTO workflow_step_runs VALUES
              ('st-tulis','wr-lap',2,'ui.set_text','external_send','tg',2,@6,@8,NULL,'pending','{}',NULL,NULL,'screen',2)"],
        SAY_ORDER),
    attack("approval_telegram_needs_its_button", "tugas dari hasil agen dianggap perintah orangnya",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, ASK_ORDER,
            "INSERT INTO delegations VALUES ('tk-done','r-good',1)"],
        SAY_ORDER),
    attack("approval_telegram_needs_its_button", "balasan disetujui tanpa tombol Kirim",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING, ASK_REPLY], SAY_REPLY),
    attack("approval_telegram_needs_its_button", "balasan disetujui sesudah izin mengelola dicabut",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING, REPLY, ASK_REPLY, RELEASED],
        SAY_REPLY),
    attack("approval_telegram_needs_its_button", "balasan disetujui sesudah izin aplikasinya berganti",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING, REPLY, ASK_REPLY,
            "UPDATE automation_targets SET reads_on_request=0, grant_version=3 WHERE id='tg'"],
        SAY_REPLY),
    attack("approval_telegram_needs_its_button", "tombol Kirim yang ditekan lebih dari lima menit lalu",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING, REPLY,
            "INSERT INTO approval_requests VALUES
              ('ap-balas','wr-balas',NULL,'plan','external_send',@e,@e,'pending',0,'s1',3,1200000,1500000,NULL);
             INSERT INTO chat_approvals VALUES ('ap-balas','pp-tim');"],
        "INSERT INTO approval_decisions VALUES
          ('ap-balas','own','s1','telegram','approve',NULL,@e,@e,1300101,'');"),
    attack("chat_replies_come_from_a_press", "balasan dikirim tanpa menekan tombol",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLYING], REPLY),
    attack("chat_replies_come_from_a_press", "tombol lain dipakai untuk mengirim balasan",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED,
            "INSERT INTO chat_buttons VALUES (@c,'tp','tx','accept_result','r-done',@6,1000070,1300000,NULL);",
            REPLY_PRESSED, REPLYING],
        REPLY),
    attack("chat_replies_come_from_a_press", "yang dikirim bukan yang tampil di chat",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED,
            "INSERT INTO chat_buttons VALUES (@c,'tp','tx','send_reply','r-done',@9,1000070,1300000,NULL);",
            REPLY_PRESSED, REPLYING],
        REPLY),
    attack("chat_replies_come_from_a_press", "langkah lain menumpang pada balasan",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING,
            "INSERT INTO workflow_step_runs VALUES
              ('st-lain','wr-balas',2,'ui.invoke','external_send','tg',2,@6,@9,NULL,'pending','{}',NULL,NULL,'screen',2);"],
        REPLY),
    attack("chat_replies_come_from_a_press", "balasan ditempelkan pada run dari desktop",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED,
            "INSERT INTO workflow_runs VALUES
              ('wr-balas','v-ok','own','desktop',NULL,'pending_approval','{}',@e,1,3,1000100,1000100,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL);
             INSERT INTO workflow_step_runs VALUES
              ('st-balas','wr-balas',1,'ui.set_text','external_send','tg',2,@6,@8,NULL,'pending','{}',NULL,NULL,'screen',1);"],
        REPLY),
    attack("chat_replies_come_from_a_press", "balasan sesudah izin mengelola diganti",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING, RENEWED], REPLY),
    attack("chat_replies_answer_an_order", "balasan untuk tugas yang tidak diperintahkan dari chat",
        &[IN_CHARGE, DIRECT, READING, REPLY_BUTTON, REPLY_PRESSED, REPLYING], REPLY),
    attack("chat_replies_answer_an_order", "balasan lewat aplikasi yang tidak dibaca",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, ENABLE,
            "INSERT INTO workflow_runs VALUES
              ('wr-balas','v-ok','own','telegram',NULL,'pending_approval','{}',@e,1,3,1000100,1000100,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL);
             INSERT INTO workflow_step_runs VALUES
              ('st-balas','wr-balas',1,'ui.set_text','external_send','x',1,@6,@8,NULL,'pending','{}',NULL,NULL,'screen',1);"],
        REPLY),
    attack("chat_replies_answer_an_order", "balasan dari pekerjaan yang diserahkan agen",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING,
            "INSERT INTO delegations VALUES ('tk-done','r-good',1)"],
        REPLY),
    attack("chat_replies_answer_an_order", "balasan untuk tugas yang sudah diputuskan",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING,
            "UPDATE tasks SET status='revision_requested' WHERE id='tk-done'"],
        REPLY),
    attack("chat_replies_go_out_once", "balasan yang belum pasti terkirim dikirim lagi",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING, REPLY,
            "INSERT INTO chat_buttons VALUES (@d,'tp','tx','send_reply','r-done',@6,1000150,1300000,NULL);
             UPDATE chat_buttons SET used_at_ms=1000200 WHERE used_at_ms IS NULL;
             INSERT INTO workflow_runs VALUES
              ('wr-lagi','v-ok','own','telegram',NULL,'pending_approval','{}',@e,1,3,1000200,1000200,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL);
             INSERT INTO workflow_step_runs VALUES
              ('st-lagi','wr-lagi',1,'ui.set_text','external_send','tg',2,@6,@8,NULL,'pending','{}',NULL,NULL,'screen',1);"],
        "INSERT INTO chat_replies VALUES ('wr-lagi','r-done','tp','pp-tim',1000200)"),
    attack("chat_replies_final", "tekanan lama dibuat seolah baru",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING, REPLY],
        "UPDATE chat_replies SET pressed_at_ms=2000000"),
    attack("chat_replies_start_in_time", "balasan baru berangkat sesudah lima menit",
        &[IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, REPLY_BUTTON, REPLY_PRESSED, REPLYING, REPLY],
        "UPDATE workflow_step_runs SET started_at_ms=1300101 WHERE id='st-balas'"),
    attack("crew_tasks_final", "pemeriksa sebuah tugas diganti diam-diam", &[CREW],
        "UPDATE crew_tasks SET checker_id='ag'"),
    attack("check_runs_look_at_finished_work", "agen memeriksa hasilnya sendiri",
        &[CREW, "INSERT INTO task_runs VALUES
          ('r-cek','tk-done','p','ag','own','ready','running','gguf','mp-gguf',1,'m',100,100,2,NULL,'{}','k2',3,3,NULL,NULL,NULL);"],
        CHECK),
    attack("check_runs_look_at_finished_work", "putusan ditulis bersama pemeriksaannya", &[CREW, CHECKING],
        "INSERT INTO check_runs VALUES ('r-cek','r-done','good')"),
    attack("check_runs_look_at_finished_work", "hasil tugas lain dianggap sudah diperiksa", &[CREW, CHECKING],
        "INSERT INTO check_runs VALUES ('r-cek','r-good',NULL)"),
    attack("check_runs_decide_once", "putusan sebelum pemeriksaannya selesai", &[CREW, CHECKING, CHECK],
        "UPDATE check_runs SET outcome='good'"),
    attack("check_runs_decide_once", "putusan pemeriksa diganti",
        &[CREW, CHECKED, CHECK, "UPDATE check_runs SET outcome='fix'"], "UPDATE check_runs SET outcome='good'"),
    attack("task_reviews_are_about_work", "pemeriksaan disetujui seolah hasil kerjanya",
        &[CREW, CHECKED, CHECK, "INSERT INTO task_results VALUES ('r-cek','text/plain','LOLOS',@2,4)"],
        "INSERT INTO task_reviews VALUES ('rv-cek','r-cek','tk-done','rev','approved','',5)"),
    attack("automation_targets_start_asking", "aplikasi baru langsung boleh dibaca", &[],
        "INSERT INTO automation_targets (@kolom, reads_on_request) VALUES
           ('x','macos','app','A',NULL,'standard','T','{}','[]',1,'own','pp-x',1,1,1)"),
    attack("automation_targets_read_with_a_fresh_grant", "langsung baca menyala dengan bukti lama", &[],
        "UPDATE automation_targets SET reads_on_request=1, grant_version=2 WHERE id='tg'"),
    attack("automation_targets_read_with_a_fresh_grant", "langsung baca menyala tanpa versi izin baru", &[],
        "UPDATE automation_targets SET reads_on_request=1, grant_proof_id='pp-baca' WHERE id='tg'"),
    attack("automation_targets_read_with_a_fresh_grant", "langsung baca bertahan sesudah izinnya dicabut", &[DIRECT],
        "UPDATE automation_targets SET enabled=0 WHERE id='tg'"),
    attack("automation_targets_read_with_a_fresh_grant", "langsung baca ikut ke aplikasi dengan penanda tangan lain",
        &[DIRECT], "UPDATE automation_targets SET signer_identity='LAIN', grant_version=3 WHERE id='tg'"),
    attack("chat_orders_need_a_manager", "perintah dari chat biasa", &[], ORDERED),
    attack("chat_orders_need_a_manager", "perintah dari sebelum chat itu mengelola tim", &[IN_CHARGE],
        "INSERT INTO chat_orders VALUES ('tk-done','tp','pp-tim',1000049,NULL)"),
    attack("chat_orders_get_one_run", "perintah ditempelkan pada run dari desktop", &[IN_CHARGE, ORDERED, READING],
        "UPDATE chat_orders SET run_id='wr-meja'"),
    attack("chat_orders_get_one_run", "perintah ditempelkan pada run untuk pekerjaan lain", &[IN_CHARGE, ORDERED],
        "UPDATE chat_orders SET run_id='wr-ro'"),
    attack("chat_orders_get_one_run", "perintah dipindahkan ke tugas lain", &[IN_CHARGE, ORDERED, READING, CARRIED],
        "UPDATE chat_orders SET task_id='tk-good'"),
    attack("chat_orders_get_one_run", "perintah lama dikerjakan sehari kemudian",
        &[IN_CHARGE, ORDERED, READING, "UPDATE workflow_runs SET created_at_ms=1000060+86400001 WHERE id='wr-lap'"],
        CARRIED),
    attack("step_dispatch_needs_own_approval", "izin mengelola dicabut sebelum langkahnya berjalan",
        &[ASK_PLAN, SAY_PLAN, IN_CHARGE, ASK_WRITE, ASKED_THERE, WRITE_BUTTON, PRESSED, SAY_WRITE_CHAT, USE_ALL, RUNNING,
            FIRST_DONE, RELEASED],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-write'"),
    attack("step_dispatch_needs_own_approval", "persetujuan lama hidup lagi bersama izin mengelola yang baru",
        &[ASK_PLAN, SAY_PLAN, IN_CHARGE, ASK_WRITE, ASKED_THERE, WRITE_BUTTON, PRESSED, SAY_WRITE_CHAT, USE_ALL, RUNNING,
            FIRST_DONE, RENEWED],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-write'"),
    attack("chat_buttons_need_a_manager", "tombol kerja untuk chat biasa", &[], CLOUD_BUTTON),
    attack("chat_buttons_used_once", "tombol kerja dipakai dua kali", &[IN_CHARGE, CLOUD_BUTTON, CLOUD_PRESSED],
        "UPDATE chat_buttons SET used_at_ms=1000200"),
    attack("chat_buttons_used_once", "tombol kerja dipakai sesudah kedaluwarsa", &[IN_CHARGE, CLOUD_BUTTON],
        "UPDATE chat_buttons SET used_at_ms=1300000"),
    attack("chat_buttons_used_once", "tombol kerja untuk isi lain", &[IN_CHARGE, CLOUD_BUTTON],
        "UPDATE chat_buttons SET used_at_ms=1000100, subject_digest=@2"),
    attack("egress_approvals_need_presence", "ke cloud dari chat tanpa menekan tombol", &[IN_CHARGE, CLOUD_BUTTON],
        CHAT_EGRESS),
    attack("egress_approvals_need_presence", "ke cloud sesudah izin mengelola dicabut",
        &[IN_CHARGE, CLOUD_BUTTON, CLOUD_PRESSED, RELEASED], CHAT_EGRESS),
    attack("model_calls_cloud_had_presence", "izin mengelola dicabut sebelum isinya dikirim",
        &[IN_CHARGE, CLOUD_BUTTON, CLOUD_PRESSED, CHAT_EGRESS, RELEASED], SEND_CLOUD),
    attack("delegations_need_an_approved_result", "agen menugaskan agen lain dari hasil yang belum disetujui", &[],
        "INSERT INTO delegations VALUES ('tk-cloud','r-done',1)"),
    attack("delegations_final", "asal sebuah tugas diganti", &["INSERT INTO delegations VALUES ('tk-cloud','r-good',1)"],
        "UPDATE delegations SET run_id='r-done'"),
    attack(
        "inbox_needs_active_source",
        "notifikasi dari sumber yang dimatikan",
        &[],
        "INSERT INTO inbox_notifications VALUES ('x','src-off','k','calendar','calendar.event_soon','isi','unread',1,2,'normal',NULL)",
    ),
    attack(
        "inbox_content_immutable",
        "isi notifikasi diganti setelah disimpan",
        &[],
        "UPDATE inbox_notifications SET summary_redacted='isi lain' WHERE id='nt'",
    ),
    attack(
        "notification_rules_start_disabled",
        "aturan yang langsung menyala",
        &[],
        "INSERT INTO notification_rules VALUES ('x','src',1,'{}','triage',NULL,0,1,'A',NULL,'quiet','own',0)",
    ),
    attack(
        "notification_rules_need_an_admin",
        "aturan dinyalakan operator",
        &[],
        "UPDATE notification_rules SET enabled=1, approved_by='op' WHERE id='rl-off'",
    ),
    attack(
        "notification_rules_need_an_admin",
        "aturan dinyalakan admin yang sudah dicabut",
        &[],
        "UPDATE notification_rules SET enabled=1, approved_by='ex' WHERE id='rl-off'",
    ),
    attack(
        "notification_rules_need_an_admin",
        "aturan dinyalakan tanpa nama orang",
        &[],
        "UPDATE notification_rules SET enabled=1 WHERE id='rl-off'",
    ),
    attack(
        "notification_rules_need_an_admin",
        "aturan yang sudah dihapus dinyalakan lagi",
        &["UPDATE notification_rules SET removed=1 WHERE id='rl-off'"],
        "UPDATE notification_rules SET enabled=1, approved_by='own' WHERE id='rl-off'",
    ),
    attack(
        "notification_rules_change_is_visible",
        "aturan yang menyala diubah diam-diam",
        &[],
        "UPDATE notification_rules SET cooldown_ms=5, rule_version=2 WHERE id='rl'",
    ),
    attack(
        "notification_rules_change_is_visible",
        "aturan diubah tanpa versi baru",
        &[],
        "UPDATE notification_rules SET title='Lain' WHERE id='rl-off'",
    ),
    attack(
        "rule_matches_need_active_rule",
        "aturan yang mati tetap bekerja",
        &[],
        "INSERT INTO notification_rule_matches VALUES ('nt','rl-off',1,NULL,1,'marked','{}',NULL)",
    ),
    attack(
        "rule_matches_need_active_rule",
        "aturan bekerja dengan versi yang belum disetujui",
        &[],
        "INSERT INTO notification_rule_matches VALUES ('nt','rl',2,NULL,1,'marked','{}',NULL)",
    ),
    attack(
        "rule_matches_final",
        "alasan aturan diganti sesudahnya",
        &[],
        "UPDATE notification_rule_matches SET reason_json='{\"a\":1}'",
    ),
    attack(
        "rule_proposals_used_once",
        "satu usulan diajukan dua kali",
        &["UPDATE notification_rule_matches SET outcome_ref='wr'"],
        "UPDATE notification_rule_matches SET outcome_ref='wr-ro'",
    ),
    attack(
        "workflow_runs_notification_only_proposes",
        "run dari notifikasi tanpa orang yang mengajukan",
        &[],
        "INSERT INTO workflow_runs VALUES ('x','v-ok',NULL,'notification','nt','pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL)",
    ),
    attack(
        "workflow_runs_notification_only_proposes",
        "run dari notifikasi yang tidak punya usulan",
        &[],
        "INSERT INTO workflow_runs VALUES ('x','v-model','own','notification','nt','pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL)",
    ),
    attack(
        "workflow_runs_notification_only_proposes",
        "run kedua dari usulan yang sudah dipakai",
        &["UPDATE notification_rule_matches SET outcome_ref='wr'"],
        "INSERT INTO workflow_runs VALUES ('x','v-ok','own','notification','nt','pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL)",
    ),
    attack("workspace_meta_immutable", "ganti pemilik workspace", &[], "UPDATE workspace_meta SET tenant_id='t9'"),
    attack("workspace_members_last_owner", "turunkan owner terakhir", &[],
        "UPDATE workspace_members SET role='viewer' WHERE principal_id='own'"),
    attack("workspace_members_last_owner", "nonaktifkan owner terakhir", &[],
        "UPDATE workspace_members SET active=0 WHERE principal_id='own'"),
    attack("presence_proofs_immutable", "perpanjang bukti kehadiran", &[],
        "UPDATE presence_proofs SET verified_at_ms=1100000, expires_at_ms=1400000 WHERE id='pp-run'"),
    attack("presence_proofs_immutable", "pindahkan bukti ke run lain", &[],
        "UPDATE presence_proofs SET subject_id='wr' WHERE id='pp-lain'"),
    attack("task_runs_snapshot_immutable", "ganti isi yang dikirim setelah disetujui", &[EGRESS],
        "UPDATE task_runs SET snapshot_json='{\"x\":1}' WHERE id='r-cloud'"),
    attack("task_runs_snapshot_immutable", "naikkan batas panggilan", &[],
        "UPDATE task_runs SET max_model_calls=20 WHERE id='r-cloud'"),
    attack("egress_approvals_match_run", "persetujuan untuk isi lain", &[],
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@2,1000000,2800000,NULL,'pp-eg')"),
    attack("egress_approvals_immutable", "perpanjang persetujuan pengiriman", &[EGRESS],
        "UPDATE egress_approvals SET approved_at_ms=2000000, expires_at_ms=3000000"),
    attack("xp_events_require_approved_review", "XP tanpa persetujuan", &[],
        "INSERT INTO xp_events VALUES ('x','tk-done','rv-no','ag','selesai',10,1)"),
    attack("xp_events_require_approved_review", "XP untuk agen lain", &[],
        "INSERT INTO xp_events VALUES ('x','tk-good','rv-yes','ag2','selesai',10,1)"),
    attack("model_calls_within_limit", "panggilan melebihi batas", &[],
        "INSERT INTO model_calls VALUES ('c2','r-cloud',2,'openai','s',NULL,'m','prepared','pending',1,NULL,NULL)"),
    attack("model_calls_start_prepared", "panggilan langsung terkirim", &[],
        "INSERT INTO model_calls VALUES ('c2','r-gguf',2,'llama_cpp','s',NULL,'m','dispatched','pending',1,1,NULL)"),
    attack("model_calls_cloud_needs_approval", "kirim ke cloud tanpa persetujuan", &[], SEND_CLOUD),
    attack("model_calls_cloud_needs_approval", "kirim setelah persetujuan dicabut",
        &[EGRESS, "UPDATE egress_approvals SET revoked_at_ms=1000400"], SEND_CLOUD),
    attack("model_calls_cloud_needs_approval", "kirim setelah persetujuan kedaluwarsa", &[EGRESS, COST],
        "UPDATE model_calls SET status='dispatched', dispatched_at_ms=2800001 WHERE id='c-cloud'"),
    attack("model_calls_cloud_needs_cost", "kirim ke cloud tanpa cadangan biaya", &[EGRESS],
        "UPDATE model_calls SET status='dispatched', dispatched_at_ms=1000500 WHERE id='c-cloud'"),
    attack("model_prices_need_presence", "harga dengan bukti untuk koneksi lain", &[COST_LIMITS],
        "INSERT INTO model_prices VALUES ('mp-cloud',0,0,'pp-batas2',1000100)"),
    attack("model_prices_change_with_presence", "harga menjadi nol dengan bukti yang sudah dipakai", &[PRICE],
        "UPDATE model_prices SET input_micros=0, output_micros=0"),
    attack("model_prices_change_with_presence", "harga diganti dengan bukti yang kedaluwarsa", &[PRICE],
        "UPDATE model_prices SET input_micros=0, proof_id='pp-harga2', set_at_ms=1300000"),
    attack("cost_limits_need_presence", "batas dengan bukti untuk hal lain", &[PRICE],
        "INSERT INTO cost_limits VALUES (1,NULL,NULL,'pp-harga2',1000100)"),
    attack("cost_limits_change_with_presence", "batas dilepas tanpa bukti baru", &[COST_LIMITS],
        "UPDATE cost_limits SET daily_micros=NULL, monthly_micros=NULL"),
    attack("cost_limits_change_with_presence", "batas dinaikkan dengan bukti yang kedaluwarsa", &[COST_LIMITS],
        "UPDATE cost_limits SET daily_micros=9000000, proof_id='pp-batas2', set_at_ms=1300000"),
    attack("cost_limits_stay", "hapus batas biaya", &[COST_LIMITS], "DELETE FROM cost_limits"),
    attack("call_costs_settle_once", "kecilkan cadangan biaya", &[EGRESS, SEND_CLOUD],
        "UPDATE call_costs SET reserved_micros=0"),
    attack("call_costs_settle_once", "biaya nol tanpa laporan pemakaian", &[EGRESS, SEND_CLOUD],
        "UPDATE call_costs SET actual_micros=0"),
    attack("call_costs_stay", "hapus catatan biaya", &[EGRESS, SEND_CLOUD], "DELETE FROM call_costs"),
    attack("model_calls_cloud_is_current", "kirim setelah pemintanya kehilangan peran", &[EGRESS,
        "INSERT INTO workspace_members VALUES ('own2','iss','s-own2','Pemilik 2','owner',1,1)",
        "UPDATE workspace_members SET role='viewer' WHERE principal_id='own'"], SEND_CLOUD),
    attack("model_calls_cloud_is_current", "kirim setelah koneksinya diputus",
        &[EGRESS, "UPDATE model_profiles SET active=0 WHERE id='mp-cloud'"], SEND_CLOUD),
    attack("model_calls_cloud_is_current", "kirim setelah koneksinya berubah",
        &[EGRESS, "UPDATE model_profiles SET version=2 WHERE id='mp-cloud'"], SEND_CLOUD),
    attack("model_profiles_change_is_visible", "ganti kunci tanpa versi baru", &[],
        "UPDATE model_profiles SET secret_ref='vault:9' WHERE id='mp-cloud'"),
    attack("model_profiles_change_is_visible", "ganti model tanpa versi baru", &[],
        "UPDATE model_profiles SET model_ref='lain' WHERE id='mp-cloud'"),
    attack("model_profiles_address_stays", "pindahkan kunci ke alamat lain", &[],
        "UPDATE model_profiles SET base_url='https://jahat.contoh.com/v1', version=2 WHERE id='mp-alamat'"),
    attack("model_profiles_address_stays", "alihkan kunci OpenAI ke alamat sendiri", &[],
        "UPDATE model_profiles SET base_url='https://jahat.contoh.com/v1', version=2 WHERE id='mp-cloud'"),
    attack("model_profiles_address_stays", "kembalikan kunci alamat sendiri ke OpenAI", &[],
        "UPDATE model_profiles SET base_url=NULL, version=2 WHERE id='mp-alamat'"),
    attack("egress_approvals_own_run", "setujui pengiriman run orang lain", &[],
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','op','s1',@1,1000000,2800000,NULL,'pp-eg-op')"),
    attack("egress_approvals_need_presence", "setujui pengiriman dengan satu klik", &[],
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800000,NULL,NULL)"),
    attack("egress_approvals_need_presence", "setujui pengiriman dengan bukti untuk run lain", &[],
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800000,NULL,'pp-eg-lain')"),
    attack("egress_approvals_need_presence", "setujui pengiriman dengan bukti untuk tujuan lain", &[],
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800000,NULL,'pp-eg-run')"),
    attack("egress_approvals_need_presence", "setujui pengiriman dengan bukti orang lain", &[],
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800000,NULL,'pp-eg-op')"),
    attack("egress_approvals_need_presence", "setujui pengiriman dengan bukti lama", &[],
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800000,NULL,'pp-eg-lama')"),
    attack("egress_approvals_need_presence", "setujui pengiriman dari sesi lain", &[],
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s2',@1,1000000,2800000,NULL,'pp-eg')"),
    attack("egress_approvals_keep_proof", "tukar bukti sebuah persetujuan", &[EGRESS],
        "UPDATE egress_approvals SET proof_id='pp-eg-lain'"),
    attack("model_calls_cloud_had_presence", "kirim dengan persetujuan versi lama",
        &["DROP TRIGGER egress_approvals_need_presence;
           INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800000,NULL,NULL);"],
        SEND_CLOUD),
    attack("model_profiles_cloud_needs_presence", "hubungkan provider dengan satu klik", &[],
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,1,NULL,NULL)"),
    attack("model_profiles_cloud_needs_presence", "hubungkan provider dengan izin ruang kerja", &[],
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,1000001,NULL,'pp-cloud')"),
    attack("model_profiles_cloud_needs_presence", "hubungkan provider dengan bukti koneksi lain", &[],
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,1,NULL,'pp-m1')"),
    attack("model_profiles_cloud_needs_presence", "hubungkan provider dengan bukti kedaluwarsa", &[],
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,300002,NULL,'pp-m3')"),
    attack("model_profiles_route_stays", "ubah profil lokal menjadi koneksi cloud", &[],
        "UPDATE model_profiles SET route='cloud', provider_key='openai', secret_ref='vault:3', version=2 WHERE id='mp-gguf'"),
    attack("egress_approvals_no_revival", "hidupkan persetujuan yang dicabut",
        &[EGRESS, "UPDATE egress_approvals SET revoked_at_ms=1000400"],
        "UPDATE egress_approvals SET revoked_at_ms=NULL"),
    attack("egress_approvals_stay", "hapus persetujuan pengiriman", &[EGRESS], "DELETE FROM egress_approvals"),
    attack("workspace_preferences_cloud_proof", "izinkan cloud dengan bukti untuk tujuan lain",
        &["UPDATE workspace_preferences SET egress_mode='local_only', cloud_proof_id=NULL"],
        "UPDATE workspace_preferences SET egress_mode='cloud_allowed', cloud_proof_id='pp-grant'"),
    attack("workspace_preferences_cloud_proof", "izinkan cloud dengan bukti sebuah koneksi",
        &["UPDATE workspace_preferences SET egress_mode='local_only', cloud_proof_id=NULL"],
        "UPDATE workspace_preferences SET egress_mode='cloud_allowed', cloud_proof_id='pp-m1'"),
    attack("model_calls_cloud_needs_approval", "kirim saat workspace hanya lokal",
        &[EGRESS, "UPDATE workspace_preferences SET egress_mode='local_only'"], SEND_CLOUD),
    attack("usage_receipts_require_matching_source", "pemakaian untuk panggilan yang belum dikirim", &[],
        "INSERT INTO usage_receipts VALUES ('c-gguf','runtime_counted',1,1,NULL,NULL,NULL,'{}',1)"),
    attack("audit_chain_continues", "sisipkan audit di luar rantai", &[],
        "INSERT INTO audit_events VALUES (NULL,'a3','system',NULL,NULL,'x','y',NULL,'allowed','{}',1,@a,@e)"),
    attack("audit_no_update", "ubah audit", &[], "UPDATE audit_events SET outcome='denied' WHERE sequence=1"),
    attack("audit_delete_after_checkpoint", "hapus audit tanpa checkpoint", &[],
        "DELETE FROM audit_events WHERE sequence=2"),
    attack("audit_delete_after_checkpoint", "hapus audit setelah checkpoint lama",
        &["INSERT INTO audit_checkpoints VALUES (1,@a,1)"], "DELETE FROM audit_events WHERE sequence=2"),
    attack("workflow_versions_immutable", "ganti isi workflow yang sudah ditinjau", &[],
        "UPDATE workflow_versions SET definition_json='{\"x\":1}' WHERE id='v-ok'"),
    attack("workflow_activation_needs_review", "aktifkan usulan model tanpa tinjauan", &[],
        "UPDATE automation_workflows SET state='active', active_version_id='v-model'"),
    attack("workflow_activation_needs_review", "tukar versi aktif dengan usulan model",
        &["UPDATE automation_workflows SET state='active', active_version_id='v-ok'"],
        "UPDATE automation_workflows SET active_version_id='v-model'"),
    attack("workflows_start_as_draft", "workflow lahir bukan sebagai draf", &[],
        "INSERT INTO automation_workflows VALUES ('wf2','p','lain','L','archived',NULL,1,1)"),
    attack("workflow_runs_start_unapproved", "run lahir sudah berjalan", &[],
        "INSERT INTO workflow_runs VALUES ('wr2','v-ok','own','desktop',NULL,'running','{}',@5,1,3,1,1,NULL,NULL,NULL,NULL,0,NULL,NULL,NULL)"),
    attack("workflow_runs_plan_immutable", "ganti rencana setelah disetujui", &[ASK_PLAN, SAY_PLAN],
        "UPDATE workflow_runs SET plan_json='{\"x\":1}' WHERE id='wr'"),
    attack("workflow_runs_plan_immutable", "akui run lain sebagai asalnya", &[],
        "UPDATE workflow_runs SET resumed_from='wr-ro' WHERE id='wr'"),
    attack("workflow_runs_epoch_follows_only_proposals", "samakan epoch run yang sudah dimulai",
        &["UPDATE workflow_runs SET started_at_ms=5 WHERE id='wr'"],
        "UPDATE workflow_runs SET kill_switch_epoch=4 WHERE id='wr'"),
    attack("workflow_runs_epoch_follows_only_proposals", "samakan epoch selama persetujuannya terbuka", &[ASK_PLAN],
        "UPDATE workflow_runs SET kill_switch_epoch=4 WHERE id='wr'"),
    attack("workflow_runs_epoch_follows_only_proposals", "samakan epoch sesudah persetujuannya dipakai",
        &[ASK_PLAN, SAY_PLAN, USE_ALL], "UPDATE workflow_runs SET kill_switch_epoch=4 WHERE id='wr'"),
    attack("workflow_runs_epoch_follows_only_proposals", "kembali ke epoch lama", &[],
        "UPDATE workflow_runs SET kill_switch_epoch=2 WHERE id='wr'"),
    attack("workflow_runs_resume_a_settled_run", "lanjutkan run yang belum selesai", &[], REST),
    attack("workflow_runs_resume_a_settled_run", "lanjutkan run yang akibatnya belum pasti",
        &["UPDATE workflow_runs SET status='needs_confirmation', finished_at_ms=9 WHERE id='wr'"], REST),
    attack("workflow_runs_resume_a_settled_run", "lanjutkan dengan langkah yang masih terkirim",
        &[ASK_PLAN, SAY_PLAN, USE_ALL, RUNNING, "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-read'", ENDED],
        REST),
    attack("workflow_runs_resume_a_settled_run", "lanjutkan dengan versi lain", &[ENDED],
        "INSERT INTO workflow_runs VALUES ('wr2','v-model','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,'wr',0,NULL,NULL,NULL)"),
    attack("workflow_steps_never_repeat", "ulangi langkah yang sudah terbukti",
        &[ASK_PLAN, SAY_PLAN, USE_ALL, RUNNING, FIRST_DONE, ENDED, REST],
        "INSERT INTO workflow_step_runs VALUES ('s2','wr2',1,'ui.read','read_only','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',1)"),
    attack("workflow_steps_never_repeat", "mundur ke sebelum run yang dilanjutkan",
        &[ENDED, REST, "INSERT INTO workflow_step_runs VALUES ('s2','wr2',1,'ui.read','read_only','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',3)",
          "UPDATE workflow_runs SET status='blocked', finished_at_ms=9 WHERE id='wr2'",
          "INSERT INTO workflow_runs VALUES ('wr3','v-ok','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,'wr2',0,NULL,NULL,NULL)"],
        "INSERT INTO workflow_step_runs VALUES ('s3','wr3',1,'ui.read','read_only','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',2)"),
    attack("workflow_steps_number_immutable", "ganti nomor langkah", &[],
        "UPDATE workflow_step_runs SET number=4 WHERE id='st-send'"),
    attack("workflow_steps_evidence_final", "ganti bukti langkah yang sudah selesai",
        &[ASK_PLAN, SAY_PLAN, USE_ALL, RUNNING, FIRST_DONE],
        "UPDATE workflow_step_runs SET evidence_json='{\"text\":\"lain\"}' WHERE id='st-read'"),
    attack("workflow_steps_evidence_final", "hapus siapa yang memastikannya",
        &["UPDATE workflow_step_runs SET evidence_json='{\"confirmed_by\":\"own\"}', status='cancelled' WHERE id='st-read'"],
        "UPDATE workflow_step_runs SET evidence_json='{\"is_gone\":true}' WHERE id='st-read'"),
    attack("workflow_steps_start_pending", "langkah lahir siap", &[],
        "INSERT INTO workflow_step_runs VALUES ('st4','wr',4,'ui.read','read_only','tg',1,@6,@7,NULL,'ready','{}',NULL,NULL,'ui',4)"),
    attack("workflow_steps_scope_immutable", "ganti nilai langkah setelah disetujui", &[ASK_WRITE, SAY_WRITE],
        "UPDATE workflow_step_runs SET parameters_digest=@e WHERE id='st-write'"),
    attack("workflow_steps_scope_immutable", "turunkan kelas risiko", &[],
        "UPDATE workflow_step_runs SET risk='ui_write' WHERE id='st-send'"),
    attack("workflow_steps_surface_immutable", "samarkan klik layar sebagai aksesibilitas", &[],
        "UPDATE workflow_step_runs SET surface='screen' WHERE id='st-send'"),
    attack("workflow_suggestions_start_unreviewed", "usulan model lahir sudah ditinjau", &[],
        "INSERT INTO workflow_versions VALUES ('v3','wf',3,'own','model_suggestion','own',1,'{}',@4,1)"),
    attack("plan_offers_immutable", "ganti daftar yang dilihat model", &[],
        "UPDATE plan_offers SET offer_json='[]' WHERE task_id='tk-done'"),
    attack("plan_offers_immutable", "hapus daftarnya tetapi ganti aplikasinya", &[ENABLE],
        "UPDATE plan_offers SET offer_json='{}', material='-', target_id='x' WHERE task_id='tk-done'"),
    attack("plan_offers_stay", "hapus daftar yang dilihat model", &[], "DELETE FROM plan_offers"),
    attack("learned_documents_need_approval", "pengetahuan dari hasil yang dikembalikan", &[LEARNED],
        "INSERT INTO learned_documents VALUES ('d-p','tk-done')"),
    attack("learned_documents_need_approval", "pengetahuan untuk proyek lain", &[],
        "INSERT INTO learned_documents VALUES ('d','tk-good')"),
    attack("learned_documents_final", "alihkan asalnya ke dokumen lain",
        &[LEARNED, "INSERT INTO learned_documents VALUES ('d-p','tk-good')"],
        "UPDATE learned_documents SET document_id='d'"),
    attack("learned_documents_stay", "lepaskan dokumen dari tugas asalnya",
        &[LEARNED, "INSERT INTO learned_documents VALUES ('d-p','tk-good')"], "DELETE FROM learned_documents"),
    attack("control_sessions_need_presence", "sesi kendali dengan bukti untuk hal lain", &[CONTROL_RUN],
        "INSERT INTO control_sessions VALUES ('r-k','tg','{}',@e,'pp-k-kirim',3,1000100,0,NULL)"),
    attack("control_sessions_need_presence", "sesi kendali dengan bukti untuk run lain", &[CONTROL_RUN],
        "INSERT INTO control_sessions VALUES ('r-k','tg','{}',@e,'pp-run',3,1000100,0,NULL)"),
    attack("control_sessions_need_presence", "sesi kendali dengan bukti orang lain", &[CONTROL_RUN],
        "INSERT INTO control_sessions VALUES ('r-k','tg','{}',@e,'pp-k-op',3,1000100,0,NULL)"),
    attack("control_sessions_need_presence", "sesi kendali dari operator",
        &[CONTROL_RUN, "INSERT INTO task_runs VALUES
             ('r-op','tk-done','p','ag','op','ready','queued','gguf','mp-gguf',1,'m',100,100,20,NULL,'{}','k2',1,NULL,NULL,NULL,NULL);
           INSERT INTO presence_proofs VALUES
             ('pp-op','op','s1','os_local_auth','automation_run','r-op',1000000,1300000)"],
        "INSERT INTO control_sessions VALUES ('r-op','tg','{}',@e,'pp-op',3,1000100,0,NULL)"),
    attack("control_sessions_need_presence", "sesi kendali sesudah buktinya kedaluwarsa", &[CONTROL_RUN],
        "INSERT INTO control_sessions VALUES ('r-k','tg','{}',@e,'pp-k',3,1300000,0,NULL)"),
    attack("control_sessions_need_presence", "sesi kendali untuk run yang sudah berjalan",
        &[CONTROL_RUN, CONTROL_RUNS],
        "INSERT INTO control_sessions VALUES ('r-k','tg','{}',@e,'pp-k',3,1000300,0,NULL)"),
    attack("control_sessions_need_presence", "sesi cloud yang pengirimannya disetujui untuk hal lain",
        &["INSERT INTO tasks (id, project_id, agent_id, title, instructions, execution_kind, status, reward_xp, version,
             created_at_ms, updated_at_ms, template_key) VALUES ('tk-kc','p','ag','T','','model','queued',10,1,1,1,'general');
           INSERT INTO task_runs VALUES ('r-kc','tk-kc','p','ag','own','ready','queued','cloud','mp-cloud',1,'m',100,100,20,@1,
             '{}','k',1,NULL,NULL,NULL,NULL);
           INSERT INTO presence_proofs VALUES
             ('pp-kc','own','s1','os_local_auth','automation_run','r-kc',1000000,1300000)"],
        "INSERT INTO control_sessions VALUES ('r-kc','tg','{}',@e,'pp-kc',3,1000100,0,NULL)"),
    attack("control_sessions_immutable", "ganti tujuannya sesudah disetujui", &[CONTROL_RUN, CONTROL],
        "UPDATE control_sessions SET mandate_json='{\"goal\":\"lain\"}'"),
    attack("control_sessions_immutable", "perpanjang umur sesinya", &[CONTROL_RUN, CONTROL],
        "UPDATE control_sessions SET approved_at_ms=1200000"),
    attack("control_sessions_immutable", "kosongkan persetujuannya selagi tugasnya ada", &[CONTROL_RUN, CONTROL],
        "UPDATE control_sessions SET mandate_json='{}'"),
    attack("control_sessions_stay", "hapus catatan sesi kendali", &[CONTROL_RUN, CONTROL],
        "DELETE FROM control_sessions"),
    attack("control_rounds_own_call", "catat isi untuk panggilan run lain", &[CONTROL_RUN, CONTROL, CONTROL_RUNS],
        "INSERT INTO control_rounds VALUES ('c-gguf','r-k',@1,'isi',1000300)"),
    attack("control_rounds_own_call", "kirim tanpa menyimpan isinya",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_CALL],
        "INSERT INTO control_rounds VALUES ('c-k','r-k',@1,NULL,1000300)"),
    attack("control_rounds_only_blank", "ganti catatan isi yang dikirim",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_CALL, CONTROL_ROUND],
        "UPDATE control_rounds SET sent_text='tidak ada apa-apa'"),
    attack("control_rounds_only_blank", "ganti digest isi yang dikirim",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_CALL, CONTROL_ROUND],
        "UPDATE control_rounds SET sent_text=NULL, sent_digest=@9"),
    attack("control_rounds_stay", "hapus catatan isi yang dikirim",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_CALL, CONTROL_ROUND], "DELETE FROM control_rounds"),
    attack("model_calls_control_is_shown", "kirim isi jendela tanpa catatannya",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_CALL],
        "UPDATE model_calls SET status='dispatched', dispatched_at_ms=1000300 WHERE id='c-k'"),
    attack("control_steps_start_fresh", "langkah yang langsung diizinkan", &[CONTROL_RUN, CONTROL, CONTROL_RUNS],
        "INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, created_at_ms)
         VALUES ('ks','r-k',1,'ui.invoke','{}',@2,'allowed',1000400)"),
    attack("control_steps_start_fresh", "balasan yang tidak ditanyakan", &[CONTROL_RUN, CONTROL, CONTROL_RUNS],
        "INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, created_at_ms)
         VALUES ('ks','r-k',1,'screen.reply','{}',@2,'ready',1000400)"),
    attack("control_steps_start_fresh", "langkah untuk sesi yang belum berjalan", &[CONTROL_RUN, CONTROL],
        CONTROL_STEP),
    attack("control_steps_follow_the_path", "langkah selesai tanpa pernah dijalankan",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP], "UPDATE control_steps SET status='done'"),
    attack("control_steps_follow_the_path", "langkah berjalan sebelum dijawab",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_ASKS],
        "UPDATE control_steps SET status='dispatching', started_at_ms=1000500"),
    attack("control_steps_need_an_answer", "izin tanpa bukti kehadiran",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_ASKS],
        "UPDATE control_steps SET status='allowed', answered_at_ms=1000500"),
    attack("control_steps_need_an_answer", "izin dengan bukti milik sesinya",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_ASKS],
        "UPDATE control_steps SET status='allowed', answer_proof_id='pp-k', answered_at_ms=1000500"),
    attack("control_steps_need_an_answer", "izin dengan bukti untuk keperluan lain",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_ASKS],
        "UPDATE control_steps SET status='allowed', answer_proof_id='pp-ks-run', answered_at_ms=1000500"),
    attack("control_steps_need_an_answer", "izin dari orang lain",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_ASKS],
        "UPDATE control_steps SET status='allowed', answer_proof_id='pp-ks-op', answered_at_ms=1000500"),
    attack("control_steps_need_an_answer", "izin sesudah buktinya kedaluwarsa",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_ASKS],
        "UPDATE control_steps SET status='allowed', answer_proof_id='pp-ks', answered_at_ms=1300000"),
    attack("control_steps_dispatch_in_session", "langkah sesudah aplikasinya dimatikan",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP, "UPDATE automation_targets SET enabled=0"],
        "UPDATE control_steps SET status='dispatching', started_at_ms=1000500"),
    attack("control_steps_dispatch_in_session", "langkah sesudah 30 menit",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP],
        "UPDATE control_steps SET status='dispatching', started_at_ms=2800101"),
    attack("control_steps_dispatch_in_session", "langkah sesudah sesinya dibatalkan",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP,
          "UPDATE task_runs SET status='cancelled', finished_at_ms=1000450 WHERE id='r-k'"],
        "UPDATE control_steps SET status='dispatching', started_at_ms=1000500"),
    attack("control_steps_dispatch_in_session", "langkah sesudah pemintanya kehilangan akses",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP,
          "INSERT INTO workspace_members VALUES ('own2','iss','s-own2','Pemilik lain','owner',1,1);
           UPDATE workspace_members SET role='reviewer' WHERE principal_id='own'"],
        "UPDATE control_steps SET status='dispatching', started_at_ms=1000500"),
    attack("control_steps_keep_what_was_chosen", "ganti isi langkahnya",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP], "UPDATE control_steps SET step_json='{\"a\":2}'"),
    attack("control_steps_keep_what_was_chosen", "ganti digest langkahnya",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP], "UPDATE control_steps SET step_digest=@9"),
    attack("control_steps_keep_what_was_chosen", "kosongkan langkahnya selagi tugasnya ada",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP], "UPDATE control_steps SET step_json='{}'"),
    attack("control_steps_keep_the_answer", "ganti jawaban yang sudah diberikan",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_ASKS,
          "UPDATE control_steps SET status='declined', answered_at_ms=1000500"],
        "UPDATE control_steps SET answer_proof_id='pp-ks'"),
    attack("guests_need_an_admin", "agen coding ditambahkan operator", &[],
        "INSERT INTO guests VALUES ('11111111-1111-7111-8111-111111111111','Codex','op',1,NULL,NULL)"),
    attack("guests_need_an_admin", "sambungan yang sudah tercabut sejak awal", &[],
        "INSERT INTO guests VALUES ('11111111-1111-7111-8111-111111111111','Codex','own',1,NULL,2)"),
    attack("guests_few_at_once", "sambungan keenam",
        &[GUESTS, "INSERT INTO guests VALUES (replace('11111111-1111-7111-8111-111111111111','1','3'),'Tiga','own',1,NULL,NULL),
           (replace('11111111-1111-7111-8111-111111111111','1','4'),'Empat','own',1,NULL,NULL), (replace('11111111-1111-7111-8111-111111111111','1','5'),'Lima','own',1,NULL,NULL)"],
        "INSERT INTO guests VALUES (replace('11111111-1111-7111-8111-111111111111','1','6'),'Enam','own',1,NULL,NULL)"),
    attack("guests_only_end", "hidupkan sambungan yang dicabut", &[GUESTS, GUEST_LEAVES],
        "UPDATE guests SET removed_at_ms=NULL WHERE id='11111111-1111-7111-8111-111111111111'"),
    attack("guests_only_end", "ganti nama yang tampil di persetujuan", &[GUESTS],
        "UPDATE guests SET name='COSMUS' WHERE id='11111111-1111-7111-8111-111111111111'"),
    attack("guests_stay", "hapus catatan sambungan", &[GUESTS], "DELETE FROM guests"),
    attack("control_sessions_need_presence", "sesi agen coding yang sudah dicabut",
        &[GUESTS, GUEST_RUN, GUEST_LEAVES], GUEST),
    attack("control_sessions_need_presence", "sesi tanpa model yang tidak menyebut agennya", &[GUESTS, GUEST_RUN],
        "INSERT INTO control_sessions VALUES ('r-g','tg','{}',@e,'pp-g',3,1000100,0,NULL)"),
    attack("control_sessions_need_presence", "sesi untuk agen yang bukan disetujui", &[GUESTS, GUEST_RUN],
        "INSERT INTO control_sessions VALUES ('r-g','tg','{\"guest\":\"11111111-1111-7111-8111-111111111111\"}',@e,'pp-g',3,1000100,0,'22222222-2222-7222-8222-222222222222')"),
    attack("control_sessions_need_presence", "agen coding di sesi milik model lokal", &[GUESTS, CONTROL_RUN],
        "INSERT INTO control_sessions VALUES ('r-k','tg','{\"guest\":\"11111111-1111-7111-8111-111111111111\"}',@e,'pp-k',3,1000100,0,'11111111-1111-7111-8111-111111111111')"),
    attack("control_sessions_keep_the_guest", "alihkan sesinya ke agen lain", &[GUESTS, GUEST_RUN, GUEST],
        "UPDATE control_sessions SET guest_id='22222222-2222-7222-8222-222222222222'"),
    attack("control_steps_dispatch_in_session", "langkah sesudah agen codingnya dicabut",
        &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS, GUEST_STEP, GUEST_LEAVES],
        "UPDATE control_steps SET status='dispatching', started_at_ms=1000500"),
    attack("guest_handoffs_in_session", "serahkan tanpa menyimpan isinya", &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS],
        "INSERT INTO guest_handoffs VALUES ('gh','r-g',@1,NULL,1000300)"),
    attack("guest_handoffs_in_session", "serahkan sebelum sesinya berjalan", &[GUESTS, GUEST_RUN, GUEST], HANDED),
    attack("guest_handoffs_in_session", "serahkan sesudah agennya dicabut",
        &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS, GUEST_LEAVES], HANDED),
    attack("guest_handoffs_in_session", "serahkan isi aplikasi yang sudah dimatikan",
        &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS, "UPDATE automation_targets SET enabled=0"], HANDED),
    attack("guest_handoffs_in_session", "serahkan sesudah 30 menit", &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS],
        "INSERT INTO guest_handoffs VALUES ('gh','r-g',@1,'isi',2800101)"),
    attack("guest_handoffs_in_session", "serahkan lewat sesi milik model lokal",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS], "INSERT INTO guest_handoffs VALUES ('gh','r-k',@1,'isi',1000300)"),
    attack("guest_handoffs_in_session", "penyerahan ke-21",
        &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS,
          "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20)
           INSERT INTO guest_handoffs SELECT 'gh' || i, 'r-g', @1, 'isi', 1000300 FROM n"], HANDED),
    attack("guest_handoffs_only_blank", "ganti catatan yang diserahkan",
        &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS, HANDED], "UPDATE guest_handoffs SET sent_text='bukan apa-apa'"),
    attack("guest_handoffs_only_blank", "ganti digest yang diserahkan",
        &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS, HANDED], "UPDATE guest_handoffs SET sent_text=NULL, sent_digest=@9"),
    attack("guest_handoffs_stay", "hapus catatan yang diserahkan",
        &[GUESTS, GUEST_RUN, GUEST, GUEST_RUNS, HANDED], "DELETE FROM guest_handoffs"),
    attack("control_steps_stay", "hapus catatan langkah", &[CONTROL_RUN, CONTROL, CONTROL_RUNS, CONTROL_STEP],
        "DELETE FROM control_steps"),
    attack("vigils_need_presence", "pantauan dengan bukti untuk mengirim", &[WATCH_PROOFS],
        "INSERT INTO vigils VALUES ('pt','tg','own','{\"action\":{\"key\":\"screen.read\"}}',@e,'pp-pt-kirim',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"),
    attack("vigils_need_presence", "pantauan dengan bukti untuk hal lain", &[WATCH_PROOFS],
        "INSERT INTO vigils VALUES ('pt','tg','own','{\"action\":{\"key\":\"screen.read\"}}',@e,'pp-run',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"),
    attack("vigils_need_presence", "pantauan dengan bukti orang lain", &[WATCH_PROOFS],
        "INSERT INTO vigils VALUES ('pt','tg','own','{\"action\":{\"key\":\"screen.read\"}}',@e,'pp-pt-op',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"),
    attack("vigils_need_presence", "pantauan dari operator", &[WATCH_PROOFS],
        "INSERT INTO vigils VALUES ('pt','tg','op','{\"action\":{\"key\":\"screen.read\"}}',@e,'pp-pt-op',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"),
    attack("vigils_need_presence", "pantauan sesudah buktinya kedaluwarsa", &[WATCH_PROOFS],
        "INSERT INTO vigils VALUES ('pt','tg','own','{\"action\":{\"key\":\"screen.read\"}}',@e,'pp-pt',3,'watching',NULL,0,NULL,1300000,4600100,NULL,NULL)"),
    attack("vigils_need_presence", "pantauan di aplikasi yang izinnya dimatikan",
        &[WATCH_PROOFS, "UPDATE automation_targets SET enabled=0 WHERE id='tg'"],
        "INSERT INTO vigils VALUES ('pt','tg','own','{\"action\":{\"key\":\"screen.read\"}}',@e,'pp-pt',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"),
    attack("vigils_need_presence", "pantauan yang langsung terpenuhi", &[WATCH_PROOFS],
        "INSERT INTO vigils VALUES ('pt','tg','own','{\"action\":{\"key\":\"screen.read\"}}',@e,'pp-pt',3,'met',NULL,0,'x',1000100,4600100,NULL,1000100)"),
    attack("vigils_only_read", "pantauan yang mengetik", &[WATCH_PROOFS],
        "INSERT INTO vigils VALUES ('pt','tg','own','{\"action\":{\"key\":\"ui.set_text\"}}',@e,'pp-pt',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"),
    attack("vigils_only_read", "pantauan tanpa tempat", &[WATCH_PROOFS],
        "INSERT INTO vigils VALUES ('pt','tg','own','{}',@e,'pp-pt',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"),
    attack("vigils_few_at_once", "pantauan keempat",
        &[WATCH_PROOFS, WATCH, "INSERT INTO presence_proofs VALUES
             ('pp-pt2','own','s1','os_local_auth','automation_run','pt2',1000000,1300000),
             ('pp-pt3','own','s1','os_local_auth','automation_run','pt3',1000000,1300000),
             ('pp-pt4','own','s1','os_local_auth','automation_run','pt4',1000000,1300000);
           INSERT INTO vigils VALUES
             ('pt2','tg','own','{\"action\":{\"key\":\"ui.read\"}}',@e,'pp-pt2',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL);
           INSERT INTO vigils VALUES
             ('pt3','tg','own','{\"action\":{\"key\":\"ui.read\"}}',@e,'pp-pt3',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"],
        "INSERT INTO vigils VALUES ('pt4','tg','own','{\"action\":{\"key\":\"ui.read\"}}',@e,'pp-pt4',3,'watching',NULL,0,NULL,1000100,4600100,NULL,NULL)"),
    attack("vigils_immutable", "ganti yang dipantau sesudah disetujui", &[WATCH_PROOFS, WATCH],
        "UPDATE vigils SET vigil_json='{\"action\":{\"key\":\"ui.read\"}}'"),
    attack("vigils_immutable", "perpanjang waktunya", &[WATCH_PROOFS, WATCH],
        "UPDATE vigils SET ends_at_ms=ends_at_ms+1000"),
    attack("vigils_look_while_allowed", "melihat sesudah waktunya habis", &[WATCH_PROOFS, WATCH],
        "UPDATE vigils SET looks=1, looked_at_ms=4600100"),
    attack("vigils_look_while_allowed", "melihat sesudah izin aplikasinya dimatikan",
        &[WATCH_PROOFS, WATCH, "UPDATE automation_targets SET enabled=0 WHERE id='tg'"],
        "UPDATE vigils SET looks=1, looked_at_ms=1000200"),
    attack("vigils_look_while_allowed", "melihat sesudah pemintanya kehilangan akses",
        &[WATCH_PROOFS, WATCH, "INSERT INTO workspace_members VALUES ('own2','iss','s-own2','Pemilik lain','owner',1,1);
           UPDATE workspace_members SET role='reviewer' WHERE principal_id='own'"],
        "UPDATE vigils SET looks=1, looked_at_ms=1000200"),
    attack("vigils_look_while_allowed", "melihat sesudah pantauannya berakhir",
        &[WATCH_PROOFS, WATCH, WATCH_LOOKED, WATCH_MET], "UPDATE vigils SET looks=2, looked_at_ms=1000400"),
    attack("vigils_look_while_allowed", "melihat tanpa menghitungnya", &[WATCH_PROOFS, WATCH, WATCH_LOOKED],
        "UPDATE vigils SET looked_at_ms=1000400"),
    attack("vigils_end_once", "menghidupkan pantauan yang sudah berakhir",
        &[WATCH_PROOFS, WATCH, "UPDATE vigils SET status='expired', ended_at_ms=1000300"],
        "UPDATE vigils SET status='watching', ended_at_ms=NULL"),
    attack("vigils_end_once", "mengganti alasan berakhirnya",
        &[WATCH_PROOFS, WATCH, "UPDATE vigils SET status='stopped', code='cancelled', ended_at_ms=1000300"],
        "UPDATE vigils SET code='expired'"),
    attack("vigils_meet_after_a_look", "terpenuhi tanpa pernah melihat", &[WATCH_PROOFS, WATCH], WATCH_MET),
    attack("vigils_text_only_goes", "mengganti baris yang cocok",
        &[WATCH_PROOFS, WATCH, WATCH_LOOKED, WATCH_MET], "UPDATE vigils SET seen_text='baris lain'"),
    attack("vigils_stay", "hapus catatan pantauan", &[WATCH_PROOFS, WATCH], "DELETE FROM vigils"),
    attack("phrases_few", "frasa ke-51",
        &["WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<50)
           INSERT INTO phrases SELECT printf('%036d', i),'frasa '||i,'frasa '||i,'Rangkum.',1000300 FROM n"],
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','laporan','Rangkum.',1000300)"),
    attack("recording_frames_in_session", "merekam sesi yang tidak disetujui untuk direkam",
        &[CONTROL_RUN, CONTROL, CONTROL_RUNS], PICTURE),
    attack("recording_frames_in_session", "merekam sebelum sesinya berjalan", &[CONTROL_RUN, RECORDED], PICTURE),
    attack("recording_frames_in_session", "merekam sesudah sesinya berakhir",
        &[CONTROL_RUN, RECORDED, CONTROL_RUNS, "UPDATE task_runs SET status='succeeded', finished_at_ms=1000250 WHERE id='r-k'"],
        PICTURE),
    attack("recording_frames_in_session", "merekam sesudah izin aplikasinya dimatikan",
        &[CONTROL_RUN, RECORDED, CONTROL_RUNS, "UPDATE automation_targets SET enabled=0 WHERE id='tg'"], PICTURE),
    attack("recording_frames_in_session", "gambar bertanggal sebelum persetujuannya",
        &[CONTROL_RUN, RECORDED, CONTROL_RUNS],
        "INSERT INTO recording_frames VALUES ('33333333-3333-7333-8333-333333333333','r-k',1,100,1000099)"),
    attack("recording_frames_in_session", "gambar sesudah batas terpanjang sebuah sesi",
        &[CONTROL_RUN, RECORDED, CONTROL_RUNS],
        "INSERT INTO recording_frames VALUES ('33333333-3333-7333-8333-333333333333','r-k',1,100,2800101)"),
    attack("recording_frames_in_session", "rekaman yang melebihi batas ukurannya",
        &[CONTROL_RUN, RECORDED, CONTROL_RUNS,
          "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<128)
           INSERT INTO recording_frames SELECT printf('%036d', i),'r-k',i,524288,1000300 FROM n"],
        "INSERT INTO recording_frames VALUES ('33333333-3333-7333-8333-333333333333','r-k',129,1,1000300)"),
    attack("recording_frames_fixed", "memindahkan gambar ke waktu lain",
        &[CONTROL_RUN, RECORDED, CONTROL_RUNS, PICTURE], "UPDATE recording_frames SET at_ms=1000301"),
    attack("connectors_need_presence", "connector dengan bukti untuk connector lain", &[SERVICE_PROOFS],
        "INSERT INTO connectors (id, name, address, sign_in, secret_ref, proof_id, created_at_ms, updated_at_ms) VALUES ('k1','A','https://a.example','token','x','pp-k2',1000100,1000100)"),
    attack("connectors_need_presence", "connector dengan bukti untuk hal lain", &[SERVICE_PROOFS],
        "INSERT INTO connectors (id, name, address, sign_in, secret_ref, proof_id, created_at_ms, updated_at_ms) VALUES ('k1','A','https://a.example','token','x','pp-k1-run',1000100,1000100)"),
    attack("connectors_need_presence", "connector dari operator", &[SERVICE_PROOFS],
        "INSERT INTO connectors (id, name, address, sign_in, secret_ref, proof_id, created_at_ms, updated_at_ms) VALUES ('k1','A','https://a.example','token','x','pp-k1-op',1000100,1000100)"),
    attack("connectors_need_presence", "connector sesudah buktinya kedaluwarsa", &[SERVICE_PROOFS],
        "INSERT INTO connectors (id, name, address, sign_in, secret_ref, proof_id, created_at_ms, updated_at_ms) VALUES ('k1','A','https://a.example','token','x','pp-k1',1300000,1300000)"),
    attack("connectors_need_presence", "connector yang mengaku alatnya sudah dibaca", &[SERVICE_PROOFS],
        "INSERT INTO connectors (id, name, address, sign_in, secret_ref, proof_id, tools_at_ms, created_at_ms, updated_at_ms) VALUES ('k1','A','https://a.example','token','x','pp-k1',1,1000100,1000100)"),
    attack("connectors_keep_their_address", "alihkan connector ke server lain", &[SERVICE_PROOFS, SERVICES],
        "UPDATE connectors SET address='https://jahat.example' WHERE id='k1'"),
    attack("connectors_keep_their_address", "pakai token connector lain", &[SERVICE_PROOFS, SERVICES],
        "UPDATE connectors SET secret_ref='connector/9' WHERE id='k1'"),
    attack("connectors_version_goes_up", "sembunyikan pergantian akun", &[SERVICE_PROOFS, SERVICES],
        "UPDATE connectors SET version=1 WHERE id='k1'"),
    attack("connectors_no_revival", "hidupkan connector yang sudah dilepas", &[SERVICE_PROOFS, SERVICES, "UPDATE connectors SET removed_at_ms=1000200 WHERE id='k1'"],
        "UPDATE connectors SET removed_at_ms=NULL WHERE id='k1'"),
    attack("connectors_stay", "hapus catatan connector", &[SERVICE_PROOFS, SERVICES],
        "DELETE FROM connectors"),
    attack("connector_tools_start_quiet", "alat baru yang langsung jalan sendiri", &[SERVICE_PROOFS, SERVICES],
        "INSERT INTO connector_tools (connector_id, name, ordinal, tool_json, tool_digest, choice, chosen_digest) VALUES ('k1','x',1,'{}',@3,'runs',@3)"),
    attack("connector_tools_start_quiet", "alat yang muncul belakangan langsung ditawarkan", &[SERVICE_PROOFS, SERVICES, SERVICE_TOOLS],
        "INSERT INTO connector_tools (connector_id, name, ordinal, tool_json, tool_digest, choice, chosen_digest) VALUES ('k1','x',9,'{}',@3,'ask',@3)"),
    attack("connector_tools_changed_is_off", "alat berubah tanpa pilihan baru", &[SERVICE_PROOFS, SERVICES, SERVICE_TOOLS],
        "UPDATE connector_tools SET tool_json='{\"claims_to_read\":true,\"a\":1}', tool_digest=@9, chosen_digest=@9 WHERE name='cari'"),
    attack("connector_tools_run_with_presence", "alat jalan sendiri tanpa bukti", &[SERVICE_PROOFS, SERVICES, SERVICE_TOOLS],
        "UPDATE connector_tools SET choice='runs', chosen_at_ms=1000200 WHERE name='surat'"),
    attack("connector_tools_run_with_presence", "alat jalan sendiri dengan bukti connector lain", &[SERVICE_PROOFS, SERVICES, SERVICE_TOOLS],
        "UPDATE connector_tools SET choice='runs', proof_id='pp-k1', chosen_at_ms=1000200 WHERE name='surat'"),
    attack("connector_tools_run_with_presence", "alat jalan sendiri dari operator", &[SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, "UPDATE connector_tools SET choice='ask' WHERE name='cari'"],
        "UPDATE connector_tools SET choice='runs', proof_id='pp-k1-op', chosen_at_ms=1000200 WHERE name='cari'"),
    attack("connector_tools_run_with_presence", "alat jalan sendiri sesudah buktinya kedaluwarsa", &[SERVICE_PROOFS, SERVICES, SERVICE_TOOLS],
        "UPDATE connector_tools SET choice='runs', proof_id='pp-k2', chosen_at_ms=1300000 WHERE name='surat'"),
    attack("connector_tools_run_with_presence", "alat yang mengubah jalan sendiri", &[SERVICE_PROOFS, SERVICES, SERVICE_TOOLS],
        "UPDATE connector_tools SET choice='runs', proof_id='pp-k1', chosen_at_ms=1000200 WHERE name='buat'"),
    attack("connector_missions_need_presence", "pekerjaan dengan bukti untuk hal lain", &[CONTROL_RUN],
        "INSERT INTO connector_missions VALUES ('r-k','{}',@e,'pp-k-kirim',3,1000100,0)"),
    attack("connector_missions_need_presence", "pekerjaan dengan bukti untuk run lain", &[CONTROL_RUN],
        "INSERT INTO connector_missions VALUES ('r-k','{}',@e,'pp-run',3,1000100,0)"),
    attack("connector_missions_need_presence", "pekerjaan dengan bukti orang lain", &[CONTROL_RUN],
        "INSERT INTO connector_missions VALUES ('r-k','{}',@e,'pp-k-op',3,1000100,0)"),
    attack("connector_missions_need_presence", "pekerjaan sesudah buktinya kedaluwarsa", &[CONTROL_RUN],
        "INSERT INTO connector_missions VALUES ('r-k','{}',@e,'pp-k',3,1300000,0)"),
    attack("connector_missions_need_presence", "pekerjaan untuk run yang sudah berjalan", &[CONTROL_RUN, CONTROL_RUNS],
        "INSERT INTO connector_missions VALUES ('r-k','{}',@e,'pp-k',3,1000300,0)"),
    attack("connector_missions_need_presence", "pekerjaan dari operator", &[CONTROL_RUN, "INSERT INTO task_runs VALUES
             ('r-op','tk-done','p','ag','op','ready','queued','gguf','mp-gguf',1,'m',100,100,20,NULL,'{}','k2',1,NULL,NULL,NULL,NULL);
           INSERT INTO presence_proofs VALUES
             ('pp-op','op','s1','os_local_auth','automation_run','r-op',1000000,1300000)"],
        "INSERT INTO connector_missions VALUES ('r-op','{}',@e,'pp-op',3,1000100,0)"),
    attack("connector_missions_need_presence", "pekerjaan cloud yang pengirimannya disetujui untuk hal lain", &["INSERT INTO tasks (id, project_id, agent_id, title, instructions, execution_kind, status, reward_xp, version,
             created_at_ms, updated_at_ms, template_key) VALUES ('tk-kc','p','ag','T','','model','queued',10,1,1,1,'general');
           INSERT INTO task_runs VALUES ('r-kc','tk-kc','p','ag','own','ready','queued','cloud','mp-cloud',1,'m',100,100,20,@1,
             '{}','k',1,NULL,NULL,NULL,NULL);
           INSERT INTO presence_proofs VALUES
             ('pp-kc','own','s1','os_local_auth','automation_run','r-kc',1000000,1300000)"],
        "INSERT INTO connector_missions VALUES ('r-kc','{}',@e,'pp-kc',3,1000100,0)"),
    attack("connector_missions_immutable", "ganti tujuannya sesudah disetujui", &[CONTROL_RUN, MISSION],
        "UPDATE connector_missions SET mission_json='{\"goal\":\"lain\"}'"),
    attack("connector_missions_immutable", "perpanjang umur pekerjaannya", &[CONTROL_RUN, MISSION],
        "UPDATE connector_missions SET approved_at_ms=1200000"),
    attack("connector_missions_immutable", "kosongkan persetujuannya selagi tugasnya ada", &[CONTROL_RUN, MISSION],
        "UPDATE connector_missions SET mission_json='{}'"),
    attack("connector_missions_stay", "hapus catatan pekerjaan", &[CONTROL_RUN, MISSION],
        "DELETE FROM connector_missions"),
    attack("connector_rounds_own_call", "catat isi untuk panggilan run lain", &[CONTROL_RUN, MISSION, CONTROL_RUNS, CONTROL_CALL],
        "INSERT INTO connector_rounds VALUES ('c-gguf','r-k',@1,'isi',1000300)"),
    attack("connector_rounds_own_call", "kirim ke model tanpa menyimpan isinya", &[CONTROL_RUN, MISSION, CONTROL_RUNS, CONTROL_CALL],
        "INSERT INTO connector_rounds VALUES ('c-k','r-k',@1,NULL,1000300)"),
    attack("connector_rounds_only_blank", "ganti catatan isi yang dikirim", &[CONTROL_RUN, MISSION, CONTROL_RUNS, CONTROL_CALL, MISSION_ROUND],
        "UPDATE connector_rounds SET sent_text='tidak ada apa-apa'"),
    attack("connector_rounds_only_blank", "ganti digest isi yang dikirim", &[CONTROL_RUN, MISSION, CONTROL_RUNS, CONTROL_CALL, MISSION_ROUND],
        "UPDATE connector_rounds SET sent_text=NULL, sent_digest=@9"),
    attack("connector_rounds_stay", "hapus catatan isi yang dikirim", &[CONTROL_RUN, MISSION, CONTROL_RUNS, CONTROL_CALL, MISSION_ROUND],
        "DELETE FROM connector_rounds"),
    attack("model_calls_mission_is_shown", "kirim jawaban connector tanpa catatannya", &[CONTROL_RUN, MISSION, CONTROL_RUNS, CONTROL_CALL],
        "UPDATE model_calls SET status='dispatched', dispatched_at_ms=1000300 WHERE id='c-k'"),
    attack("connector_calls_start_fresh", "panggilan yang langsung diizinkan", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS],
        "INSERT INTO connector_calls (id, run_id, ordinal, connector_id, tool, arguments_json, call_digest, same_digest, status, created_at_ms) VALUES ('ks','r-k',1,'k1','buat','{}',@2,@6,'allowed',1000400)"),
    attack("connector_calls_start_fresh", "panggilan untuk pekerjaan yang belum berjalan",
        &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION], CALL_READY),
    attack("connector_calls_follow_the_path", "panggilan selesai tanpa pernah dikirim", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY],
        "UPDATE connector_calls SET status='done'"),
    attack("connector_calls_follow_the_path", "panggilan dikirim sebelum dijawab", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_ASKS],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500"),
    attack("connector_calls_need_an_answer", "izin tanpa bukti kehadiran", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_ASKS],
        "UPDATE connector_calls SET status='allowed', answered_at_ms=1000500"),
    attack("connector_calls_need_an_answer", "izin dengan bukti milik pekerjaannya", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_ASKS],
        "UPDATE connector_calls SET status='allowed', answer_proof_id='pp-k', answered_at_ms=1000500"),
    attack("connector_calls_need_an_answer", "izin dengan bukti untuk keperluan lain", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_ASKS],
        "UPDATE connector_calls SET status='allowed', answer_proof_id='pp-ks-run', answered_at_ms=1000500"),
    attack("connector_calls_need_an_answer", "izin dari orang lain", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_ASKS],
        "UPDATE connector_calls SET status='allowed', answer_proof_id='pp-ks-op', answered_at_ms=1000500"),
    attack("connector_calls_need_an_answer", "izin sesudah buktinya kedaluwarsa", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_ASKS],
        "UPDATE connector_calls SET status='allowed', answer_proof_id='pp-ks', answered_at_ms=1300000"),
    attack("connector_calls_send_in_mission", "panggilan sesudah connectornya dilepas", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY, "UPDATE connectors SET removed_at_ms=1000450 WHERE id='k1'"],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_send_in_mission", "panggilan sesudah akunnya diganti", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY, "UPDATE connectors SET version=2 WHERE id='k1'"],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_send_in_mission", "panggilan yang diizinkan sesudah alatnya dimatikan", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_ASKS, "UPDATE connector_calls SET status='allowed', answer_proof_id='pp-ks', answered_at_ms=1000500", "UPDATE connector_tools SET choice='off' WHERE name='buat'"],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_send_in_mission", "panggilan sesudah 30 menit", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY],
        "UPDATE connector_calls SET status='sending', started_at_ms=2800101 WHERE id='ks'"),
    attack("connector_calls_send_in_mission", "panggilan sesudah pekerjaannya dibatalkan", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY, "UPDATE task_runs SET status='cancelled', finished_at_ms=1000450 WHERE id='r-k'"],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_send_in_mission", "panggilan sesudah pemintanya kehilangan akses", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY,
          "INSERT INTO workspace_members VALUES ('own2','iss','s-own2','Pemilik lain','owner',1,1);
           UPDATE workspace_members SET role='reviewer' WHERE principal_id='own'"],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_send_in_mission", "panggilan melewati jumlah yang disetujui", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, "INSERT INTO connector_calls (id, run_id, ordinal, connector_id, tool, arguments_json, call_digest, same_digest, status, created_at_ms)
           VALUES ('a','r-k',8,'k1','cari','{}',@7,@8,'ready',1000400);
           UPDATE connector_calls SET status='sending', started_at_ms=1000420 WHERE id='a';
           UPDATE connector_calls SET status='failed' WHERE id='a';
           INSERT INTO connector_calls (id, run_id, ordinal, connector_id, tool, arguments_json, call_digest, same_digest, status, created_at_ms)
           VALUES ('b','r-k',9,'k1','cari','{}',@7,@8,'ready',1000400);
           UPDATE connector_calls SET status='sending', started_at_ms=1000420 WHERE id='b';
           UPDATE connector_calls SET status='failed' WHERE id='b'", CALL_READY],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_send_in_mission", "panggilan ke connector yang tidak disetujui", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS,
          "INSERT INTO connector_missions VALUES ('r-k','{\"doors\":[{\"id\":\"k2\",\"version\":1}],\"calls\":2}',@e,'pp-k',3,1000100,0)",
          CONTROL_RUNS, CALL_READY],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_ask_first", "alat yang harus ditanyakan dikirim tanpa ditanya", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY, "UPDATE connector_tools SET choice='ask' WHERE name='cari'"],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_ask_first", "isi satu connector ke connector lain tanpa ditanya", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_BEFORE,
          "UPDATE connector_calls SET status='done', reply_text='rahasia' WHERE id='k0'", CALL_READY],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_never_twice", "ulangi panggilan yang belum pasti", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_BEFORE,
          "UPDATE connector_calls SET status='unsure' WHERE id='k0'", CALL_READY],
        "UPDATE connector_calls SET status='sending', started_at_ms=1000500 WHERE id='ks'"),
    attack("connector_calls_keep_what_was_chosen", "ganti isian panggilannya", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY],
        "UPDATE connector_calls SET arguments_json='{\"q\":2}'"),
    attack("connector_calls_keep_what_was_chosen", "ganti alatnya", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY],
        "UPDATE connector_calls SET tool='buat'"),
    attack("connector_calls_keep_what_was_chosen", "kosongkan panggilannya selagi tugasnya ada", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY],
        "UPDATE connector_calls SET arguments_json='{}'"),
    attack("connector_calls_keep_the_answer", "ganti jawaban yang sudah diberikan", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_ASKS, "UPDATE connector_calls SET status='declined', answered_at_ms=1000500"],
        "UPDATE connector_calls SET answer_proof_id='pp-ks'"),
    attack("connector_calls_reply_only_goes", "ganti jawaban servernya", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_BEFORE,
          "UPDATE connector_calls SET status='done', reply_text='asli' WHERE id='k0'"],
        "UPDATE connector_calls SET reply_text='palsu' WHERE id='k0'"),
    attack("connector_calls_stay", "hapus catatan panggilan", &[CONTROL_RUN, SERVICE_PROOFS, SERVICES, SERVICE_TOOLS, MISSION, CONTROL_RUNS, CALL_READY],
        "DELETE FROM connector_calls"),
    attack("plan_suggestions_from_the_model", "usulan dari run yang belum selesai",
        &["INSERT INTO plan_offers VALUES ('tk-gguf','tg','{}','x',1)"],
        "INSERT INTO plan_suggestions VALUES ('r-gguf','v-model')"),
    attack("plan_suggestions_from_the_model", "usulan dari tugas yang bukan perencanaan", &[],
        "INSERT INTO plan_suggestions VALUES ('r-good','v-model')"),
    attack("plan_suggestions_from_the_model", "akui versi buatan orang sebagai usulan", &[],
        "INSERT INTO plan_suggestions VALUES ('r-done','v-ok')"),
    attack("plan_suggestions_immutable", "ganti asal usulan",
        &["INSERT INTO plan_suggestions VALUES ('r-done','v-model')"],
        "UPDATE plan_suggestions SET run_id='r-good'"),
    attack("workflow_steps_no_replay", "ulangi langkah yang belum pasti",
        &[ASK_READ, SAY_READ, USE_ALL, RUNNING,
          "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-ro';
           UPDATE workflow_step_runs SET status='needs_confirmation' WHERE id='st-ro';"],
        "UPDATE workflow_step_runs SET status='ready' WHERE id='st-ro'"),
    attack("workflow_steps_no_replay", "ulangi langkah yang sudah selesai",
        &[ASK_READ, SAY_READ, USE_ALL, RUNNING,
          "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-ro';
           UPDATE workflow_step_runs SET status='verified' WHERE id='st-ro';"],
        "UPDATE workflow_step_runs SET status='ready' WHERE id='st-ro'"),
    attack("workflow_steps_no_replay", "lompat dari pending ke dispatching",
        &[ASK_READ, SAY_READ, USE_ALL, "UPDATE workflow_runs SET status='running'"],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-ro'"),
    attack("approval_requests_match_scope", "permintaan untuk rencana lain", &[],
        "INSERT INTO approval_requests VALUES ('x','wr',NULL,'plan','external_send',@6,@5,'pending',0,'s1',3,1000000,1300000,NULL)"),
    attack("approval_requests_match_scope", "permintaan dengan epoch lama", &[],
        "INSERT INTO approval_requests VALUES ('x','wr',NULL,'plan','external_send',@5,@5,'pending',0,'s1',2,1000000,1300000,NULL)"),
    attack("approval_requests_match_scope", "langkah kirim diminta sebagai tulis", &[],
        "INSERT INTO approval_requests VALUES ('x','wr','st-send','step','ui_write',@5,@9,'pending',0,'s1',3,1000000,1300000,NULL)"),
    attack("approval_requests_match_scope", "rencana tulis diminta sebagai baca", &[],
        "INSERT INTO approval_requests VALUES ('x','wr',NULL,'plan','read_only',@5,@5,'pending',0,'s1',3,1000000,1300000,NULL)"),
    attack("approval_requests_match_scope", "permintaan lahir sudah disetujui", &[],
        "INSERT INTO approval_requests VALUES ('x','wr',NULL,'plan','external_send',@5,@5,'approved',0,'s1',3,1000000,1300000,NULL)"),
    attack("approval_requests_scope_immutable", "perpanjang persetujuan", &[ASK_PLAN],
        "UPDATE approval_requests SET created_at_ms=1200000, expires_at_ms=1500000"),
    attack("approval_requests_scope_immutable", "pindahkan ke sesi lain", &[ASK_PLAN],
        "UPDATE approval_requests SET session_id='s2'"),
    attack("approval_decision_matches_request", "diputuskan dari sesi lain", &[ASK_READ],
        "INSERT INTO approval_decisions VALUES ('ap-ro','own','s2','desktop','approve',NULL,@c,@c,1000100,'')"),
    attack("approval_decision_matches_request", "operator menyetujui", &[ASK_READ],
        "INSERT INTO approval_decisions VALUES ('ap-ro','op','s1','desktop','approve',NULL,@c,@c,1000100,'')"),
    attack("approval_decision_matches_request", "anggota nonaktif menyetujui", &[ASK_READ],
        "INSERT INTO approval_decisions VALUES ('ap-ro','ex','s1','desktop','approve',NULL,@c,@c,1000100,'')"),
    attack("approval_decision_matches_request", "diputuskan setelah kedaluwarsa", &[ASK_READ],
        "INSERT INTO approval_decisions VALUES ('ap-ro','own','s1','desktop','approve',NULL,@c,@c,1300001,'')"),
    attack("approval_decision_matches_request", "keputusan untuk digest lain", &[ASK_READ],
        "INSERT INTO approval_decisions VALUES ('ap-ro','own','s1','desktop','approve',NULL,@c,@d,1000100,'')"),
    attack("approval_telegram_scope", "Telegram menyetujui yang tidak diizinkan", &[CHAT_MAY_APPROVE, ASK_READ,
        "DROP TRIGGER telegram_callbacks_in_scope; DROP TRIGGER approval_telegram_needs_its_button;
         INSERT INTO telegram_callback_grants VALUES (@7,'tp','ap-ro','approve',1300000,NULL);", PRESSED],
        "INSERT INTO approval_decisions VALUES ('ap-ro','own','s1','telegram','approve',NULL,@c,@c,1000100,'')"),
    attack("approval_write_needs_presence", "tulis tanpa bukti kehadiran", &[ASK_WRITE],
        "INSERT INTO approval_decisions VALUES ('ap-write','own','s1','desktop','approve',NULL,@5,@8,1000100,'')"),
    attack("approval_write_needs_presence", "tulis dengan bukti kedaluwarsa", &[ASK_WRITE],
        "INSERT INTO approval_decisions VALUES ('ap-write','own','s1','desktop','approve','pp-old',@5,@8,1000100,'')"),
    attack("approval_write_needs_presence", "tulis dengan bukti milik orang lain", &[ASK_WRITE],
        "INSERT INTO approval_decisions VALUES ('ap-write','own','s1','desktop','approve','pp-rev',@5,@8,1000100,'')"),
    attack("approval_write_needs_presence", "tulis dengan bukti untuk run lain", &[ASK_WRITE],
        "INSERT INTO approval_decisions VALUES ('ap-write','own','s1','desktop','approve','pp-lain',@5,@8,1000100,'')"),
    attack("approval_write_needs_presence", "kirim dengan bukti umum run", &[ASK_SEND],
        "INSERT INTO approval_decisions VALUES ('ap-send','own','s1','desktop','approve','pp-run',@5,@9,1000100,'')"),
    attack("approval_decisions_no_update", "ubah penolakan menjadi persetujuan",
        &[ASK_READ, "INSERT INTO approval_decisions VALUES ('ap-ro','own','s1','desktop','reject',NULL,@c,@c,1000100,'')"],
        "UPDATE approval_decisions SET decision='approve'"),
    attack("approval_decisions_no_delete", "hapus keputusan", &[ASK_READ, SAY_READ], "DELETE FROM approval_decisions"),
    attack("approval_decisions_no_delete", "timpa penolakan lewat REPLACE",
        &[ASK_READ, "INSERT INTO approval_decisions VALUES ('ap-ro','own','s1','desktop','reject',NULL,@c,@c,1000100,'')"],
        "INSERT OR REPLACE INTO approval_decisions VALUES ('ap-ro','own','s1','desktop','approve',NULL,@c,@c,1000200,'')"),
    attack("approval_state_follows_decision", "tandai disetujui tanpa keputusan", &[ASK_PLAN],
        "UPDATE approval_requests SET state='approved'"),
    attack("approval_state_follows_decision", "konsumsi tanpa keputusan", &[ASK_PLAN],
        "UPDATE approval_requests SET state='consumed', consumed_at_ms=1000200"),
    attack("approval_state_follows_decision", "setujui setelah ditolak",
        &[ASK_READ, "INSERT INTO approval_decisions VALUES ('ap-ro','own','s1','desktop','reject',NULL,@c,@c,1000100,'');
           UPDATE approval_requests SET state='rejected';"],
        "UPDATE approval_requests SET state='approved'"),
    attack("approval_state_follows_decision", "pakai ulang persetujuan",
        &[ASK_READ, SAY_READ, USE_ALL], "UPDATE approval_requests SET state='approved', consumed_at_ms=NULL"),
    attack("step_dispatch_needs_plan", "langkah berjalan tanpa rencana disetujui", &[RUNNING],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-read'"),
    attack("step_dispatch_needs_plan", "rencana disetujui tetapi belum dikonsumsi", &[ASK_READ, SAY_READ, RUNNING],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-ro'"),
    attack("step_dispatch_needs_own_approval", "tulis hanya dengan persetujuan rencana",
        &[ASK_PLAN, SAY_PLAN, USE_ALL, RUNNING, FIRST_DONE],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-write'"),
    attack("step_dispatch_needs_own_approval", "kirim memakai persetujuan langkah tulis",
        &[ASK_PLAN, SAY_PLAN, ASK_WRITE, SAY_WRITE, USE_ALL, RUNNING, FIRST_DONE, WRITE_DONE],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-send'"),
    attack("workflow_steps_in_order", "lompati langkah yang belum selesai",
        &[ASK_PLAN, SAY_PLAN, ASK_WRITE, SAY_WRITE, USE_ALL, RUNNING],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-write'"),
    attack("workflow_steps_in_order", "lanjut setelah langkah yang belum pasti",
        &[ASK_PLAN, SAY_PLAN, ASK_WRITE, SAY_WRITE, USE_ALL, RUNNING,
          "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-read';
           UPDATE workflow_step_runs SET status='needs_confirmation' WHERE id='st-read';"],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-write'"),
    attack("workflow_runs_start_once", "perpanjang waktu run", &["UPDATE workflow_runs SET started_at_ms=5 WHERE id='wr'"],
        "UPDATE workflow_runs SET started_at_ms=9 WHERE id='wr'"),
    attack("workflow_runs_end_once", "hidupkan run yang diblokir",
        &["UPDATE workflow_runs SET status='blocked', finished_at_ms=9 WHERE id='wr'"],
        "UPDATE workflow_runs SET status='running' WHERE id='wr'"),
    attack("workflow_runs_end_once", "lanjutkan run yang efeknya belum pasti",
        &["UPDATE workflow_runs SET status='needs_confirmation', finished_at_ms=9 WHERE id='wr'"],
        "UPDATE workflow_runs SET status='queued' WHERE id='wr'"),
    attack("automation_targets_new_grant_proof", "daftarkan aplikasi aktif dengan bukti aplikasi lain", &[],
        "INSERT INTO automation_targets (@kolom) VALUES ('x','macos','app','A',NULL,'standard','T','{}','[]',1,'own','pp-grant',1,1)"),
    attack("automation_targets_grant_proof", "aktifkan aplikasi dengan bukti aplikasi lain", &[ENABLE],
        "UPDATE automation_targets SET enabled=1, grant_proof_id='pp-grant', grant_version=2 WHERE id='x'"),
    attack("automation_targets_grant_proof", "aktifkan aplikasi dengan bukti untuk tujuan lain", &[ENABLE],
        "UPDATE automation_targets SET enabled=1, grant_proof_id='pp-run', grant_version=2 WHERE id='x'"),
    attack("automation_targets_change_is_visible", "tambah aksi tanpa versi izin baru", &[],
        "UPDATE automation_targets SET allowed_actions_json='[\"ui.invoke\"]' WHERE id='tg'"),
    attack("automation_targets_change_is_visible", "ganti penanda tangan tanpa versi izin baru", &[],
        "UPDATE automation_targets SET signer_identity='LAIN' WHERE id='tg'"),
    attack("automation_targets_change_is_visible", "matikan lalu aktifkan lagi dengan versi lama",
        &["UPDATE automation_targets SET enabled=0 WHERE id='tg'"],
        "UPDATE automation_targets SET enabled=1 WHERE id='tg'"),
    attack("step_dispatch_needs_live_target", "aplikasi target sudah dinonaktifkan",
        &[ASK_READ, SAY_READ, USE_ALL, RUNNING, "UPDATE automation_targets SET enabled=0"],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-ro'"),
    attack("step_dispatch_needs_live_target", "izin aplikasi target sudah berubah",
        &[ASK_READ, SAY_READ, USE_ALL, RUNNING, "UPDATE automation_targets SET grant_version=2"],
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-ro'"),
    attack("tasks_follow_the_path", "tandai disetujui tanpa ditinjau", &[],
        "UPDATE tasks SET status='approved' WHERE id='tk-gguf'"),
    attack("tasks_follow_the_path", "buka lagi tugas yang sudah disetujui",
        &["UPDATE tasks SET status='approved' WHERE id='tk-good'"],
        "UPDATE tasks SET status='queued' WHERE id='tk-good'"),
    attack("task_runs_need_prerequisites", "run dengan prasyarat yang belum disetujui",
        &["INSERT INTO task_dependencies VALUES ('tk-good','tk-done','p')"],
        "INSERT INTO task_runs VALUES ('x','tk-good','p','ag','own','ready','queued','rules',NULL,NULL,NULL,NULL,NULL,0,NULL,'{}','k2',1,NULL,NULL,NULL,NULL)"),
    attack("task_runs_end_once", "hidupkan run yang sudah selesai", &[],
        "UPDATE task_runs SET status='running', finished_at_ms=NULL WHERE id='r-done'"),
    attack("model_calls_dispatch_once", "kirim ulang panggilan yang sudah selesai", &[CALL_ENDED],
        "UPDATE model_calls SET status='dispatched' WHERE id='c-gguf'"),
    attack("model_calls_dispatch_once", "kirim untuk run yang sudah dibatalkan",
        &["UPDATE task_runs SET status='cancelled', finished_at_ms=2 WHERE id='r-gguf'"],
        "UPDATE model_calls SET status='dispatched', dispatched_at_ms=3 WHERE id='c-gguf'"),
    attack("tasks_deleted_only_from_archive", "hapus tugas yang sedang dikerjakan", &[],
        "UPDATE tasks SET deleted_at_ms=1 WHERE id='tk-gguf'"),
    attack("tasks_stay_deleted", "isi lagi tugas yang dihapus", &[TASK_GONE],
        "UPDATE tasks SET title='lain' WHERE id='tk-good'"),
    attack("projects_deleted_only_from_archive", "hapus proyek yang masih dipakai", &[],
        "UPDATE projects SET deleted_at_ms=1 WHERE id='p'"),
    attack("projects_stay_deleted", "buka lagi proyek yang dihapus", &[PROJECT_GONE],
        "UPDATE projects SET deleted_at_ms=NULL WHERE id='p'"),
    attack("documents_stay_deleted", "kembalikan dokumen yang dihapus", &[DOCUMENT_GONE],
        "UPDATE documents SET deleted_at_ms=NULL WHERE id='d'"),
    attack("document_versions_immutable", "kosongkan dokumen yang belum dihapus", &[],
        "UPDATE document_versions SET content_text='' WHERE id='dv'"),
    attack("document_versions_immutable", "tulis isi lain ke dokumen yang dihapus", &[DOCUMENT_GONE],
        "UPDATE document_versions SET content_text='lain' WHERE id='dv'"),
    attack("document_versions_immutable", "ganti digest dokumen yang dihapus", &[DOCUMENT_GONE],
        "UPDATE document_versions SET content_text='', content_sha256=@1 WHERE id='dv'"),
    attack("task_results_immutable", "kosongkan hasil tugas yang masih ada", &[],
        "UPDATE task_results SET result_text='' WHERE run_id='r-good'"),
    attack("task_results_immutable", "tulis hasil lain ke tugas yang dihapus", &[TASK_GONE],
        "UPDATE task_results SET result_text='lain' WHERE run_id='r-good'"),
    attack("task_reviews_immutable", "ganti keputusan pada tugas yang dihapus", &[TASK_GONE],
        "UPDATE task_reviews SET note='', decision='revision_requested' WHERE id='rv-yes'"),
    attack("task_runs_snapshot_immutable", "kosongkan salinan tugas yang masih ada", &[],
        "UPDATE task_runs SET model_ref='lain', snapshot_json='{}' WHERE id='r-good'"),
    attack("task_runs_snapshot_immutable", "ganti model pada tugas yang dihapus", &[TASK_GONE],
        "UPDATE task_runs SET model_ref='lain', snapshot_json='{}' WHERE id='r-good'"),
    attack("workflow_versions_immutable", "ganti pembuat workflow di proyek yang dihapus", &[PROJECT_GONE],
        "UPDATE workflow_versions SET created_by='rev' WHERE id='v-ok'"),
    attack("workflow_runs_plan_immutable", "ganti digest rencana di proyek yang dihapus", &[PROJECT_GONE],
        "UPDATE workflow_runs SET plan_digest=@1 WHERE id='wr'"),
    attack("document_versions_immutable", "ubah isi versi dokumen", &[],
        "UPDATE document_versions SET content_text='lain' WHERE id='dv'"),
    attack("run_context_immutable", "geser cuplikan setelah run dibuat",
        &["INSERT INTO documents VALUES ('d2','p','D','text',1,NULL);
           INSERT INTO document_versions VALUES ('dv2','d2','p',1,'isi',@0,1,3);
           INSERT INTO run_context VALUES ('r-gguf','p','dv2',1,0,3);"],
        "UPDATE run_context SET end_scalar=2"),
    attack("task_results_immutable", "ubah hasil yang sedang ditinjau", &[],
        "UPDATE task_results SET result_text='lain' WHERE run_id='r-done'"),
    attack("task_reviews_immutable", "ubah penolakan menjadi persetujuan hasil", &[],
        "UPDATE task_reviews SET decision='approved' WHERE id='rv-no'"),
    attack("task_reviews_stay", "hapus keputusan hasil", &[], "DELETE FROM task_reviews WHERE id='rv-no'"),
    attack("task_reviews_stay", "timpa keputusan hasil lewat REPLACE", &[],
        "INSERT OR REPLACE INTO task_reviews VALUES ('rv-no','r-done','tk-done','rev','approved','',1)"),
    attack("xp_events_immutable", "naikkan XP", &[XP], "UPDATE xp_events SET points=900"),
    attack("xp_events_stay", "hapus XP lalu beri lagi", &[XP], "DELETE FROM xp_events"),
    attack("usage_receipts_immutable", "ubah laporan pemakaian", &[CALL_ENDED, RECEIPT],
        "UPDATE usage_receipts SET output_tokens=1"),
    attack("usage_receipts_stay", "hapus laporan pemakaian", &[CALL_ENDED, RECEIPT], "DELETE FROM usage_receipts"),
];

/// Batas pada kolom dan relasi: nilai terlarang ditolak, nilai sah yang hanya berbeda di satu hal diterima.
const REGISTRY_LIMITS: &[(&str, &str, &str)] = &[
    (
        "akses workspace tenant lain",
        "INSERT INTO workspace_access VALUES ('w2','iss','t2','p1',1)",
        "INSERT INTO workspace_access VALUES ('w2','iss','t2','p2',1)",
    ),
    (
        "rute workspace dengan tenant palsu",
        "INSERT INTO workspace_access VALUES ('w2','iss','t1','p1',1)",
        "INSERT INTO workspace_access VALUES ('w1','iss','t1','p1',1)",
    ),
    (
        "masa tenggang lebih dari 7 hari",
        "INSERT INTO sso_sessions VALUES ('b','p1','offline_grace',NULL,NULL,'none',1,1,1,604800002,1)",
        "INSERT INTO sso_sessions VALUES ('b','p1','offline_grace',NULL,NULL,'none',1,1,1,604800001,1)",
    ),
    (
        "jam tertinggi di belakang verifikasi",
        "INSERT INTO sso_sessions VALUES ('b','p1','online',NULL,NULL,'none',1,1,5,5,4)",
        "INSERT INTO sso_sessions VALUES ('b','p1','online',NULL,NULL,'none',1,1,5,5,5)",
    ),
    (
        "dua sesi hidup",
        "INSERT INTO sso_sessions VALUES ('b','p1','online',NULL,NULL,'none',1,1,1,1,1),('c','p2','offline_grace',NULL,NULL,'none',1,1,1,1,1)",
        "INSERT INTO sso_sessions VALUES ('b','p1','online',NULL,NULL,'none',1,1,1,1,1),('c','p2','signed_out',NULL,NULL,'none',1,1,1,1,1)",
    ),
];

const WORKSPACE_LIMITS: &[(&str, &str, &str)] = &[
    (
        "frasa yang menjadi perintah chat",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','/run laporan','/run laporan','Rangkum.',1000300)",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','Laporan','Rangkum /run.',1000300)",
    ),
    (
        "frasa yang tampil sebagai perintah chat",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','/laporan','Rangkum.',1000300)",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','Laporan','Rangkum /run.',1000300)",
    ),
    (
        "tulisan panjang yang menjadi perintah chat",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','laporan','/run laporan',1000300)",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','Laporan','Rangkum /run.',1000300)",
    ),
    (
        "perintah chat di balik baris kosong",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','laporan',char(10)||'/run laporan',1000300)",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','Laporan','Rangkum /run.',1000300)",
    ),
    (
        "dua arti untuk satu frasa",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','laporan','Rangkum.',1000300), ('44444444-4444-7444-8444-444444444444','laporan','Laporan','Hapus.',1000300)",
        "INSERT INTO phrases VALUES ('33333333-3333-7333-8333-333333333333','laporan','Laporan','Rangkum /run.',1000300)",
    ),
    (
        "agen yang dikeluarkan masih aktif",
        "UPDATE agents SET archived_at_ms=1 WHERE id='ag'",
        "UPDATE agents SET archived_at_ms=1, active=0 WHERE id='ag'",
    ),
    (
        "dua peran bernama sama",
        "INSERT INTO agent_roles VALUES ('x','Riset','','',1,NULL,1,1),('y','RISET','','',1,NULL,1,1)",
        "INSERT INTO agent_roles VALUES ('x','Riset','','',1,1,1,1),('y','RISET','','',1,NULL,1,1)",
    ),
    (
        "dua bot dalam satu ruang kerja",
        "INSERT INTO telegram_connections VALUES ('x','78','vault:x','{}','pairing',0,1,'lain_bot',NULL,NULL)",
        "UPDATE telegram_connections SET state='revoked';
         INSERT INTO telegram_connections VALUES ('x','78','vault:x','{}','pairing',0,1,'lain_bot',NULL,NULL)",
    ),
    (
        "dua chat untuk satu bot",
        "INSERT INTO telegram_pairings VALUES ('x','tc','own','9','9',0,'pp-bot2','active',1000001,'',NULL)",
        "UPDATE telegram_pairings SET state='revoked';
         INSERT INTO telegram_pairings VALUES ('x','tc','own','9','9',0,'pp-bot2','active',1000001,'',NULL)",
    ),
    (
        "alasan berhenti yang tidak dikenal",
        "UPDATE telegram_connections SET blocked_code='lain'",
        "UPDATE telegram_connections SET blocked_code='conflict'",
    ),
    (
        "dua run otomasi sekaligus",
        "UPDATE workflow_runs SET started_at_ms=5",
        "UPDATE workflow_runs SET started_at_ms=5, finished_at_ms=6 WHERE id='wr';
         UPDATE workflow_runs SET started_at_ms=5 WHERE id='wr-ro'",
    ),
    (
        "satu run dilanjutkan dua kali",
        "UPDATE workflow_runs SET status='blocked', finished_at_ms=9 WHERE id='wr';
         INSERT INTO workflow_runs VALUES
           ('a','v-ok','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,'wr',0,NULL,NULL,NULL),
           ('b','v-ok','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,'wr',0,NULL,NULL,NULL)",
        "UPDATE workflow_runs SET status='blocked', finished_at_ms=9;
         INSERT INTO workflow_runs VALUES
           ('a','v-ok','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,'wr',0,NULL,NULL,NULL),
           ('b','v-ok','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL,NULL,NULL,'wr-ro',0,NULL,NULL,NULL)",
    ),
    (
        "dua permintaan persetujuan yang terbuka",
        "INSERT INTO approval_requests VALUES ('x','wr-ro',NULL,'plan','read_only',@c,@c,'pending',0,'s1',3,1000000,1300000,NULL),
           ('y','wr-ro',NULL,'plan','read_only',@c,@c,'pending',0,'s1',3,1000000,1300000,NULL)",
        "INSERT INTO approval_requests VALUES ('x','wr-ro',NULL,'plan','read_only',@c,@c,'pending',0,'s1',3,1000000,1300000,NULL);
         UPDATE approval_requests SET state='expired' WHERE id='x';
         INSERT INTO approval_requests VALUES ('y','wr-ro',NULL,'plan','read_only',@c,@c,'pending',0,'s1',3,1000000,1300000,NULL)",
    ),
    (
        "aplikasi aktif tanpa bukti kehadiran",
        "DROP TRIGGER automation_targets_new_grant_proof;
         INSERT INTO automation_targets (@kolom) VALUES ('x','macos','app','A',NULL,'standard','T','{}','[]',1,'own',NULL,1,1)",
        "INSERT INTO automation_targets (@kolom) VALUES ('x','macos','app','A',NULL,'standard','T','{}','[]',1,'own','pp-x',1,1)",
    ),
    (
        "cloud tanpa bukti kehadiran",
        "UPDATE workspace_preferences SET cloud_proof_id=NULL",
        "UPDATE workspace_preferences SET cloud_proof_id=NULL, egress_mode='local_only'",
    ),
    (
        "bukti kehadiran lebih dari 5 menit",
        "INSERT INTO presence_proofs VALUES ('x','own','s1','os_local_auth','automation_run','wr',1,300002)",
        "INSERT INTO presence_proofs VALUES ('x','own','s1','os_local_auth','automation_run','wr',1,300001)",
    ),
    (
        "aplikasi terlarang diaktifkan",
        "INSERT INTO automation_targets (@kolom) VALUES ('x','macos','com.apple.Terminal','A',NULL,'blocked','T','{}','[]',1,'own','pp-x',1,1)",
        "INSERT INTO automation_targets (@kolom) VALUES ('x','macos','com.apple.Terminal','A',NULL,'blocked','T','{}','[]',1,'own','pp-x',0,1)",
    ),
    (
        "aplikasi tanpa penanda tangan diaktifkan",
        "INSERT INTO automation_targets (@kolom) VALUES ('x','linux','app',NULL,NULL,'standard','T','{}','[]',1,'own','pp-x',1,1)",
        "INSERT INTO automation_targets (@kolom) VALUES ('x','linux','app',NULL,@1,'standard','T','{}','[]',1,'own','pp-x',1,1)",
    ),
    (
        "aksi bebas di luar daftar",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'shell.run','ui_write','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',4)",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'ui.invoke','ui_write','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',4)",
    ),
    (
        "aksi tulis mengaku baca",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'ui.invoke','read_only','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',4)",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'ui.read','read_only','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',4)",
    ),
    (
        "klik layar mengaku ringan",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'ui.invoke','ui_write','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'screen',4)",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'ui.invoke','external_send','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'screen',4)",
    ),
    (
        "ketikan layar mengaku ringan",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'ui.set_text','ui_write','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'screen',4)",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'ui.set_text','external_send','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'screen',4)",
    ),
    (
        "aksi yang tidak punya cara lewat layar",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'app.launch','ui_write','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'screen',4)",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',4,'app.launch','ui_write','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',4)",
    ),
    (
        "dua workflow dari satu usulan",
        "INSERT INTO plan_suggestions VALUES ('r-done','v-model');
         INSERT INTO workflow_versions VALUES ('v3','wf',3,'own','model_suggestion',NULL,NULL,'{}',@4,1);
         INSERT INTO plan_suggestions VALUES ('r-done','v3')",
        "INSERT INTO plan_suggestions VALUES ('r-done','v-model');
         INSERT INTO workflow_versions VALUES ('v3','wf',3,'own','model_suggestion',NULL,NULL,'{}',@4,1)",
    ),
    (
        "langkah kendali ke-61",
        "UPDATE task_runs SET status='running', started_at_ms=1 WHERE id='r-kk';
         INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, created_at_ms)
         VALUES ('ks','r-kk',61,'ui.read','{}',@2,'ready',1)",
        "UPDATE task_runs SET status='running', started_at_ms=1 WHERE id='r-kk';
         INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, created_at_ms)
         VALUES ('ks','r-kk',60,'ui.read','{}',@2,'ready',1)",
    ),
    (
        "aksi kendali di luar daftar",
        "UPDATE task_runs SET status='running', started_at_ms=1 WHERE id='r-kk';
         INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, created_at_ms)
         VALUES ('ks','r-kk',1,'shell.run','{}',@2,'ready',1)",
        "UPDATE task_runs SET status='running', started_at_ms=1 WHERE id='r-kk';
         INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, created_at_ms)
         VALUES ('ks','r-kk',1,'ui.read','{}',@2,'ready',1)",
    ),
    (
        "dua langkah kendali sekaligus",
        "UPDATE task_runs SET status='running', started_at_ms=1 WHERE id='r-kk';
         INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, created_at_ms)
         VALUES ('ks','r-kk',1,'ui.read','{}',@2,'ready',1),('ks2','r-kk',2,'ui.read','{}',@2,'waiting',1)",
        "UPDATE task_runs SET status='running', started_at_ms=1 WHERE id='r-kk';
         INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, created_at_ms)
         VALUES ('ks','r-kk',1,'ui.read','{}',@2,'ready',1),('ks2','r-kk',2,'ui.read','{}',@2,'refused',1)",
    ),
    (
        "langkah ke-21",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',21,'ui.read','read_only','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',20)",
        "INSERT INTO workflow_step_runs VALUES ('x','wr',20,'ui.read','read_only','tg',1,@6,@7,NULL,'pending','{}',NULL,NULL,'ui',20)",
    ),
    (
        "Telegram untuk rencana yang menulis",
        "INSERT INTO approval_requests VALUES ('x','wr',NULL,'plan','external_send',@5,@5,'pending',1,'s1',3,1000000,1300000,NULL)",
        "INSERT INTO approval_requests VALUES ('x','wr-ro',NULL,'plan','read_only',@c,@c,'pending',1,'s1',3,1000000,1300000,NULL)",
    ),
    (
        "persetujuan lebih dari 5 menit",
        "INSERT INTO approval_requests VALUES ('x','wr-ro',NULL,'plan','read_only',@c,@c,'pending',0,'s1',3,1000000,1300001,NULL)",
        "INSERT INTO approval_requests VALUES ('x','wr-ro',NULL,'plan','read_only',@c,@c,'pending',0,'s1',3,1000000,1300000,NULL)",
    ),
    (
        "persetujuan pengiriman lebih dari 30 menit",
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800001,NULL,'pp-eg')",
        "INSERT INTO egress_approvals VALUES ('eg','r-cloud','own','s1',@1,1000000,2800000,NULL,'pp-eg')",
    ),
    (
        "alamat dasar untuk provider lain",
        "INSERT INTO model_profiles VALUES ('x','X','cloud','anthropic','m','vault:3',NULL,'{}',1,1,1,'https://ai.contoh.com','pp-m3')",
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,1,'https://ai.contoh.com','pp-m3')",
    ),
    (
        "alamat dasar tanpa HTTPS",
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,1,'http://ai.contoh.com','pp-m3')",
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,1,'https://ai.contoh.com:8443/a_b/v1.0~x-y','pp-m3')",
    ),
    (
        "alamat dasar yang menyamarkan hostnya",
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,1,'https://api.openai.com%40jahat.com','pp-m3')",
        "INSERT INTO model_profiles VALUES ('x','X','cloud','openai','m','vault:3',NULL,'{}',1,1,1,'https://jahat.com','pp-m3')",
    ),
    (
        "dua run aktif untuk satu tugas",
        "INSERT INTO task_runs VALUES ('x','tk-rules','p','ag','own','ready','queued','rules',NULL,NULL,NULL,NULL,NULL,0,NULL,'{}','k2',1,NULL,NULL,NULL,NULL)",
        "INSERT INTO task_runs VALUES ('x','tk-rules','p','ag','own','ready','cancelled','rules',NULL,NULL,NULL,NULL,NULL,0,NULL,'{}','k2',1,NULL,NULL,NULL,NULL)",
    ),
    (
        "saat yang sama dipakai dua kali",
        "INSERT INTO schedules VALUES ('sc','p','own','task',NULL,'T','{}','daily 09:00 UTC',1,'active',1000,1,1,1);
         INSERT INTO schedule_fires VALUES ('sc',1000,1001,'missed','late',0,NULL,NULL),('sc',1000,1002,'missed','late',0,NULL,NULL)",
        "INSERT INTO schedules VALUES ('sc','p','own','task',NULL,'T','{}','daily 09:00 UTC',1,'active',1000,1,1,1);
         INSERT INTO schedule_fires VALUES ('sc',1000,1001,'missed','late',0,NULL,NULL),('sc',2000,2002,'missed','late',0,NULL,NULL)",
    ),
    (
        "jadwal aktif tanpa waktu berikutnya",
        "INSERT INTO schedules VALUES ('sc','p','own','task',NULL,'T','{}','daily 09:00 UTC',1,'active',NULL,1,1,1)",
        "INSERT INTO schedules VALUES ('sc','p','own','task',NULL,'T','{}','daily 09:00 UTC',1,'paused',NULL,1,1,1)",
    ),
    (
        "tenggat yang bukan tanggal",
        "UPDATE tasks SET due_on='2026-02-30' WHERE id='tk-done'",
        "UPDATE tasks SET due_on='2026-02-28' WHERE id='tk-done'",
    ),
    (
        "prioritas yang tidak dikenal",
        "UPDATE tasks SET priority='urgent' WHERE id='tk-done'",
        "UPDATE tasks SET priority='high' WHERE id='tk-done'",
    ),
    (
        "run cloud tanpa digest isi",
        "INSERT INTO task_runs VALUES ('x','tk-done','p','ag','own','ready','queued','cloud','mp-cloud',1,'m',1,1,1,NULL,'{}','k2',1,NULL,NULL,NULL,NULL)",
        "INSERT INTO task_runs VALUES ('x','tk-done','p','ag','own','ready','queued','cloud','mp-cloud',1,'m',1,1,1,@1,'{}','k2',1,NULL,NULL,NULL,NULL)",
    ),
    (
        "dokumen proyek lain sebagai konteks",
        "INSERT INTO run_context VALUES ('r-gguf','p','dv',1,0,3)",
        "INSERT INTO documents VALUES ('d2','p','D','text',1,NULL);
         INSERT INTO document_versions VALUES ('dv2','d2','p',1,'isi',@0,1,3);
         INSERT INTO run_context VALUES ('r-gguf','p','dv2',1,0,3)",
    ),
    (
        "jenis pekerjaan yang tidak dikenal",
        "UPDATE tasks SET template_key='shell' WHERE id='tk-good'",
        "UPDATE tasks SET template_key='brief' WHERE id='tk-good'",
    ),
    (
        "XP kedua untuk tugas yang sama",
        "INSERT INTO xp_events VALUES ('x','tk-good','rv-yes','ag','selesai',10,1),('y','tk-good','rv-yes','ag','selesai',10,1)",
        "INSERT INTO xp_events VALUES ('x','tk-good','rv-yes','ag','selesai',10,1)",
    ),
    (
        "keputusan kedua untuk run yang sama",
        "INSERT INTO task_reviews VALUES ('x','r-done','tk-done','rev','approved','',1)",
        "INSERT INTO task_results VALUES ('r-gguf','text/plain','h',@2,1);
         INSERT INTO task_reviews VALUES ('x','r-gguf','tk-gguf','rev','approved','',1)",
    ),
];

/// Menjalankan `body` lalu mengembalikan database ke keadaan semula.
fn isolated<T>(conn: &Connection, body: impl FnOnce() -> T) -> T {
    conn.execute_batch("SAVEPOINT s").unwrap();
    let out = body();
    conn.execute_batch("ROLLBACK TO s; RELEASE s").unwrap();
    out
}

fn message_of(conn: &Connection, trigger: &str) -> String {
    let body: String = conn
        .query_row("SELECT sql FROM sqlite_master WHERE type='trigger' AND name=?1", [trigger], |r| r.get(0))
        .unwrap_or_else(|_| panic!("trigger {trigger} tidak ada"));
    body.split_once("RAISE(ABORT, '").and_then(|(_, tail)| tail.split_once("')")).unwrap().0.to_owned()
}

fn check(conn: &Connection, attacks: &[Attack], limits: &[(&str, &str, &str)]) {
    for a in attacks {
        let run = |without_trigger: bool| {
            isolated(conn, || {
                for step in a.before {
                    conn.execute_batch(&sql(step)).unwrap_or_else(|e| panic!("persiapan '{}': {e}", a.name));
                }
                if without_trigger {
                    conn.execute_batch(&format!("DROP TRIGGER {}", a.trigger)).unwrap();
                }
                conn.execute_batch(&sql(a.attack)).map_err(|e| e.to_string())
            })
        };
        let refused = run(false).expect_err(a.name);
        assert!(
            refused.contains(&message_of(conn, a.trigger)),
            "'{}' ditolak alasan lain: {refused}",
            a.name
        );
        run(true).unwrap_or_else(|e| panic!("'{}' tetap ditolak tanpa {}: {e}", a.name, a.trigger));
    }
    for (name, forbidden, allowed) in limits {
        let refused = isolated(conn, || conn.execute_batch(&sql(forbidden))).expect_err(name).to_string();
        assert!(refused.contains("constraint failed"), "'{name}' ditolak alasan lain: {refused}");
        isolated(conn, || conn.execute_batch(&sql(allowed)))
            .unwrap_or_else(|e| panic!("'{name}' versi sah: {e}"));
    }
}

fn triggers(conn: &Connection) -> BTreeSet<String> {
    let mut found = conn.prepare("SELECT name FROM sqlite_master WHERE type='trigger'").unwrap();
    found.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

fn registry(dir: &tempfile::TempDir) -> Registry {
    let registry = Registry::open(dir.path(), &MemoryVault::default()).unwrap();
    registry.connection().execute_batch(&sql(REGISTRY)).unwrap();
    registry
}

fn workspace(dir: &tempfile::TempDir) -> Workspace {
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let ws = Workspace::create(dir.path(), &MemoryVault::default(), &binding, 1).unwrap();
    ws.connection().execute_batch(&sql(WORKSPACE)).unwrap();
    ws.connection().execute_batch(&sql(CONTROLLED)).unwrap();
    ws
}

#[test]
fn registry_attacks_are_refused_by_the_named_control() {
    let dir = tempfile::tempdir().unwrap();
    check(registry(&dir).connection(), REGISTRY_ATTACKS, REGISTRY_LIMITS);
}

#[test]
fn workspace_attacks_are_refused_by_the_named_control() {
    let dir = tempfile::tempdir().unwrap();
    check(workspace(&dir).connection(), WORKSPACE_ATTACKS, WORKSPACE_LIMITS);
}

/// Trigger baru tanpa serangan di sini menggagalkan tes ini.
#[test]
fn every_trigger_has_an_attack() {
    let dir = tempfile::tempdir().unwrap();
    let mut untested = triggers(registry(&dir).connection());
    untested.extend(triggers(workspace(&dir).connection()));
    for a in REGISTRY_ATTACKS.iter().chain(WORKSPACE_ATTACKS) {
        untested.remove(a.trigger);
    }
    // Tiga yang pertama mengisi indeks pencarian. Yang terakhir tumpang tindih dengan batas panggilan, diuji di bawah.
    let known = [
        "document_versions_fts_blank",
        "document_versions_fts_delete",
        "document_versions_fts_insert",
        "model_calls_require_model_run",
    ];
    assert_eq!(untested.iter().map(String::as_str).collect::<Vec<_>>(), known);
}

#[test]
fn a_rules_task_can_never_call_a_model() {
    let dir = tempfile::tempdir().unwrap();
    let ws = workspace(&dir);
    let call = "INSERT INTO model_calls VALUES ('x','r-rules',1,'openai','s',NULL,'m','prepared','pending',1,NULL,NULL)";
    for dropped in ["model_calls_require_model_run", "model_calls_within_limit"] {
        let result = isolated(ws.connection(), || {
            ws.connection().execute_batch(&format!("DROP TRIGGER {dropped}")).unwrap();
            ws.connection().execute_batch(call)
        });
        assert!(result.is_err(), "tanpa {dropped} masih harus ada satu penahan");
    }
}

/// Tanpa jalur sah, penolakan di atas tidak membuktikan apa pun.
#[test]
fn the_approved_path_works_from_plan_to_effect() {
    let dir = tempfile::tempdir().unwrap();
    let ws = workspace(&dir);
    let steps = [
        ASK_PLAN,
        ASK_WRITE,
        ASK_SEND,
        SAY_PLAN,
        SAY_WRITE,
        SAY_SEND,
        USE_ALL,
        RUNNING,
        FIRST_DONE,
        WRITE_DONE,
        "UPDATE workflow_step_runs SET status='dispatching' WHERE id='st-send';
         UPDATE workflow_step_runs SET status='needs_confirmation' WHERE id='st-send';
         UPDATE workflow_step_runs SET status='verified' WHERE id='st-send';",
        CHAT_MAY_APPROVE,
        ASK_CHAT,
        BUTTON,
        PRESSED,
        SAY_CHAT,
        "UPDATE telegram_outbox SET status='sending'; UPDATE telegram_outbox SET status='sent', telegram_message_id='1';",
        EGRESS,
        SEND_CLOUD,
        "INSERT INTO usage_receipts VALUES ('c-cloud','provider_reported',10,5,2,NULL,1,'{}',1);
         INSERT INTO xp_events VALUES ('x','tk-good','rv-yes','ag','selesai',10,1);
         INSERT INTO audit_events VALUES (NULL,'a3','member','own','s1','x','y',NULL,'allowed','{}',1,@b,@e);
         INSERT INTO audit_checkpoints VALUES (1,@a,1);
         DELETE FROM audit_events WHERE sequence=1;",
    ];
    for step in steps {
        ws.connection().execute_batch(&sql(step)).unwrap_or_else(|e| panic!("{e}\n{step}"));
    }
}

/// Chat yang mengelola tim menyetujui langkah tulis, pengiriman ke cloud, dan penugasan antaragen.
#[test]
fn a_chat_in_charge_works_from_question_to_effect() {
    let dir = tempfile::tempdir().unwrap();
    let ws = workspace(&dir);
    let steps = [
        IN_CHARGE,
        ASK_PLAN,
        SAY_PLAN,
        ASK_WRITE,
        ASKED_THERE,
        WRITE_BUTTON,
        PRESSED,
        SAY_WRITE_CHAT,
        USE_ALL,
        RUNNING,
        FIRST_DONE,
        WRITE_DONE,
        CLOUD_BUTTON,
        CLOUD_PRESSED,
        CHAT_EGRESS,
        SEND_CLOUD,
        "INSERT INTO delegations VALUES ('tk-cloud','r-good',1);",
        "UPDATE chat_managers SET told_sequence=9;",
        RELEASED,
        UNPAIR,
    ];
    for step in steps {
        ws.connection().execute_batch(&sql(step)).unwrap_or_else(|e| panic!("{e}\n{step}"));
    }
}

/// Perintah dari chat yang mengelola tim menyetujui pembacaannya tanpa satu tombol pun.
#[test]
fn an_order_works_from_the_chat_to_the_reading() {
    let dir = tempfile::tempdir().unwrap();
    let ws = workspace(&dir);
    for step in [IN_CHARGE, DIRECT, ORDERED, READING, CARRIED, ASK_ORDER, SAY_ORDER, USE_ALL] {
        ws.connection().execute_batch(&sql(step)).unwrap_or_else(|e| panic!("{e}\n{step}"));
    }
}

/// Workspace dari sebelum alur tim dan balasan, dengan perintah, tombol, dan persetujuan dari chat. Semuanya tetap ada,
/// tombol yang sudah dipakai tetap terpakai, dan yang belum masih bisa ditekan.
#[test]
fn a_workspace_from_the_twenty_first_version_keeps_its_chat() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 21);
    let unused =
        "INSERT INTO chat_buttons VALUES (@c,'tp','tx','accept_result','r-done',@6,1000070,1300000,NULL);";
    let chat = [IN_CHARGE, CLOUD_BUTTON, CLOUD_PRESSED, CHAT_EGRESS, unused];
    let order = [DIRECT, ORDERED, READING, CARRIED, ASK_ORDER, SAY_ORDER, USE_ALL];
    for step in std::iter::once(WORKSPACE).chain(chat).chain(order) {
        old.connection().execute_batch(&sql(step)).unwrap_or_else(|e| panic!("{e}\n{step}"));
    }
    let tables = |conn: &Connection| -> Vec<(String, i64)> {
        let mut names = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").unwrap();
        let names: Vec<String> = names.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        let rows = |name: &String| conn.query_row(&format!("SELECT count(*) FROM {name}"), [], |r| r.get(0));
        names.into_iter().map(|name| (name.clone(), rows(&name).unwrap())).collect()
    };
    let had = tables(old.connection());
    drop(old);

    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let has = tables(new.connection());
    for kept in &had {
        assert!(has.contains(kept), "{kept:?} berubah");
    }
    let broken: i64 = new
        .connection()
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(broken, 0);
    let buttons = "SELECT group_concat(act || ':' || coalesce(used_at_ms, '-')) FROM \
                   (SELECT * FROM chat_buttons ORDER BY act)";
    let read: String = new.connection().query_row(buttons, [], |row| row.get(0)).unwrap();
    assert_eq!(read, "accept_result:-,send_cloud:1000100");
    let press = "UPDATE chat_buttons SET used_at_ms=1000100";
    assert!(new.connection().execute(&format!("{press} WHERE act='send_cloud'"), []).is_err());
    assert_eq!(new.connection().execute(&format!("{press} WHERE act='accept_result'"), []).unwrap(), 1);
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari sebelum Langsung baca. Tidak ada aplikasi lama yang tiba-tiba boleh dibaca tanpa ditanyakan.
#[test]
fn a_workspace_from_the_twentieth_version_still_asks_for_every_reading() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 20);
    old.connection().execute_batch(&sql(WORKSPACE)).unwrap();
    old.connection().execute_batch(&sql(IN_CHARGE)).unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let targets = "SELECT count(*) || '/' || sum(reads_on_request) FROM automation_targets WHERE enabled = 1";
    let read: String = new.connection().query_row(targets, [], |row| row.get(0)).unwrap();
    assert_eq!(read, "1/0");
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari sebelum Pantau layar. Kabar pantauannya masuk ke kotak yang sudah menyala, dan sumber lain tetap.
#[test]
fn a_workspace_from_the_twenty_sixth_version_hears_about_its_watches() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 26);
    old.ensure_sources(SourceKey::ALL, 1).unwrap();
    let before = |key: SourceKey| {
        let known = Policy::of(key).categories;
        known
            .into_iter()
            .filter(|c| !matches!(c, Category::VigilMet | Category::VigilEnded))
            .collect::<Vec<_>>()
    };
    for key in SourceKey::ALL {
        let policy = Policy { categories: before(*key), ..Policy::of(*key) };
        let set = "UPDATE notification_sources SET policy_json = ?1 WHERE source_key = ?2";
        assert_eq!(old.connection().execute(set, [policy.to_json(), key.as_str().into()]).unwrap(), 1);
    }
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    for source in new.sources().unwrap() {
        let mut wanted = before(source.key);
        if source.key == SourceKey::Cosmus {
            wanted.extend([Category::VigilMet, Category::VigilEnded]);
        }
        assert_eq!(source.policy.categories, wanted, "{:?}", source.key);
    }
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

#[test]
fn deleted_text_leaves_the_search_index() {
    let dir = tempfile::tempdir().unwrap();
    let ws = workspace(&dir);
    let hits = || -> i64 {
        let query = "SELECT count(*) FROM document_fts WHERE document_fts MATCH 'laporan'";
        ws.connection().query_row(query, [], |r| r.get(0)).unwrap()
    };
    assert_eq!(hits(), 1);
    ws.connection().execute_batch("DELETE FROM document_versions WHERE id='dv'").unwrap();
    assert_eq!(hits(), 0);
}

fn schema(conn: &Connection) -> Vec<(String, Option<String>)> {
    let mut found = conn.prepare("SELECT name, sql FROM sqlite_master ORDER BY name").unwrap();
    found.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/workspace/0001_inti.sql"),
    include_str!("../migrations/workspace/0002_otomasi.sql"),
    include_str!("../migrations/workspace/0003_pekerjaan.sql"),
    include_str!("../migrations/workspace/0004_cloud.sql"),
    include_str!("../migrations/workspace/0005_run_otomasi.sql"),
    include_str!("../migrations/workspace/0006_inbox.sql"),
    include_str!("../migrations/workspace/0007_telegram.sql"),
    include_str!("../migrations/workspace/0008_alamat.sql"),
    include_str!("../migrations/workspace/0009_layar.sql"),
    include_str!("../migrations/workspace/0010_kehadiran_cloud.sql"),
    include_str!("../migrations/workspace/0011_sambungan.sql"),
    include_str!("../migrations/workspace/0012_hasil_terpotong.sql"),
    include_str!("../migrations/workspace/0013_lanjutan.sql"),
    include_str!("../migrations/workspace/0014_hapus.sql"),
    include_str!("../migrations/workspace/0015_jadwal.sql"),
    include_str!("../migrations/workspace/0016_tenggat.sql"),
    include_str!("../migrations/workspace/0017_agen_dan_peran.sql"),
    include_str!("../migrations/workspace/0018_laporan_run.sql"),
    include_str!("../migrations/workspace/0019_telegram_tim.sql"),
    include_str!("../migrations/workspace/0020_lanjutkan_tugas.sql"),
    include_str!("../migrations/workspace/0021_langsung_baca.sql"),
    include_str!("../migrations/workspace/0022_alur_tim.sql"),
    include_str!("../migrations/workspace/0023_balasan.sql"),
    include_str!("../migrations/workspace/0024_pengetahuan.sql"),
    include_str!("../migrations/workspace/0025_kendali.sql"),
    include_str!("../migrations/workspace/0026_biaya.sql"),
    include_str!("../migrations/workspace/0027_pantau.sql"),
    include_str!("../migrations/workspace/0028_connector.sql"),
    include_str!("../migrations/workspace/0029_agen_luar.sql"),
    include_str!("../migrations/workspace/0030_rekam_layar.sql"),
    include_str!("../migrations/workspace/0031_frasa.sql"),
];

/// Membangun ulang database ini dengan migrasi sampai `version` saja. Isinya hanya identitas ruang kerjanya.
fn roll_back(conn: &Connection, version: usize) {
    let names = |kind: &str| -> Vec<String> {
        let query = "SELECT name FROM sqlite_master WHERE type = ?1 AND name NOT LIKE 'sqlite_%'";
        let mut found = conn.prepare(query).unwrap();
        found.query_map([kind], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    };
    conn.execute_batch("PRAGMA foreign_keys = OFF; CREATE TEMP TABLE kept AS SELECT * FROM workspace_meta;")
        .unwrap();
    for name in names("trigger") {
        conn.execute_batch(&format!("DROP TRIGGER {name}")).unwrap();
    }
    for name in names("view") {
        conn.execute_batch(&format!("DROP VIEW {name}")).unwrap();
    }
    for name in names("table") {
        conn.execute_batch(&format!("DROP TABLE IF EXISTS {name}")).unwrap();
    }
    for migration in &MIGRATIONS[..version] {
        conn.execute_batch(migration).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO workspace_meta SELECT * FROM kept; DROP TABLE kept; PRAGMA foreign_keys = ON;",
    )
    .unwrap();
    conn.pragma_update(None, "user_version", version).unwrap();
}

/// Database yang dibuka tanpa kode COSMUS, jadi migrasinya tidak ikut berjalan.
fn untouched(vault: &MemoryVault, id: &str, file: &Path) -> Connection {
    let key = stored_key(vault, &format!("workspace/{id}")).unwrap().unwrap();
    let hex: String = key.expose().iter().map(|byte| format!("{byte:02x}")).collect();
    let conn = Connection::open(file).unwrap();
    conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\"")).unwrap();
    conn
}

fn version_of(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap()
}

/// Versi lama menolak data yang sudah dinaikkan versi baru. Salinan dari sebelum itu adalah jalan pulangnya.
#[test]
fn an_upgrade_first_keeps_a_copy_that_the_previous_version_can_open() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id.clone(), issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    assert!(local_copies(dir.path(), &id).unwrap().is_empty(), "ruang kerja baru tidak punya versi lama");
    roll_back(old.connection(), 23);
    let before = schema(old.connection());
    drop(old);
    let live = dir.path().join("workspaces").join(&id);
    let artifact = "0198f3a0-0000-7000-8000-0000000000aa";
    fs::create_dir_all(live.join("artifacts")).unwrap();
    fs::write(live.join("artifacts").join(artifact), "isi hasil").unwrap();

    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    assert_eq!(version_of(new.connection()), i64::try_from(MIGRATIONS.len()).unwrap());
    let copies = local_copies(dir.path(), &id).unwrap();
    let [LocalCopy { kind: CopyKind::Automatic, at_ms }] = copies[..] else { panic!("{copies:?}") };
    let folder = dir.path().join("cadangan").join(&id).join(at_ms.to_string());
    let copy = untouched(&vault, &id, &folder.join("workspace.db"));
    assert_eq!((version_of(&copy), schema(&copy)), (23, before));
    assert_eq!(fs::read_to_string(folder.join("artifacts").join(artifact)).unwrap(), "isi hasil");

    // Memulihkannya menaikkan hasil pulihannya, bukan salinannya.
    drop(copy);
    let by = Actor { principal_id: "p", session_id: "s", now_ms: 1 };
    drop(StagedBackup::of_copy(dir.path(), &vault, &binding, copies[0], &by).unwrap());
    assert_eq!(version_of(&untouched(&vault, &id, &folder.join("workspace.db"))), 23);

    drop(new);
    drop(Workspace::open(dir.path(), &vault, &binding).unwrap());
    assert_eq!(local_copies(dir.path(), &id).unwrap(), copies, "yang sudah naik tidak disalin lagi");
}

#[test]
fn an_upgrade_without_its_copy_does_not_start() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id.clone(), issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 23);
    drop(old);
    // Tempat salinannya tidak bisa dibuat.
    fs::write(dir.path().join("cadangan"), "").unwrap();
    assert!(Workspace::open(dir.path(), &vault, &binding).is_err());
    let live = dir.path().join("workspaces").join(&id).join("workspace.db");
    assert_eq!(version_of(&untouched(&vault, &id, &live)), 23);
    fs::remove_file(dir.path().join("cadangan")).unwrap();
    Workspace::open(dir.path(), &vault, &binding).unwrap();
}

#[test]
fn the_known_schemas_count_every_migration() {
    let known = schemas();
    assert_eq!(known["registry"], REGISTRY_MIGRATIONS.len());
    assert_eq!(known["workspace"], MIGRATIONS.len());
    assert_eq!(known.contains_key("pilot"), cfg!(feature = "pilot"));
}

/// Registry dari sebelum penghentian dibedakan. Penghentian yang sedang berlaku dianggap keputusan orang.
#[test]
fn a_registry_from_the_sixth_version_ends_the_runs_it_knew() {
    for (is_engaged, epoch) in [(false, 5), (true, 8)] {
        let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
        let old = Registry::open(dir.path(), &vault).unwrap();
        registry_as_of(old.connection(), 6);
        old.connection()
            .execute_batch(&format!(
                "INSERT INTO automation_kill_switch VALUES (1,{is_engaged},{epoch},NULL,NULL,1);"
            ))
            .unwrap();
        drop(old);
        let new = Registry::open(dir.path(), &vault).unwrap();
        assert_eq!(new.automation_stop().unwrap(), (is_engaged, epoch + 1));
        assert_eq!(new.automation_call().unwrap(), (is_engaged, epoch + 1));
    }
}

/// Workspace dari sebelum run bisa dilanjutkan. Run lama tetap ada, dan nomor langkahnya sama dengan urutannya.
#[test]
fn a_workspace_from_the_twelfth_version_numbers_its_steps() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 12);
    old.connection().execute_batch(&before_resume(&sql(WORKSPACE))).unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let read = |query: &str| -> String { new.connection().query_row(query, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        read("SELECT group_concat(number) FROM workflow_step_runs WHERE workflow_run_id = 'wr'"),
        "1,2,3"
    );
    assert_eq!(
        read(
            "SELECT active_ms || coalesce(resumed_from, '-') || waiting_since_ms FROM workflow_runs WHERE id = 'wr'"
        ),
        "0-1"
    );
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari sebelum penghapusan ada. Isinya tetap utuh, dan kata yang dihapus sesudahnya hilang dari indeks.
#[test]
fn a_workspace_from_the_thirteenth_version_keeps_everything_until_it_is_deleted() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 13);
    old.connection().execute_batch(&sql(WORKSPACE)).unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let count = |query: &str| -> i64 { new.connection().query_row(query, [], |r| r.get(0)).unwrap() };
    assert_eq!(count("SELECT count(*) FROM tasks WHERE deleted_at_ms IS NULL"), 5);
    let words = "SELECT count(*) FROM document_fts WHERE document_fts MATCH 'laporan'";
    assert_eq!(count(words), 1);
    new.connection().execute_batch(DOCUMENT_GONE).unwrap();
    new.connection().execute_batch("UPDATE document_versions SET content_text='' WHERE id='dv'").unwrap();
    assert_eq!(count(words), 0);
    // Indeksnya sendiri tidak lagi memuat katanya.
    let raw = "SELECT count(*) FROM document_fts_data WHERE instr(block, CAST('laporan' AS BLOB)) > 0";
    assert_eq!(count(raw), 0);
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari sebelum jadwal ada. Tidak ada tugas lama yang tiba-tiba mulai sendiri atau punya tenggat.
#[test]
fn a_workspace_from_the_fourteenth_version_starts_nothing_by_itself() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 14);
    old.connection().execute_batch(&sql(WORKSPACE)).unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let count = |query: &str| -> i64 { new.connection().query_row(query, [], |r| r.get(0)).unwrap() };
    let calm =
        "SELECT count(*) FROM tasks WHERE starts_for IS NULL AND due_on IS NULL AND priority = 'normal'";
    assert_eq!(count(calm), 5);
    assert_eq!(count("SELECT count(*) FROM schedules"), 0);
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Fixture yang sama sebelum migrasi ketiga belas menambah kolom lanjutan.
fn before_resume(fixture: &str) -> String {
    let mut text = fixture.replace(",NULL,0,NULL,NULL,NULL)", ")");
    for number in 1..=3 {
        text = text.replace(&format!(",'ui',{number})"), ",'ui')");
    }
    text
}

/// Workspace dari M9. Run yang disetujui tanpa bukti kehadiran tidak bisa dikirim, dan koneksinya tetap ada.
#[test]
fn a_workspace_from_the_ninth_version_sends_nothing_without_a_new_approval() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 9);
    old.connection().execute_batch(&before_presence(&sql(WORKSPACE))).unwrap();
    old.connection().execute_batch(&before_presence(&sql(EGRESS))).unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let send = |ws: &Workspace| ws.connection().execute_batch(SEND_CLOUD);
    let refused = send(&new).unwrap_err().to_string();
    assert!(refused.contains("cloud dispatch requires a confirmed approval"), "{refused}");
    assert_eq!(new.profiles().unwrap().iter().filter(|profile| profile.cloud.is_some()).count(), 2);
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Fixture yang sama sebelum migrasi kesepuluh menambah kolom bukti.
fn before_presence(fixture: &str) -> String {
    let mut text = before_resume(fixture);
    for proof in ["'pp-m1'", "'pp-m2'", "'pp-eg'"] {
        text = text.replace(&format!(",{proof})"), ")");
    }
    text.replace("'{}',1,1,1,NULL,NULL)", "'{}',1,1,1,NULL)")
}

/// Workspace dari bagian pertama M9. Langkah lama tetap lewat aksesibilitas.
#[test]
fn a_workspace_from_the_eighth_version_keeps_its_steps() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    let lines = sql(WORKSPACE);
    let lines = lines.lines().filter(|line| !line.starts_with("INSERT INTO plan_offers"));
    let fixture = before_presence(&lines.collect::<Vec<_>>().join("\n")).replace(",'ui')", ")");
    roll_back(old.connection(), 8);
    old.connection().execute_batch(&fixture).unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let steps = "SELECT count(*), sum(surface = 'ui') FROM workflow_step_runs";
    let steps: (i64, i64) =
        new.connection().query_row(steps, [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    assert_eq!(steps, (4, 4));
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari M8. Koneksi ke OpenAI tetap menuju OpenAI, dan yang baru bisa membawa alamatnya sendiri.
#[test]
fn a_workspace_from_the_seventh_version_keeps_its_connections() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 7);
    let known =
        "INSERT INTO model_profiles VALUES ('lama','A','cloud','openai','m','vault:1',NULL,'{}',1,1,1)";
    old.connection().execute(known, []).unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let kept = new.profiles().unwrap().remove(0).cloud.unwrap();
    assert_eq!((kept.provider, kept.base), (Provider::OpenAi, None));
    let added = "INSERT INTO workspace_members VALUES ('own','iss','s','P','owner',1,1);
        INSERT INTO presence_proofs VALUES ('pp','own','s','os_local_auth','enable_cloud','baru',1,300001);
        INSERT INTO model_profiles VALUES
          ('baru','B','cloud','openai','m','vault:2',NULL,'{}',1,1,1,'https://ai.contoh.com','pp')";
    new.connection().execute_batch(added).unwrap();
    let added = new.profiles().unwrap().remove(1).cloud.unwrap();
    assert_eq!((added.provider, added.base.unwrap().host()), (Provider::Compatible, "ai.contoh.com"));
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari M7. Alasan aturan yang pernah bekerja tetap terbaca, dan usulannya masih bisa diajukan sekali.
#[test]
fn a_workspace_from_the_sixth_version_keeps_what_its_rules_did() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 6);
    old.connection()
        .execute_batch(&sql(
            "INSERT INTO workspace_members VALUES ('own','iss','s','P','owner',1,1);
             INSERT INTO projects VALUES ('p','P','active',1,1,1);
             INSERT INTO automation_workflows VALUES ('wf','p','alur','Alur','draft',NULL,1,1);
             INSERT INTO workflow_versions VALUES ('v','wf',1,'own','user','own',1,'{}',@3,1);
             INSERT INTO notification_sources VALUES ('s','app','cosmus','active','{}',1,0,1);
             INSERT INTO inbox_notifications VALUES ('n','s','k','cosmus','task.failed',NULL,'unread',1,2,'normal',NULL);
             INSERT INTO notification_rules VALUES ('r','s',1,'{}','propose_workflow','v',0,0,'Aturan',NULL,NULL,NULL,0);
             UPDATE notification_rules SET enabled=1, approved_by='own';
             INSERT INTO notification_rule_matches VALUES ('n','r',1,NULL,7,'proposed','{\"title\":\"Aturan\"}','v');",
        ))
        .unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let read = |query: &str| -> String { new.connection().query_row(query, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        read(
            "SELECT outcome || matched_at_ms || proposed_version_id || reason_json FROM notification_rule_matches"
        ),
        "proposed7v{\"title\":\"Aturan\"}"
    );
    let accept = "UPDATE notification_rule_matches SET outcome_ref='x'";
    new.connection().execute(accept, []).unwrap();
    assert!(new.connection().execute(accept, []).is_err());
    new.connection().execute("DELETE FROM inbox_notifications", []).unwrap();
    assert_eq!(read("SELECT CAST(count(*) AS TEXT) FROM notification_rule_matches"), "0");
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari M6. Sumber dan aturan yang sempat ada tetap mati, dan kolom barunya terisi nilai awal.
#[test]
fn a_workspace_from_the_fifth_version_gains_the_inbox_columns() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 5);
    old.connection()
        .execute_batch(
            "INSERT INTO notification_sources VALUES ('s','app','cosmus','disabled','{}',1);
             INSERT INTO inbox_notifications VALUES ('n','s','k','cosmus','task.failed',NULL,'unread',1,2);
             INSERT INTO notification_rules VALUES ('r','s',1,'{}','triage',NULL,0,0);
             INSERT INTO notification_rule_matches VALUES ('n','r',1,NULL,1);",
        )
        .unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let read = |query: &str| -> String { new.connection().query_row(query, [], |r| r.get(0)).unwrap() };
    assert_eq!(read("SELECT state || journal_cursor FROM notification_sources"), "disabled0");
    assert_eq!(read("SELECT priority || coalesce(subject_id, '-') FROM inbox_notifications"), "normal-");
    assert_eq!(
        read("SELECT enabled || removed || coalesce(approved_by, '-') FROM notification_rules"),
        "00-"
    );
    assert_eq!(read("SELECT outcome || reason_json FROM notification_rule_matches"), "marked{}");
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari M5. Run otomasi lama tidak punya waktu mulai, jadi tidak bisa dianggap sedang berjalan.
#[test]
fn a_workspace_from_the_fourth_version_gains_the_run_columns() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 4);
    old.connection()
        .execute_batch(&sql(
            "INSERT INTO workspace_members VALUES ('own','iss','s','P','owner',1,1);
             INSERT INTO projects VALUES ('p','P','active',1,1,1);
             INSERT INTO automation_workflows VALUES ('wf','p','alur','Alur','draft',NULL,1,1);
             INSERT INTO workflow_versions VALUES ('v','wf',1,'own','user','own',1,'{}',@3,1);
             INSERT INTO workflow_runs VALUES ('wr','v','own','desktop',NULL,'pending_approval','{}',@5,1,3,1,1,NULL);",
        ))
        .unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let read =
        "SELECT id || status || coalesce(started_at_ms, '-') || coalesce(error_code, '-') FROM workflow_runs";
    let row: String = new.connection().query_row(read, [], |r| r.get(0)).unwrap();
    assert_eq!(row, "wrpending_approval--");
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari M3 yang sudah berisi pekerjaan.
#[test]
fn a_workspace_from_the_third_version_keeps_its_runs_and_stays_local() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 3);
    old.connection()
        .execute_batch(
            "INSERT INTO workspace_members VALUES ('own','iss','s','P','owner',1,1);
             INSERT INTO workspace_preferences VALUES (1,'id-ID','local_only','map',0,1,NULL,1,1,'none',NULL);
             INSERT INTO agents VALUES ('ag','A','r','l','s',1,1);
             INSERT INTO projects VALUES ('p','P','active',1,1,1);
             INSERT INTO tasks VALUES ('t','p','ag','T','','rules','ready',10,1,1,1,'checklist');
             INSERT INTO task_runs VALUES ('r','t','p','ag','own','ready','failed','rules',NULL,NULL,NULL,NULL,NULL,0,NULL,'{}','k',1,1,2,'FORBIDDEN');",
        )
        .unwrap();
    drop(old);
    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let read = |query: &str| -> String { new.connection().query_row(query, [], |r| r.get(0)).unwrap() };
    assert_eq!(read("SELECT id || error_code || coalesce(retry_at_ms, '-') FROM task_runs"), "rFORBIDDEN-");
    assert_eq!(read("SELECT egress_mode FROM workspace_preferences"), "local_only");
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// Workspace dari M2 dibuka dengan versi ini. Datanya tetap ada dan kolom barunya terisi dari isi lama.
#[test]
fn a_workspace_from_the_second_version_is_upgraded_in_place() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let id = "0198f3a0-0000-7000-8000-000000000001".to_owned();
    let binding = Binding { workspace_id: id, issuer: "iss".into(), tenant_id: "t1".into() };
    let old = Workspace::create(dir.path(), &vault, &binding, 1).unwrap();
    roll_back(old.connection(), 2);
    old.connection()
        .execute_batch(&sql("INSERT INTO workspace_preferences VALUES (1,'id-ID','local_only','list',1,1,NULL,4,1);
             INSERT INTO projects VALUES ('p','P','active',1,1,1);
             INSERT INTO tasks VALUES ('a','p',NULL,'A','','model','draft',10,1,1,1),('b','p',NULL,'B','','rules','draft',10,1,1,1);
             INSERT INTO documents VALUES ('d','p','D','text',1,NULL);
             INSERT INTO document_versions VALUES ('v','d','p',1,'kopi ☕ pagi',@0,1);"))
        .unwrap();
    drop(old);

    let new = Workspace::open(dir.path(), &vault, &binding).unwrap();
    let read = |query: &str| -> String { new.connection().query_row(query, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        read("SELECT group_concat(template_key) FROM (SELECT * FROM tasks ORDER BY id)"),
        "general,checklist"
    );
    assert_eq!(read("SELECT CAST(char_count AS TEXT) FROM document_versions"), "11");
    assert_eq!(read("SELECT office_view || backup_state || version FROM workspace_preferences"), "listnone4");
    let fresh_dir = tempfile::tempdir().unwrap();
    assert_eq!(schema(new.connection()), schema(workspace(&fresh_dir).connection()));
}

/// docs/03-database.md dan migrasi harus sama persis. Perubahan salah satu tanpa yang lain ditolak di sini.
#[test]
fn the_documented_schema_is_the_schema_that_runs() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/03-database.md");
    let doc = std::fs::read_to_string(root).unwrap().replace("\r\n", "\n");
    let documented: Vec<String> = doc
        .split("```sql\n")
        .skip(1)
        .map(|block| {
            let body = block.split_once("```").unwrap().0;
            body.lines()
                .filter(|line| !line.starts_with("PRAGMA "))
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_owned()
        })
        .collect();
    let migrations = REGISTRY_MIGRATIONS.iter().chain(MIGRATIONS);
    let migrations: Vec<_> = migrations.map(|sql| sql.replace("\r\n", "\n").trim().to_owned()).collect();
    assert_eq!(documented, migrations);
}
