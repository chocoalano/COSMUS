//! T141 sampai T145: pilihan, menu, tombol papan ketik, pintasan, berkas, dan tulisan di browser. AC-48.
//! T153 dan T154: membuka alamat web. AC-53.

mod common;

use common::{World, app, control, plan};
use cosmus_approval::{
    Action, App, Around, Control, ControlKind, Denied, Document, Expect, Frame, Plan, PlanError, Shortcut,
    Standing, Stroke, is_same_page, is_same_site, origin_of, page_of, standing,
};
use cosmus_domain::automation::{ActionKey, Risk};

const SITE: &str = "https://toko.contoh.id";

fn select(choice: &str) -> Action {
    Action::Select { control: control(ControlKind::PopUp, "Status"), choice: choice.into() }
}

fn menu(path: &[&str]) -> Action {
    let path = path.iter().map(|name| (*name).to_owned()).collect();
    Action::Menu { window: Some("Laporan".into()), path, expect: None }
}

fn key(stroke: Stroke) -> Action {
    Action::Key { control: control(ControlKind::TextField, "Cari"), stroke, expect: None }
}

fn shortcut(shortcut: Shortcut) -> Action {
    Action::Shortcut { window: None, shortcut, expect: None }
}

fn document(path: &str) -> Document {
    Document { path: path.into(), bytes: 12, sha256: "a".repeat(64) }
}

fn open(path: &str) -> Action {
    Action::OpenFile { file: document(path) }
}

fn visit(address: &str) -> Action {
    Action::OpenUrl { address: address.into() }
}

fn on_site(kind: ControlKind, label: &str) -> Control {
    Control { origin: Some(SITE.into()), window: None, ..control(kind, label) }
}

fn browser() -> App {
    App { id: "com.google.Chrome".into(), ..app() }
}

fn of_browser(action: Action) -> Result<(), PlanError> {
    let mut plan = plan(&[action]);
    plan.steps[0].target.app = browser();
    plan.check()
}

fn in_browser(action: Action) -> World {
    let mut world = World::of(action);
    world.aim_at(&browser());
    world
}

fn around(frame: Frame, texts: &[&str]) -> Option<Around> {
    Some(Around { frame, texts: texts.iter().map(|text| (*text).to_owned()).collect() })
}

// Pilihan

#[test]
fn a_choice_names_its_control_and_exactly_one_item() {
    assert_eq!((select("Lunas").key(), select("Lunas").risk()), (ActionKey::Select, Risk::UiWrite));
    assert_eq!(plan(&[select("Lunas")]).check(), Ok(()));
    let on_button =
        Action::Select { control: control(ControlKind::Button, "Status"), choice: "Lunas".into() };
    assert_eq!(plan(&[on_button]).check(), Err(PlanError::WrongControl));
    for vague in ["", " … ", "satu\ndua"] {
        assert_eq!(plan(&[select(vague)]).check(), Err(PlanError::BadValue), "{vague:?}");
    }
    assert_eq!(plan(&[select("Hapus semua")]).check(), Err(PlanError::Prohibited));
    assert!(World::of(select("Lunas")).authorize().is_ok());
}

// Menu

#[test]
fn every_name_of_a_menu_path_is_judged() {
    assert_eq!(plan(&[menu(&["Berkas", "Ekspor sebagai PDF…"])]).check(), Ok(()));
    for prohibited in [
        &["Edit", "Hapus"][..],
        &["Berkas", "Hapus", "Semua"],
        &["Transfer", "Baru"],
        // Bisa menjalankan program lain.
        &["TextEdit", "Layanan", "Ringkas"],
        &["TextEdit", "Services", "Summarize"],
        &["Alat", "Makro", "Jalankan"],
        &["Skrip", "Kirim laporan"],
    ] {
        assert_eq!(plan(&[menu(prohibited)]).check(), Err(PlanError::Prohibited), "{prohibited:?}");
    }
    // Nama menu "Format" ada di hampir semua editor. Butir dengan nama itu tetap tidak ditekan.
    assert_eq!(plan(&[menu(&["Format", "Tebal"])]).check(), Ok(()));
    assert_eq!(plan(&[menu(&["Berkas", "Format"])]).check(), Err(PlanError::Prohibited));
    for vague in [&["Berkas"][..], &[], &["Berkas", ""], &["A", "B", "C", "D", "E"]] {
        assert_eq!(plan(&[menu(vague)]).check(), Err(PlanError::VagueControl), "{vague:?}");
    }
}

