//! Agen coding di Pengaturan: menghubungkan satu agen dan menampilkan perintah untuk ditempel orangnya. COSMUS tidak
//! menjalankan agen itu dan tidak menulis ke konfigurasinya. Sesinya disetujui di halaman yang sama dengan Kendali AI.
//! Aturannya di `docs/06-security.md` bagian "Agen coding".

use std::path::Path;

use cosmus_app_core::{
    Guest, GuestDoor, GuestRequest, Guests,
    guest::{GUEST_NAME_CHARS, GUESTS},
    new_id,
    rules::Ability,
    spelled,
};
use gpui::{ClipboardItem, Context, Div, Entity, Role, Window, div, prelude::*, px};

use crate::{
    desk::Desk,
    review::literal,
    shell::Shell,
    tasks::{labelled, radio},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    widgets::{Look, button, chip, group, line, muted, notice, panel, section},
};

const ABOUT: &str = "Agen seperti Claude Code atau Codex bisa meminta COSMUS mengerjakan sesuatu di aplikasi yang sudah \
                     Anda izinkan. Tiap sesi menunggu persetujuan Anda, dan agen itu tidak bisa menyetujui apa pun. \
                     Tulisan di jendela aplikasinya diserahkan ke agen itu selama sesinya berjalan.";
const HOW: &str = "Tempel perintah ini di terminal, lalu mulai ulang agennya. COSMUS tidak menjalankannya untuk Anda. \
                   Perintah ini hanya berlaku di komputer ini, dan perlu disalin lagi bila COSMUS dipindahkan.";
const HOW_OTHER: &str = "Tambahkan ini ke konfigurasi MCP agennya, lalu mulai ulang agennya. Hanya berlaku di komputer \
                         ini, dan perlu disalin lagi bila COSMUS dipindahkan.";
const NO_PROGRAM: &str = "Program penghubungnya tidak ditemukan di samping COSMUS. Pindahkan COSMUS ke folder Aplikasi, \
                          buka dari sana, lalu kembali ke bagian ini.";
const STUCK: &str = "COSMUS belum bisa menerima agen coding di komputer ini. Tutup COSMUS yang lain bila ada, lalu buka \
                     lagi.";

/// Cara menulis perintahnya.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Way {
    #[default]
    Claude,
    Codex,
    Other,
}

impl Way {
    const ALL: [(Self, &str); 3] =
        [(Self::Claude, "Claude Code"), (Self::Codex, "Codex"), (Self::Other, "Agen lain")];

    /// Kosong bila programnya tidak ada di samping COSMUS.
    fn command(self, door: &GuestDoor, id: &str) -> Option<String> {
        let agent = match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Other => return door.config(id),
        };
        let word = |path: &Path| quoted(&path.to_string_lossy());
        Some(format!(
            "{agent} mcp add cosmus -- {} {} {id}",
            word(door.program.as_ref()?),
            word(&door.socket)
        ))
    }
}

/// Satu kata untuk shell, apa pun isinya.
fn quoted(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Bagian Agen coding dari meja kerja.
pub(crate) struct GuestsDesk {
    is_adding: bool,
    name: Entity<TextField>,
    way: Way,
    /// Sambungan yang perintahnya sedang dibuka.
    opened: Option<String>,
    /// Yang dicabut bila tombolnya ditekan sekali lagi.
    parting: Option<String>,
}

impl GuestsDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let (label, hint) = ("Nama agennya", "Misalnya: Claude Code");
        let name = |cx: &mut Context<TextField>| {
            TextField::new("nama-agen-coding", Kind::Text, label, hint, GUEST_NAME_CHARS, cx)
        };
        Self { is_adding: false, name: cx.new(name), way: Way::default(), opened: None, parting: None }
    }

    pub fn leave(&mut self) {
        self.parting = None;
    }
}

// Tindakan

impl Shell {
    fn guests(&self) -> Option<&Guests> {
        self.reading.as_ref().ok()?.guests.as_ref()
    }

    /// Permintaan yang boleh dijawab pengguna ini.
    pub(crate) fn guest_requests(&self) -> &[GuestRequest] {
        self.guests().filter(|_| self.may(Ability::Automate)).map_or(&[], |guests| &guests.requests)
    }

    fn change_guests(&mut self, change: impl FnOnce(&mut GuestsDesk), cx: &mut Context<Self>) {
        if let Some(Desk { guests, .. }) = &mut self.desk {
            change(guests);
            cx.notify();
        }
    }

