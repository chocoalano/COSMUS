//! Kalimat untuk tiap langkah di pertanyaan persetujuan. Semua nilainya ditulis utuh, karena orangnya memutuskan dari
//! sini, dan tidak ada kalimat yang berasal dari model atau aplikasi tujuannya.

use std::fmt::Write;

use cosmus_approval::{Action, Control, ControlKind, Expect, Pane, Place, Shortcut, Step, Stroke, Way};
use cosmus_domain::{automation::Risk, spelled};

pub const fn risk(risk: Risk) -> &'static str {
    match risk {
        Risk::ReadOnly => "hanya membaca",
        Risk::UiWrite => "mengubah keadaan aplikasi",
        Risk::ExternalSend => "bisa mengirim atau terlihat orang lain di luar perangkat",
    }
}

/// Satu langkah: yang dilakukan, tempatnya, nilainya, dan akibatnya.
pub fn step(number: usize, step: &Step) -> String {
    let app = spelled(&step.target.name);
    let mut text = format!("{number}. ");
    let window = match &step.action {
        Action::Launch => {
            let _ = write!(text, "Membuka {app}");
            return text;
        }
        Action::Focus { window } => {
            let _ = write!(text, "Menampilkan {app} di depan");
            window.as_ref()
        }
        Action::Read { control } => {
            let _ = write!(text, "Membaca {} di {app}", named(control));
            control.window.as_ref()
        }
        Action::SetText { control, value } => {
            let _ = write!(
                text,
                "Mengganti seluruh isi {} di {app} dengan:\n“{}”",
                named(control),
                written(value)
            );
            control.window.as_ref()
        }
        Action::Invoke { control, expect } => {
            let _ = write!(text, "Menekan {} di {app}", named(control));
            text.push_str(&proof(expect.as_ref()));
            control.window.as_ref()
        }
        Action::Select { control, choice } => {
            let _ = write!(text, "Memilih “{}” di {} di {app}", written(choice), named(control));
            control.window.as_ref()
        }
        Action::Menu { window, path, expect } => {
            let path: Vec<_> = path.iter().map(|name| spelled(name)).collect();
            let _ = write!(text, "Memilih menu “{}” di {app}", path.join(" > "));
            text.push_str(&proof(expect.as_ref()));
            window.as_ref()
        }
        Action::Key { control, stroke, expect } => {
            let stroke = match stroke {
                Stroke::Tab => "Tab",
                Stroke::BackTab => "Shift+Tab",
                Stroke::Enter => "Enter",
                Stroke::Escape => "Escape",
            };
            let _ = write!(text, "Menekan {stroke} di {} di {app}", named(control));
            if stroke == "Enter" {
                text.push_str("\nEnter bisa mengirim yang sudah diisi");
            }
            text.push_str(&proof(expect.as_ref()));
            control.window.as_ref()
        }
        Action::Shortcut { window, shortcut, expect } => {
            let shortcut = match shortcut {
                Shortcut::New => "Baru (⌘N)",
                Shortcut::Open => "Buka (⌘O)",
                Shortcut::Save => "Simpan (⌘S)",
                Shortcut::Find => "Cari (⌘F)",
                Shortcut::SelectAll => "Pilih semua (⌘A)",
                Shortcut::Undo => "Urungkan (⌘Z)",
                Shortcut::Redo => "Ulangi (⇧⌘Z)",
            };
            let _ = write!(text, "Menjalankan pintasan {shortcut} di {app}");
            text.push_str(&proof(expect.as_ref()));
            window.as_ref()
        }
        Action::OpenFile { file } => {
            let _ = write!(
                text,
                "Membuka berkas ini di {app}:\n“{}”\nAplikasi itu bisa menyimpan atau mengunggah isinya",
                spelled(&file.path)
            );
            None
        }
        Action::OpenUrl { address } => {
            let _ = write!(
                text,
                "Membuka alamat ini di {app}, dengan akun yang sedang masuk di sana:\n“{}”\nMembuka sebuah alamat bisa \
                 langsung menjalankan sesuatu di situsnya",
                spelled(address)
            );
            None
        }
        Action::ScreenRead { window } => {
            let _ = write!(text, "Membaca layar {app}");
            window.as_ref()
        }
        Action::ScreenType { mark, place, value } => {
            let side = match place {
                Place::On => "tepat di",
                Place::Right => "di kanan",
                Place::Below => "di bawah",
            };
            let _ = write!(
                text,
                "Mengklik {side} tulisan “{}” di {app}, lalu mengetik:\n“{}”",
                spelled(&mark.text),
                written(value)
            );
            mark.window.as_ref()
        }
        Action::ScreenPress { mark, expect } => {
            let _ = write!(text, "Menekan tulisan “{}” di {app}", spelled(&mark.text));
            text.push_str(&sign(expect.as_ref()));
            mark.window.as_ref()
        }
        Action::ScreenDrag { from, to, expect } => {
            let _ = write!(
                text,
                "Menarik tulisan “{}” ke “{}” di {app}, lalu melepasnya di sana",
                spelled(&from.text),
                spelled(&to.text)
            );
            text.push_str(&sign(expect.as_ref()));
            from.window.as_ref()
        }
        Action::ScreenScroll { window, pane, way, pages } => {
            let pane = match pane {
                Pane::Left => "kiri",
                Pane::Middle => "tengah",
                Pane::Right => "kanan",
            };
            let _ = write!(
                text,
                "Menggulir bagian {pane} {app} {} dan membaca paling banyak {pages} layar. Pesan yang tampil bisa \
                 tercatat sudah dibaca",
                toward(*way)
            );
            window.as_ref()
        }
        Action::ScreenTour { window, names, way, pages } => {
            let _ = write!(text, "Membuka dan membaca {} percakapan ini di {app}:", names.len());
            for name in names {
                let _ = write!(text, "\n- {}", spelled(name));
            }
            let _ = write!(
                text,
                "\nPaling banyak {pages} layar tiap percakapan, {}. Pesan yang tampil bisa tercatat sudah dibaca, dan \
                 pengirimnya bisa melihatnya.\nPercakapan lain tidak dibuka. Bila ada yang kurang, tampilkan di daftar \
                 aplikasinya, lalu beri tugasnya lagi",
                toward(*way)
            );
            window.as_ref()
        }
        Action::ScreenReply { window, name, value } => {
            let _ = write!(
                text,
                "Membuka percakapan “{}” di {app}, lalu mengirim pesan ini atas nama Anda:\n“{}”",
                spelled(name),
                written(value)
            );
            window.as_ref()
        }
    };
    if let Some(window) = window {
        let _ = write!(text, "\nJendela: {}", spelled(window));
    }
    if let Some(origin) = step.action.control().and_then(|control| control.origin.as_ref()) {
        let _ = write!(text, "\nSitus: {}", spelled(origin));
    }
    if let Some(taken) = &step.taken {
        let _ = write!(
            text,
            "\nNilai ini dibaca COSMUS di langkah {}, bukan ditulis Anda: {}",
            taken.number,
            spelled(&taken.name)
        );
    }
    text
}