#[test]
fn a_menu_item_weighs_as_much_as_a_button_of_that_name() {
    assert_eq!(menu(&["Berkas", "Simpan"]).risk(), Risk::UiWrite);
    assert_eq!(menu(&["Berkas", "Cetak…"]).risk(), Risk::ExternalSend);
    assert!(menu(&["Berkas", "Cetak…"]).lacks_proof());
    assert!(World::of(menu(&["Berkas", "Simpan"])).authorize().is_ok());

    let mut other = World::of(menu(&["Berkas", "Simpan"]));
    other.element.as_mut().unwrap().label = Some("Simpan salinan".into());
    assert_eq!(other.authorize().unwrap_err(), Denied::TargetChanged);
    let mut twins = World::of(menu(&["Berkas", "Simpan"]));
    twins.element.as_mut().unwrap().matches = 2;
    assert_eq!(twins.authorize().unwrap_err(), Denied::ElementAmbiguous);
    let mut unclear = World::of(menu(&["Berkas", "Lanjutkan"]));
    unclear.element.as_mut().unwrap().around = around(Frame::Window, &["Hapus 3 faktur?"]);
    assert_eq!(unclear.authorize().unwrap_err(), Denied::ProhibitedHere);
}

// Pintasan

#[test]
fn a_shortcut_is_judged_by_the_menu_item_it_stands_for() {
    let of = |chosen: Shortcut, title: &str| {
        let mut world = World::of(shortcut(chosen));
        world.element.as_mut().unwrap().label = Some(title.into());
        world.authorize().err()
    };
    assert_eq!(shortcut(Shortcut::Save).risk(), Risk::UiWrite);
    assert_eq!(of(Shortcut::Save, "Simpan…"), None);
    assert_eq!(of(Shortcut::New, "Dokumen Baru"), None);
    // Aplikasinya bebas memasangkan ⌘S ke mana saja.
    assert_eq!(of(Shortcut::Save, "Kirim Sekarang"), Some(Denied::ImpactUnknown));
    assert_eq!(of(Shortcut::New, "Balas Semua"), Some(Denied::ImpactUnknown));
    assert_eq!(of(Shortcut::Undo, "Hapus Pesan"), Some(Denied::Prohibited));
    assert_eq!(of(Shortcut::Undo, ""), Some(Denied::ImpactUnknown));
}

// Tombol papan ketik

#[test]
fn a_key_goes_to_one_named_field() {
    assert_eq!(key(Stroke::Tab).risk(), Risk::UiWrite);
    assert_eq!(key(Stroke::Enter).risk(), Risk::ExternalSend);
    for stroke in [Stroke::Tab, Stroke::BackTab, Stroke::Enter, Stroke::Escape] {
        assert_eq!(plan(&[key(stroke)]).check(), Ok(()), "{stroke:?}");
    }
    let to = |kind, stroke| Action::Key { control: control(kind, "Isi"), stroke, expect: None };
    assert_eq!(plan(&[to(ControlKind::TextArea, Stroke::Enter)]).check(), Ok(()));
    // Di kolom beberapa baris, Tab menulis tab dan tidak memindahkan apa pun.
    assert_eq!(plan(&[to(ControlKind::TextArea, Stroke::Tab)]).check(), Err(PlanError::WrongControl));
    assert_eq!(plan(&[to(ControlKind::Button, Stroke::Enter)]).check(), Err(PlanError::WrongControl));
    let sign = Expect { control: control(ControlKind::Text, "Status"), text: "Pindah".into() };
    let proven = |stroke| Action::Key {
        control: control(ControlKind::TextField, "Cari"),
        stroke,
        expect: Some(sign.clone()),
    };
    assert_eq!(plan(&[proven(Stroke::Enter)]).check(), Ok(()));
    assert_eq!(
        plan(&[proven(Stroke::Tab)]).check(),
        Err(PlanError::BadValue),
        "buktinya fokus yang berpindah"
    );
    assert!(key(Stroke::Enter).lacks_proof() && !key(Stroke::Tab).lacks_proof());
}