    fn add_guest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = self.desk.as_ref().map(|desk| &desk.guests) else { return };
        let name = desk.name.read(cx).text().trim().to_owned();
        if name.is_empty() {
            self.notice = Some(Notice::new(Tone::Attention, "Tulis nama agennya dulu."));
            cx.notify();
            return;
        }
        let key = new_id();
        let then = |shell: &mut Self, id: String, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(desk) = &shell.desk {
                desk.guests.name.update(cx, |field, cx| field.clear(window, cx));
            }
            shell.change_guests(|desk| (desk.is_adding, desk.opened) = (false, Some(id)), cx);
            shell.notice = Some(Notice::new(Tone::Good, "Sekarang tempel perintahnya di terminal Anda."));
        };
        self.act("Menghubungkan…", move |app| app.add_guest(&name, &key), then, window, cx);
    }

    /// Klik pertama bertanya, klik kedua mencabut.
    fn part_with_guest(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let is_sure = self.desk.as_ref().is_some_and(|desk| desk.guests.parting.as_ref() == Some(&id));
        self.change_guests(|desk| desk.parting = (!is_sure).then(|| id.clone()), cx);
        if !is_sure {
            return;
        }
        let then = |shell: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
            shell.change_guests(|desk| desk.opened = None, cx);
            let text = "Sambungannya dicabut. Perintah yang sudah ditempel tidak berlaku lagi.";
            shell.notice = Some(Notice::new(Tone::Good, text));
        };
        self.act("Mencabut…", move |app| app.remove_guest(&id), then, window, cx);
    }
}

// Gambar

impl Shell {
    pub(crate) fn guests_section(&self, guests: &Guests, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.desk.as_ref()?.guests;
        let section = section("agen-coding-judul", "Agen coding").child(muted("agen-coding-bantuan", ABOUT));
        let Some(door) = &guests.door else {
            return Some(section.child(line("agen-coding-belum", "Belum didukung di Windows.")));
        };
        let may_change = self.may(Ability::Automate);
        let rows = guests.known.iter().enumerate();
        let rows: Vec<_> =
            rows.map(|(index, guest)| self.guest_row(index, guest, guests, door, desk, cx)).collect();
        let is_full = guests.known.len() >= GUESTS;
        let add = button(
            "tambah-agen-coding",
            "Hubungkan agen coding",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, _, cx| shell.change_guests(|desk| desk.is_adding = true, cx)),
        );
        let section = section
            .when(door.is_stuck, |section| {
                section.child(notice("agen-coding-macet", &Notice::new(Tone::Attention, STUCK)))
            })
            .when(rows.is_empty(), |section| {
                section.child(line("tanpa-agen-coding", "Belum ada agen coding yang dihubungkan."))
            })
            .children(rows);
        Some(match (may_change, desk.is_adding) {
            (false, _) => {
                let text = "Hanya pemilik dan admin ruang kerja yang bisa mengubahnya.";
                section.child(line("agen-coding-pemilik", text))
            }
            (true, true) => section.child(self.guest_form(desk, cx)),
            (true, false) if is_full => {
                let text = format!("Paling banyak {GUESTS} agen. Cabut salah satu untuk menambah yang lain.");
                section.child(muted("agen-coding-penuh", text))
            }
            (true, false) => section.child(div().flex().child(add)),
        })
    }

    fn guest_form(&self, desk: &GuestsDesk, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let save = button(
            "simpan-agen-coding",
            self.busy.unwrap_or("Hubungkan"),
            Look::Primary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.add_guest(window, cx)),
        );
        let cancel = button(
            "batal-agen-coding",
            "Batal",
            Look::Secondary,
            is_ready,
            cx.listener(|shell, _, _, cx| shell.change_guests(|desk| desk.is_adding = false, cx)),
        );
        panel()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(desk.name.clone())
            .child(muted("nama-agen-bantuan", "Nama ini yang tampil setiap kali agen itu meminta sesi."))
            .child(div().flex().flex_wrap().gap_3().child(save).child(cancel))
    }

    fn guest_row(
        &self,
        index: usize,
        guest: &Guest,
        guests: &Guests,
        door: &GuestDoor,
        desk: &GuestsDesk,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = spelled(&guest.name).into_owned();
        let state = text::guest_state(guest, guests.here.contains(&guest.id));
        let is_ready = self.busy.is_none();
        let is_open = desk.opened.as_ref() == Some(&guest.id);
        let label = if is_open { "Tutup" } else { "Lihat perintahnya" };
        let next = (!is_open).then(|| guest.id.clone());
        let see = button(
            format!("perintah-agen-{index}"),
            label,
            Look::Secondary,
            is_ready,
            cx.listener(move |shell, _, _, cx| {
                let next = next.clone();
                shell.change_guests(|desk| desk.opened = next, cx);
            }),
        )
        .aria_label(format!("{label}: {name}"));
        let part = if desk.parting.as_ref() == Some(&guest.id) { "Ya, cabut" } else { "Cabut" };
        let id = guest.id.clone();
        let parting = button(
            format!("cabut-agen-{index}"),
            part,
            Look::Plain,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.part_with_guest(id.clone(), window, cx)),
        )
        .aria_label(format!("{part} {name}"));
        let row = div()
            .id(("agen-coding", index))
            .role(Role::Group)
            .aria_label(format!("{name}, {}", state.text))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(line("nama", name))
                    .child(chip("keadaan", &state)),
            )
            .when(self.may(Ability::Automate), |row| row.child(see).child(parting));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(row)
            .when(is_open, |column| column.child(self.guest_command(guest, door, desk.way, cx)))
    }

    fn guest_command(&self, guest: &Guest, door: &GuestDoor, way: Way, cx: &mut Context<Self>) -> Div {
        let panel = panel().p_4().flex().flex_col().gap_3();
        let Some(command) = way.command(door, &guest.id) else {
            return panel.child(line("tanpa-penghubung", NO_PROGRAM));
        };
        let ways = Way::ALL.into_iter().enumerate().map(|(index, (one, name))| {
            radio(
                format!("cara-agen-{index}"),
                name,
                one == way,
                cx.listener(move |shell, _, _, cx| shell.change_guests(|desk| desk.way = one, cx)),
            )
        });
        let ways: Vec<_> = ways.collect();
        let copied = command.clone();
        let copy = button(
            "salin-perintah",
            "Salin",
            Look::Primary,
            true,
            cx.listener(move |shell, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                shell.notice = Some(Notice::new(Tone::Good, "Tersalin."));
                cx.notify();
            }),
        );
        let label = "Agen yang dipakai";
        panel
            .child(labelled("cara-agen-label", label, group("cara-agen", label).children(ways)))
            .child(literal("perintah-agen", command))
            .child(muted("perintah-bantuan", if way == Way::Other { HOW_OTHER } else { HOW }))
            .child(div().flex().child(copy))
    }
}

