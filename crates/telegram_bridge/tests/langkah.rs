//! Kalimat untuk tiap langkah di pertanyaan persetujuan. AC-48.

use cosmus_approval::{
    Action, App, Control, ControlKind, Document, Expect, Mark, Shortcut, Signer, Step, Stroke, Target,
};
use cosmus_domain::automation::Platform;
use cosmus_telegram_bridge::steps;

fn told(action: Action) -> String {
    let signer = Signer::Team("ABCDE12345".into());
    let app = App { platform: Platform::MacOs, id: "com.contoh.editor".into(), signer };
    let target = Target { id: "tg".into(), name: "Editor".into(), app, grant_version: 1 };
    steps::step(2, &Step { target, action, wait_s: None, taken: None })
}

fn control(kind: ControlKind, label: &str) -> Control {
    Control { kind, identifier: None, label: Some(label.into()), window: None, origin: None }
}

/// Yang disetujui dari ponsel harus terbaca utuh: butirnya, tombolnya, berkasnya, dan situsnya.
#[test]
fn every_new_action_names_exactly_what_it_does() {
    let field = || control(ControlKind::TextField, "Kota");
    let expect = Some(Expect { control: control(ControlKind::Text, "Status"), text: "Tersimpan".into() });
    let choice = Action::Select { control: control(ControlKind::PopUp, "Kurir"), choice: "Kilat".into() };
    assert_eq!(told(choice), "2. Memilih “Kilat” di pilihan “Kurir” di Editor");
    let path = ["Berkas", "Ekspor", "PDF"].map(String::from).to_vec();
    assert_eq!(
        told(Action::Menu { window: Some("Laporan".into()), path, expect: expect.clone() }),
        "2. Memilih menu “Berkas > Ekspor > PDF” di Editor\nSelesai bila teks “Status” berisi “Tersimpan”\n\
         Jendela: Laporan"
    );
    assert_eq!(
        told(Action::Key { control: field(), stroke: Stroke::Enter, expect: None }),
        "2. Menekan Enter di kolom “Kota” di Editor\nEnter bisa mengirim yang sudah diisi"
    );
    assert_eq!(
        told(Action::Key { control: field(), stroke: Stroke::BackTab, expect: None }),
        "2. Menekan Shift+Tab di kolom “Kota” di Editor"
    );
    assert_eq!(
        told(Action::Shortcut { window: None, shortcut: Shortcut::Save, expect }),
        "2. Menjalankan pintasan Simpan (⌘S) di Editor\nSelesai bila teks “Status” berisi “Tersimpan”"
    );
    let file = Document { path: "/Users/ani/Laporan.pdf".into(), bytes: 9, sha256: "a".repeat(64) };
    assert_eq!(
        told(Action::OpenFile { file }),
        "2. Membuka berkas ini di Editor:\n“/Users/ani/Laporan.pdf”\nAplikasi itu bisa menyimpan atau mengunggah isinya"
    );
    let mark = |text: &str| Mark { text: text.into(), window: Some("Papan".into()) };
    assert_eq!(
        told(Action::ScreenDrag {
            from: mark("Kartu"),
            to: mark("Selesai"),
            expect: Some("Selesai (1)".into())
        }),
        "2. Menarik tulisan “Kartu” ke “Selesai” di Editor, lalu melepasnya di sana\nSelesai bila “Selesai (1)” muncul\n\
         Jendela: Papan"
    );
    // T153: alamat utuhnya, juga yang panjang.
    let address = format!("https://toko.contoh.id/pesanan?x={}", "a".repeat(1_900));
    let open = told(Action::OpenUrl { address: address.clone() });
    assert!(open.contains(&format!("\n“{address}”\n")) && open.contains("dengan akun yang sedang masuk"));
}

/// T141: tanpa situsnya, orangnya tidak tahu ke mana isinya pergi.
#[test]
fn a_step_on_a_site_always_names_the_site() {
    let on_site =
        |kind, label| Control { origin: Some("https://toko.contoh.id".into()), ..control(kind, label) };
    for action in [
        Action::SetText { control: on_site(ControlKind::TextField, "Kota"), value: "Bogor".into() },
        Action::Invoke { control: on_site(ControlKind::Button, "Simpan"), expect: None },
        Action::Read { control: on_site(ControlKind::Text, "Total") },
    ] {
        assert!(told(action).ends_with("\nSitus: https://toko.contoh.id"));
    }
}