#[test]
fn enter_is_judged_by_what_it_would_press() {
    let enter = |enters: Option<&str>, place: Option<Around>| {
        let mut world = World::of(key(Stroke::Enter));
        let seen = world.element.as_mut().unwrap();
        (seen.enters, seen.around) = (enters.map(Into::into), place);
        world.authorize().err()
    };
    let calm = || around(Frame::Window, &["Cari barang"]);
    assert_eq!(enter(Some("Cari"), calm()), None);
    assert_eq!(enter(None, calm()), None);
    assert_eq!(enter(Some("Hapus"), calm()), Some(Denied::Prohibited));
    assert_eq!(enter(Some("Kirim"), around(Frame::Window, &["Nominal"])), Some(Denied::ProhibitedHere));
    // Tanpa tombol utama, akibatnya hanya terlihat dari sekitarnya.
    assert_eq!(enter(None, around(Frame::Window, &["Nominal"])), Some(Denied::ProhibitedHere));
    assert_eq!(enter(None, around(Frame::Dialog, &["Hapus 3 faktur?"])), Some(Denied::ProhibitedHere));
    assert_eq!(enter(None, around(Frame::Window, &["Email", "Password"])), Some(Denied::ProhibitedHere));
    assert_eq!(enter(None, around(Frame::Window, &[])), Some(Denied::ImpactUnknown));
    assert_eq!(enter(None, None), Some(Denied::ImpactUnknown));

    let tab = |place| {
        let mut world = World::of(key(Stroke::Tab));
        world.element.as_mut().unwrap().around = place;
        world.authorize().err()
    };
    assert_eq!(tab(None), None, "berpindah kolom tidak menekan apa pun");
    let mut secret = World::of(key(Stroke::Tab));
    secret.element.as_mut().unwrap().is_secret = true;
    assert_eq!(secret.authorize().unwrap_err(), Denied::SecretField);
}

/// Setiap Enter butuh jawaban dan bukti kehadirannya sendiri.
#[test]
fn enter_needs_its_own_presence_proof() {
    let mut world = World::of(key(Stroke::Enter));
    world.element.as_mut().unwrap().around = around(Frame::Window, &["Cari barang"]);
    world.step_approval().decided.as_mut().unwrap().proof = None;
    assert_eq!(world.authorize().unwrap_err(), Denied::PresenceRequired);
}

// Berkas

#[test]
fn only_a_picked_document_can_be_opened() {
    assert_eq!(open("/Users/ani/Laporan.pdf").risk(), Risk::ExternalSend);
    for path in ["/Users/ani/Laporan.pdf", "/Users/ani/Data Juli.XLSX", "/Users/ani/catatan.md"] {
        assert_eq!(plan(&[open(path)]).check(), Ok(()), "{path}");
    }
    for path in [
        "Laporan.pdf",
        "/Users/ani/../budi/Laporan.pdf",
        "/Users/ani/jalankan.command",
        "/Users/ani/jalankan.sh",
        "/Users/ani/Aplikasi.app",
        "/Users/ani/makro.xlsm",
        "/Users/ani/halaman.html",
        "/Users/ani/paket.zip",
        "/Users/ani/tanpa-jenis",
        "/Users/ani/nama\u{202E}fdp.pdf",
    ] {
        assert_eq!(plan(&[open(path)]).check(), Err(PlanError::BadFile), "{path}");
    }
    let of = |file| plan(&[Action::OpenFile { file }]).check();
    let whole = document("/Users/ani/a.pdf");
    assert_eq!(of(Document { bytes: 0, ..whole.clone() }), Err(PlanError::BadFile));
    assert_eq!(of(Document { bytes: 50_000_001, ..whole.clone() }), Err(PlanError::BadFile));
    assert_eq!(of(Document { sha256: "A".repeat(64), ..whole }), Err(PlanError::BadFile));
}