fn named(control: &Control) -> String {
    let kind = match control.kind {
        ControlKind::TextField | ControlKind::TextArea => "kolom",
        ControlKind::Text => "teks",
        ControlKind::Button => "tombol",
        ControlKind::CheckBox => "kotak centang",
        ControlKind::PopUp => "pilihan",
    };
    let name = control.label.as_ref().or(control.identifier.as_ref()).map(|name| spelled(name));
    format!("{kind} “{}”", name.unwrap_or_default())
}

fn proof(expect: Option<&Expect>) -> String {
    expect.map_or_else(String::new, |expect| {
        format!("\nSelesai bila {} berisi “{}”", named(&expect.control), written(&expect.text))
    })
}

/// Untuk yang dilakukan lewat layar.
fn sign(expect: Option<&String>) -> String {
    expect.map_or_else(
        || "\nCOSMUS tidak bisa memastikan hasilnya sendiri".into(),
        |expect| format!("\nSelesai bila “{}” muncul", written(expect)),
    )
}

fn written(value: &str) -> String {
    if value.is_empty() { "(kosong)".into() } else { spelled(value).into_owned() }
}

const fn toward(way: Way) -> &'static str {
    match way {
        Way::Up => "ke atas, ke yang lebih lama",
        Way::Down => "ke bawah",
    }
}
