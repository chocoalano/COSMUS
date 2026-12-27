//! Kalimat untuk tiap langkah di pertanyaan persetujuan. Semua nilainya ditulis utuh, karena orangnya memutuskan dari
//! sini, dan tidak ada kalimat yang berasal dari model atau aplikasi tujuannya.

use std::fmt::Write;

use cosmus_approval::{Action, Control, ControlKind, Pane, Place, Step, Way};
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
            if let Some(expect) = expect {
                let _ = write!(
                    text,
                    "\nSelesai bila {} berisi “{}”",
                    named(&expect.control),
                    written(&expect.text)
                );
            }
            control.window.as_ref()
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
            match expect {
                Some(expect) => {
                    let _ = write!(text, "\nSelesai bila “{}” muncul", written(expect));
                }
                None => text.push_str("\nCOSMUS tidak bisa memastikan hasilnya sendiri"),
            }
            mark.window.as_ref()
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
    };
    let name = control.label.as_ref().or(control.identifier.as_ref()).map(|name| spelled(name));
    format!("{kind} “{}”", name.unwrap_or_default())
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