#[test]
fn a_file_that_changed_is_not_opened() {
    let of = |change: &dyn Fn(&mut World)| {
        let mut world = World::of(open("/Users/ani/Laporan.pdf"));
        change(&mut world);
        world.authorize().err()
    };
    assert_eq!(of(&|_| {}), None);
    assert_eq!(
        of(&|world| world.app.as_mut().unwrap().copies = 0),
        None,
        "boleh sekaligus membuka aplikasinya"
    );
    assert_eq!(of(&|world| world.element.as_mut().unwrap().can_do = false), Some(Denied::FileChanged));
    assert_eq!(of(&|world| world.element = None), Some(Denied::FileChanged));
    assert_eq!(of(&|world| world.is_permitted = false), Some(Denied::PermissionMissing));
}

// Browser

#[test]
fn an_origin_is_one_exact_https_address() {
    for (address, origin) in [
        ("https://toko.contoh.id/pesanan?x=1#a", Some(SITE)),
        ("HTTPS://Toko.Contoh.id", Some(SITE)),
        ("https://toko.contoh.id:443/", Some(SITE)),
        ("https://toko.contoh.id:8443/", Some("https://toko.contoh.id:8443")),
        ("https://xn--toko-abc.id/", Some("https://xn--toko-abc.id")),
        ("http://toko.contoh.id/", None),
        ("https://toko.contoh.id@jahat.id/", None),
        ("https://toko.contoh.id\\@jahat.id/", None),
        ("https://tökö.id/", None),
        ("https:///x", None),
        ("https://toko.contoh.id:0/", None),
        ("https://toko.contoh.id:/", None),
        ("https://toko..id/", None),
        ("https://localhost/", None),
        ("file:///Users/ani/a.html", None),
        ("javascript:alert(1)", None),
        ("about:blank", None),
    ] {
        assert_eq!(origin_of(address).as_deref(), origin, "{address}");
    }
    for loose in
        ["https://toko.contoh.id/", "https://Toko.contoh.id", "toko.contoh.id", "http://toko.contoh.id"]
    {
        let control = Control { origin: Some(loose.into()), ..control(ControlKind::TextField, "Nama") };
        assert_eq!(
            of_browser(Action::SetText { control, value: "x".into() }),
            Err(PlanError::BadOrigin),
            "{loose}"
        );
    }
}