/// Untuk daftar yang menunggu: siapa yang meminta, di mana, dan tujuannya.
pub(crate) fn asked(request: &GuestRequest) -> (String, String) {
    let goal = request.goal.lines().next().unwrap_or_default();
    (
        format!("{} ingin bekerja di {}", spelled(&request.guest), spelled(&request.app)),
        spelled(goal).into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tempat yang memuat spasi, tanda kutip, atau tanda milik shell tetap menjadi satu kata.
    #[test]
    fn the_command_survives_any_folder_name() {
        let program = "/Aplikasi Saya/COSMUS.app/Contents/MacOS/cosmus-mcp";
        let door = GuestDoor {
            program: Some(program.into()),
            socket: "/Data/COSMUS $(x) 'a'/agen.sock".into(),
            is_stuck: false,
        };
        assert_eq!(
            Way::Claude.command(&door, "id-1").unwrap(),
            r"claude mcp add cosmus -- '/Aplikasi Saya/COSMUS.app/Contents/MacOS/cosmus-mcp' '/Data/COSMUS $(x) '\''a'\''/agen.sock' id-1"
        );
        assert!(Way::Codex.command(&door, "id-1").unwrap().starts_with("codex mcp add cosmus -- '"));
        let config: serde_json::Value =
            serde_json::from_str(&Way::Other.command(&door, "id-1").unwrap()).unwrap();
        let server = &config["mcpServers"]["cosmus"];
        assert_eq!(server["command"], program);
        assert_eq!(server["args"], serde_json::json!([door.socket, "id-1"]));
        let door = GuestDoor { program: None, ..door };
        assert!(Way::ALL.into_iter().all(|(way, _)| way.command(&door, "id-1").is_none()));
    }
}