#[test]
fn a_browser_is_changed_only_inside_a_named_site() {
    assert_eq!(standing(&browser(), false), Standing::Browser);
    let write = |control| Action::SetText { control, value: "Ani".into() };
    let press = |control| Action::Invoke { control, expect: None };
    // Bilah alamat, tab, dan tombol browsernya sendiri tidak punya situs.
    let bare = |kind| control(kind, "Nama");
    for outside in [
        write(bare(ControlKind::TextField)),
        press(bare(ControlKind::Button)),
        select("Lunas"),
        key(Stroke::Tab),
        menu(&["Berkas", "Simpan"]),
        shortcut(Shortcut::New),
        open("/Users/ani/a.pdf"),
        Action::Launch,
        Action::Focus { window: None },
    ] {
        assert_eq!(of_browser(outside.clone()), Err(PlanError::Blocked), "{outside:?}");
        assert_eq!(
            in_browser(outside.clone()).authorize().unwrap_err(),
            Denied::TargetBlocked,
            "{outside:?}"
        );
    }
    let choose = Action::Select { control: on_site(ControlKind::PopUp, "Kota"), choice: "Bandung".into() };
    let tab =
        Action::Key { control: on_site(ControlKind::TextField, "Nama"), stroke: Stroke::Tab, expect: None };
    for inside in [
        write(on_site(ControlKind::TextField, "Nama")),
        press(on_site(ControlKind::Button, "Simpan")),
        choose,
        tab,
    ] {
        assert_eq!(of_browser(inside.clone()), Ok(()), "{inside:?}");
        assert_eq!(inside.risk(), Risk::ExternalSend, "{inside:?}");
        assert_eq!(in_browser(inside.clone()).authorize().err(), None, "{inside:?}");
    }
    assert_eq!(of_browser(Action::Read { control: bare(ControlKind::TextField) }), Ok(()));
}

#[test]
fn an_element_of_another_site_is_refused() {
    let write = Action::SetText { control: on_site(ControlKind::TextField, "Nama"), value: "Ani".into() };
    for elsewhere in [None, Some("https://jahat.id"), Some("https://toko.contoh.id.jahat.id")] {
        let mut world = in_browser(write.clone());
        world.element.as_mut().unwrap().origin = elsewhere.map(Into::into);
        assert_eq!(world.authorize().unwrap_err(), Denied::TargetChanged, "{elsewhere:?}");
    }
    let sign = Expect { control: control(ControlKind::Text, "Status"), text: "Tersimpan".into() };
    let press = Action::Invoke { control: on_site(ControlKind::Button, "Simpan"), expect: Some(sign) };
    assert_eq!(of_browser(press), Err(PlanError::VagueControl), "buktinya harus dari situs yang sama");
}

#[test]
fn secrets_are_never_written_into_a_site() {
    for label in ["Kata sandi", "Kode OTP", "CVV", "Nomor kartu", "PIN"] {
        let action = Action::SetText { control: on_site(ControlKind::TextField, label), value: "1".into() };
        assert_eq!(of_browser(action), Err(PlanError::Secret), "{label}");
    }
    // Yang terbaca di halamannya bisa berbeda dari penanda yang disetujui.
    let by_id = Control { label: None, identifier: Some("f1".into()), ..on_site(ControlKind::TextField, "") };
    let mut world = in_browser(Action::SetText { control: by_id, value: "1".into() });
    world.element.as_mut().unwrap().label = Some("Kode OTP".into());
    assert_eq!(world.authorize().unwrap_err(), Denied::SecretField);
}

// Ikatan dan izin

#[test]
fn every_part_of_a_new_action_changes_its_digest() {
    let site =
        |origin: &str| Control { origin: Some(origin.into()), ..control(ControlKind::TextField, "Nama") };
    let write = |control| Action::SetText { control, value: "Ani".into() };
    let sign = Expect { control: control(ControlKind::Text, "Status"), text: "Ada".into() };
    let file = document("/Users/ani/a.pdf");
    let all = [
        select("Lunas"),
        select("Batal"),
        menu(&["Berkas", "Simpan"]),
        menu(&["Berkas", "Simpan salinan"]),
        Action::Menu { window: None, path: vec!["Berkas".into(), "Simpan".into()], expect: None },
        Action::Menu {
            window: None,
            path: vec!["Berkas".into(), "Simpan".into()],
            expect: Some(sign.clone()),
        },
        key(Stroke::Tab),
        key(Stroke::Escape),
        key(Stroke::Enter),
        Action::Key {
            control: control(ControlKind::TextField, "Cari"),
            stroke: Stroke::Enter,
            expect: Some(sign.clone()),
        },
        shortcut(Shortcut::Save),
        shortcut(Shortcut::Open),
        Action::Shortcut { window: Some("Laporan".into()), shortcut: Shortcut::Save, expect: None },
        Action::Shortcut { window: None, shortcut: Shortcut::Save, expect: Some(sign) },
        Action::OpenFile { file: file.clone() },
        Action::OpenFile { file: Document { path: "/Users/ani/b.pdf".into(), ..file.clone() } },
        Action::OpenFile { file: Document { bytes: 13, ..file.clone() } },
        Action::OpenFile { file: Document { sha256: "b".repeat(64), ..file } },
        visit("https://toko.contoh.id/"),
        visit("https://toko.contoh.id/?x=1"),
        write(control(ControlKind::TextField, "Nama")),
        write(site(SITE)),
        write(site("https://toko.contoh.id:8443")),
    ];
    // Rencana dengan langkah yang sama nomornya, supaya hanya aksinya yang berbeda.
    let plans = all.map(|action| plan(&[action]));
    for (index, one) in plans.iter().enumerate() {
        assert_eq!(Plan::read(&one.to_json()), Ok(one.clone()));
        for other in &plans[index + 1..] {
            assert_ne!(one.scope_digest(1), other.scope_digest(1), "{one:?} {other:?}");
        }
    }
}

/// Izin lama tidak ikut memuat aksi baru, dan tanpa persetujuan langkahnya tidak ada yang berjalan.
#[test]
fn a_new_action_needs_its_own_permission_and_answer() {
    let all = [
        select("Lunas"),
        menu(&["Berkas", "Simpan"]),
        key(Stroke::Tab),
        shortcut(Shortcut::Save),
        open("/Users/ani/a.pdf"),
    ];
    for action in all {
        let mut old = World::of(action.clone());
        old.case.grant.allowed.retain(|key| ActionKey::CONTROL.contains(key));
        assert_eq!(old.authorize().unwrap_err(), Denied::TargetDisabled, "{action:?}");
        let mut unasked = World::of(action.clone());
        unasked.case.step_approval = None;
        assert_eq!(unasked.authorize().unwrap_err(), Denied::ApprovalRequired, "{action:?}");
        assert!(!action.may_be_steered(), "{action:?}");
        assert!(ActionKey::PLANNABLE.contains(&action.key()), "{action:?}");
    }
}

// Alamat web

#[test]
fn an_address_has_exactly_one_form() {
    for (typed, page) in [
        ("https://toko.contoh.id", "https://toko.contoh.id/"),
        ("HTTPS://Toko.Contoh.id/Pesanan?x=1#Atas", "https://toko.contoh.id/Pesanan?x=1#Atas"),
        ("https://toko.contoh.id:443/", "https://toko.contoh.id/"),
        ("https://toko.contoh.id:8443?x=a%20b", "https://toko.contoh.id:8443/?x=a%20b"),
        ("https://xn--toko-abc.id/", "https://xn--toko-abc.id/"),
    ] {
        assert_eq!(page_of(typed).as_deref(), Some(page), "{typed}");
        assert_eq!(page_of(page).as_deref(), Some(page), "bentuk tunggalnya tidak berubah lagi");
        assert_eq!(of_browser(visit(page)), Ok(()), "{page}");
        let is_exact = typed == page;
        assert_eq!(of_browser(visit(typed)).is_ok(), is_exact, "{typed}");
    }
    let long = format!("https://toko.contoh.id/{}", "a".repeat(2_000));
    for refused in [
        "",
        "toko.contoh.id",
        "http://toko.contoh.id/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://ani:rahasia@toko.contoh.id/",
        "https://toko.contoh.id@jahat.id/",
        "https://toko.contoh.id\\@jahat.id/",
        "https://localhost/",
        "https://router.local/",
        "https://192.168.1.1/",
        "https://0x7f.1/",
        "https://[::1]/",
        "https://tökö.id/",
        "https://toko.contoh.id/a b",
        "https://toko.contoh.id/a\nb",
        "https://toko.contoh.id/\u{202E}x",
        "https://toko.contoh.id/aman/../hapus",
        "https://toko.contoh.id/aman/%2E%2e/hapus",
        "https://toko.contoh.id/%zz",
        "https://toko.contoh.id/%2",
        "https://toko.contoh.id/#a#b",
        "https://toko.contoh.id/{a}",
        "https://toko.contoh.id:0/",
        &long,
    ] {
        assert_eq!(page_of(refused), None, "{refused:?}");
        assert_eq!(of_browser(visit(refused)), Err(PlanError::BadAddress), "{refused:?}");
    }
}

/// T153: hanya browser yang membukanya, dan selalu dengan jawaban untuk alamat itu sendiri.
#[test]
fn only_a_browser_opens_an_address_and_only_with_its_own_answer() {
    let open = visit("https://toko.contoh.id/pesanan");
    assert_eq!(open.risk(), Risk::ExternalSend);
    assert!(!open.may_be_steered(), "model tidak pernah memilih alamat");
    assert_eq!(open.value(), None, "hasil langkah lain tidak bisa disisipkan ke alamatnya");
    assert!(!ActionKey::PLANNABLE.contains(&open.key()) && ActionKey::IN_BROWSER.contains(&open.key()));
    assert_eq!(plan(std::slice::from_ref(&open)).check(), Err(PlanError::Blocked));
    assert_eq!(World::of(open.clone()).authorize().unwrap_err(), Denied::TargetBlocked);

    let of = |change: &dyn Fn(&mut World)| {
        let mut world = in_browser(open.clone());
        change(&mut world);
        world.authorize().err()
    };
    assert_eq!(of(&|_| {}), None);
    assert_eq!(of(&|world| world.app.as_mut().unwrap().copies = 0), None, "browsernya ikut dibuka");
    assert_eq!(of(&|world| world.app.as_mut().unwrap().copies = 2), Some(Denied::TargetAmbiguous));
    assert_eq!(of(&|world| world.is_permitted = false), Some(Denied::PermissionMissing));
    assert_eq!(of(&|world| world.case.step_approval = None), Some(Denied::ApprovalRequired));
    let without = |world: &mut World| world.case.grant.allowed.retain(|key| *key != ActionKey::OpenUrl);
    assert_eq!(of(&without), Some(Denied::TargetDisabled));
    let elsewhere = |world: &mut World| {
        world.case.plan.steps[0].action = visit("https://toko.contoh.id/hapus");
    };
    assert_eq!(of(&elsewhere), Some(Denied::PlanChanged));
}

/// T154: yang membuktikan halamannya terbuka adalah alamatnya, bukan judul atau tulisannya.
#[test]
fn a_page_is_recognised_by_its_address_alone() {
    let page = "https://toko.contoh.id/pesanan?x=1";
    for (shown, is_page, is_site) in [
        ("https://toko.contoh.id/pesanan?x=1", true, true),
        ("https://toko.contoh.id/pesanan?x=1#bawah", true, true),
        ("https://toko.contoh.id/pesanan?x=2", false, true),
        ("https://www.toko.contoh.id/pesanan?x=1", false, true),
        ("http://toko.contoh.id/pesanan?x=1", false, false),
        ("https://jahat.id/pesanan?x=1", false, false),
        ("https://jahat.id/https://toko.contoh.id/pesanan?x=1", false, false),
        ("https://toko.contoh.id.jahat.id/pesanan?x=1", false, false),
        ("https://toko.contoh.id:8443/pesanan?x=1", false, false),
        ("about:blank", false, false),
        ("", false, false),
    ] {
        assert_eq!((is_same_page(page, shown), is_same_site(page, shown)), (is_page, is_site), "{shown}");
    }
    assert!(is_same_page("https://toko.contoh.id/", "https://toko.contoh.id"));
}
