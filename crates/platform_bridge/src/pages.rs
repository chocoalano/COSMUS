//! Satu teks dari beberapa layar yang digulir. Baris yang sama dikenali dari letaknya sesudah geseran dihitung, bukan
//! dari isinya, sehingga dua pesan yang sama-sama berbunyi "Siap" tetap dua.

use cosmus_approval::{Way, looks_same};
use cosmus_domain::automation::READ_CHARS;

use crate::sight::{Area, Line, Sight, in_reading_order, letters};

/// Selisih letak satu tulisan yang tidak bergeser di antara dua pembacaan.
const NEAR: f64 = 4.;

/// Baris yang ikut bergulir. Letaknya dihitung dari layar pertama.
struct Moving {
    line: Line,
    /// Letaknya di jendela saat dibaca.
    seen_at: f64,
}

/// Tepi atas dan bawah bagian yang bergulir, menurut semua yang pernah terlihat di sana. Tepi jendelanya tidak bisa
/// dipakai, karena judul dan kolom pesan di luar bagian itu tidak sama tinggi.
#[derive(Clone, Copy)]
struct Edges {
    top: f64,
    bottom: f64,
}

impl Edges {
    fn around(self, moving: &Moving) -> Self {
        let bottom = moving.seen_at + moving.line.area.height;
        Self { top: self.top.min(moving.seen_at), bottom: self.bottom.max(bottom) }
    }
}

impl Moving {
    /// Baris yang terpotong selalu berada tepat di tepinya, jadi yang lebih ke tengah lebih utuh. Bila sama-sama di tepi,
    /// yang dibaca belakangan lebih utuh di tepi tempat isinya masuk, dan kurang utuh di tepi tempat isinya keluar.
    /// Tinggi kotaknya tidak dipakai, karena irisan yang salah terbaca bisa dilaporkan lebih tinggi dari barisnya.
    fn is_clearer_than(&self, earlier: &Self, edges: Edges, way: Way) -> bool {
        let above = |moving: &Self| moving.seen_at - edges.top;
        let below = |moving: &Self| edges.bottom - moving.seen_at - moving.line.area.height;
        let inner = above(self).min(below(self)) - above(earlier).min(below(earlier));
        if inner.abs() > NEAR {
            return inner > 0.;
        }
        let is_above = above(self) < below(self);
        is_above == (way == Way::Up)
    }
}

pub struct Pages {
    way: Way,
    /// Yang tetap di tempatnya, seperti judul atau daftar di sampingnya. Baru diketahui sesudah geseran pertama.
    still: Vec<Line>,
    moving: Vec<Moving>,
    edges: Edges,
    last: Vec<Line>,
    shift: f64,
    has_moved: bool,
}

impl Pages {
    pub fn new(way: Way, first: Sight) -> Self {
        let moving =
            first.lines.iter().map(|line| Moving { line: line.clone(), seen_at: line.area.y }).collect();
        let edges = Edges { top: f64::INFINITY, bottom: f64::NEG_INFINITY };
        Self { way, still: Vec::new(), moving, edges, last: first.lines, shift: 0., has_moved: false }
    }

    /// Menambahkan layar sesudah satu geseran. `false` bila tidak ada yang bergeser, sehingga ujungnya sudah tercapai.
    pub fn add(&mut self, sight: Sight) -> bool {
        let (old, now) = (&self.last, &sight.lines);
        if now.iter().all(|line| has_twin(line, old, 0.)) {
            return false;
        }
        let shift = shift_of(self.way, old, now);
        let columns: Vec<f64> = shift.map_or_else(Vec::new, |shift| {
            let has_moved = |line: &&Line| has_twin(line, old, -shift) && !has_twin(line, old, 0.);
            now.iter().filter(has_moved).map(|line| line.area.x).collect()
        });
        // Di kolom yang bergulir, baris berikutnya yang berbunyi sama bisa jatuh tepat di tempat baris sebelumnya. Yang
        // lama ketahuan bergeser, atau yang baru ketahuan berasal dari tempat lain.
        // Selisihnya dua kali lipat, karena geserannya sendiri hasil dua pembacaan.
        let came_from = |line: &Line, among: &[Line], shift: f64| {
            among.iter().any(|other| {
                is_twin(line, other, shift, 2. * NEAR) && is_nearer(line.area.y - other.area.y, shift)
            })
        };
        let is_still = |line: &&Line| {
            let is_passing = |shift: f64| {
                columns.iter().any(|x| shares_column(line, *x))
                    && (came_from(line, old, shift) || came_from(line, now, -shift))
            };
            let stays =
                has_twin(line, old, 0.) || old.iter().chain(&self.still).any(|other| is_flicker(line, other));
            stays && !shift.is_some_and(is_passing)
        };
        let (still, new): (Vec<&Line>, Vec<&Line>) = now.iter().partition(is_still);
        self.shift += shift.unwrap_or_else(|| {
            if !self.has_jumped(now, &still, &new) {
                return 0.;
            }
            // Tanpa satu pun baris yang sama, layarnya dianggap bersambung tepat di ujung yang sebelumnya.
            match self.way {
                Way::Up => sight.area.height,
                Way::Down => -sight.area.height,
            }
        });
        if !self.has_moved {
            self.has_moved = true;
            let first = std::mem::take(&mut self.moving);
            let is_still = |old: &Moving| {
                still.iter().any(|line| is_twin(line, &old.line, 0., NEAR) || is_flicker(line, &old.line))
            };
            let (still, moving): (Vec<_>, Vec<_>) = first.into_iter().partition(is_still);
            self.still = still.into_iter().map(|old| old.line).collect();
            self.edges = moving.iter().fold(self.edges, Edges::around);
            self.moving = moving;
        }
        let mut has_more = shift.is_some();
        let place = |line: &Line| {
            let area = Area { y: line.area.y - self.shift, ..line.area };
            Moving { line: Line { text: line.text.clone(), area }, seen_at: line.area.y }
        };
        let new: Vec<Moving> = new.into_iter().map(place).collect();
        self.edges = new.iter().fold(self.edges, Edges::around);
        for new in new {
            // Satu baris yang terpotong bisa terbaca sebagai beberapa irisan, dan semuanya digantikan baris utuhnya.
            let is_same = |old: &Moving| is_same_spot(old.line.area, new.line.area);
            let is_clearer = |old: &Moving| new.is_clearer_than(old, self.edges, self.way);
            if self.moving.iter().any(|old| is_same(old) && !is_clearer(old)) {
                continue;
            }
            let before = self.moving.len();
            self.moving.retain(|old| !is_same(old));
            has_more |= self.moving.len() == before;
            self.moving.push(new);
        }
        self.last = sight.lines;
        has_more
    }

    /// Isinya berganti seluruhnya. Kalau tidak, hanya beberapa baris yang terbaca lain di tempatnya, seperti jam atau
    /// baris yang terpotong. Sebelum yang diam diketahui, yang dihitung hanya yang sekolom dengan yang berganti.
    fn has_jumped(&self, now: &[Line], still: &[&Line], new: &[&Line]) -> bool {
        let is_there = |line: &Line, among: &[Line]| {
            has_twin(line, among, 0.) || among.iter().any(|other| is_flicker(line, other))
        };
        let gone: Vec<&Line> = self.last.iter().filter(|line| !is_there(line, now)).collect();
        let changed = || gone.iter().chain(new).map(|line| line.area);
        let from = changed().map(|area| area.x).fold(f64::INFINITY, f64::min);
        let to = changed().map(Area::right).fold(f64::NEG_INFINITY, f64::max);
        let is_among = |line: &Line| self.has_moved || line.area.x < to && from < line.area.right();
        let stays = still.iter().filter(|line| !is_there(line, &self.still) && is_among(line)).count();
        gone.len().max(new.len()) > stays
    }

    /// Lebih panjang dari [`READ_CHARS`] bila ada yang harus dibuang, supaya penyimpan tahu teksnya terpotong. Yang
    /// dibuang adalah yang terjauh dari layar pertama.
    pub fn text(self) -> String {
        let Self { way, still, moving, .. } = self;
        let mut moving: Vec<Line> = moving.into_iter().map(|moving| moving.line).collect();
        in_reading_order(&mut moving);
        let mut head = joined(&still);
        if !head.is_empty() {
            head.push('\n');
        }
        let body = joined(&moving);
        let room = READ_CHARS.saturating_sub(head.chars().count());
        let over = body.chars().count().saturating_sub(room);
        match way {
            Way::Up if over > 0 => head.chars().chain(body.chars().skip(over)).chain(['\n']).collect(),
            _ => head + &body,
        }
    }

    /// Menggulir lagi hanya menambah yang akan dibuang.
    pub fn is_full(&self) -> bool {
        let lines = self.still.iter().chain(self.moving.iter().map(|moving| &moving.line));
        lines.map(|line| line.text.chars().count() + 1).sum::<usize>() > READ_CHARS
    }
}

/// Geseran yang paling banyak disepakati baris yang sama di dua layar, ke arah yang diminta. Baris yang berulang tidak
/// ikut memilih, karena pasangannya tidak pasti. Kolom yang sebagian besar barisnya diam tidak bergeser.
fn shift_of(way: Way, old: &[Line], now: &[Line]) -> Option<f64> {
    let only = |line: &Line, among: &[Line]| {
        let mut same = among
            .iter()
            .filter(|other| shares_column(line, other.area.x) && looks_same(&line.text, &other.text))
            .map(|other| other.area.y);
        same.next().filter(|_| same.next().is_none())
    };
    let votes = now.iter().filter_map(|line| Some((line.area.x, only(line, now)? - only(line, old)?)));
    let votes: Vec<(f64, f64)> = votes.collect();
    let strength = |wanted: f64| {
        let has_moved = |shift: f64| (shift - wanted).abs() <= NEAR && is_nearer(shift, wanted);
        let beside = |x: f64| votes.iter().any(|(at, shift)| has_moved(*shift) && (x - at).abs() <= NEAR);
        let moved = votes.iter().filter(|(_, shift)| has_moved(*shift)).count();
        let stayed =
            votes.iter().filter(|(x, shift)| shift.abs() <= NEAR && !has_moved(*shift) && beside(*x)).count();
        (moved >= stayed).then_some(moved)
    };
    let is_wanted = |shift: f64| shift.abs() > NEAR && (way == Way::Up) == (shift > 0.);
    let known = votes.iter().filter(|(_, shift)| is_wanted(*shift));
    let known = known.filter_map(|(_, shift)| Some((strength(*shift)?, *shift)));
    // Bila sama banyak, geseran yang lebih kecil tidak melompati apa pun.
    let best = known.max_by(|(one, by), (other, by_other)| {
        one.cmp(other).then_with(|| by_other.abs().total_cmp(&by.abs()))
    });
    best.map(|(_, shift)| shift)
}

/// Lebih dekat ke geserannya daripada ke tempat semula. Geseran terakhir sebelum ujung bisa sependek getaran bacanya.
fn is_nearer(moved: f64, shift: f64) -> bool {
    (moved - shift).abs() < moved.abs()
}

/// Sekolom dengan tulisan yang mulai di `x`.
fn shares_column(line: &Line, x: f64) -> bool {
    (line.area.x - x).abs() <= NEAR
}

fn has_twin(line: &Line, among: &[Line], shift: f64) -> bool {
    among.iter().any(|other| is_twin(line, other, -shift, NEAR))
}

/// Tulisan yang sama di kolom yang sama, dengan `line` sejauh `shift` di bawah `other`.
fn is_twin(line: &Line, other: &Line, shift: f64, reach: f64) -> bool {
    shares_column(line, other.area.x)
        && (line.area.y - other.area.y - shift).abs() <= reach
        && looks_same(&line.text, &other.text)
}

/// Tulisan yang sama di tempat yang sama, walaupun tanda di depannya hanya kadang terbaca.
fn is_flicker(one: &Line, other: &Line) -> bool {
    let is_beside = one.area.x < other.area.right() && other.area.x < one.area.right();
    let seen = letters(&one.text);
    let is_level = (one.area.middle() - other.area.middle()).abs() <= NEAR;
    is_level && is_beside && !seen.is_empty() && seen == letters(&other.text)
}

/// Irisan baris yang terpotong tepi layar berada di tempat yang sama dengan baris utuhnya, walaupun titik tengahnya jauh.
fn is_same_spot(one: Area, other: Area) -> bool {
    let shared = (one.y + one.height).min(other.y + other.height) - one.y.max(other.y);
    shared > one.height.min(other.height) / 2. && one.x < other.right() && other.x < one.right()
}

fn joined(lines: &[Line]) -> String {
    lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Area = Area { x: 50., y: 80., width: 600., height: 430. };
    /// Isinya bergulir di antara judul dan kolom pesan, tidak tepat di tengah jendela.
    const TOP: f64 = 90.;
    const BOTTOM: f64 = 370.;
    const ROW: f64 = 22.;

    /// Percakapan dengan judul dan daftar di samping yang tidak ikut bergulir. `offset` adalah tinggi yang sudah
    /// tergulung ke atas.
    fn screen(talk: &[String], offset: f64) -> Sight {
        let line = |text: &str, x: f64, y: f64| Line {
            text: text.into(),
            area: Area { x: WINDOW.x + x, y: WINDOW.y + y, width: 120., height: 14. },
        };
        let mut lines = vec![
            line("Grup Keluarga", 260., 20.),
            line("Budi", 10., 90.),
            line("Siap", 10., 130.),
            line("Tulis pesan", 260., 400.),
        ];
        for (index, text) in talk.iter().enumerate() {
            let y = TOP + index as f64 * ROW - offset;
            // Dari yang terpotong tepinya hanya irisan yang terlihat, dan irisan itu terbaca salah.
            let (top, bottom) = (y.max(TOP), (y + 14.).min(BOTTOM));
            if bottom - top < 3. {
                continue;
            }
            let is_cut = bottom - top < 14.;
            // Pembacaan yang sama tidak pernah persis sama letaknya.
            let jitter = if index % 2 == 0 { 0.6 } else { -0.7 };
            let text = if is_cut { format!("~{index}~") } else { text.clone() };
            let mut line = line(&text, 260., top + jitter);
            // Irisan yang cukup besar dilaporkan lebih tinggi dari baris utuhnya, seperti yang terjadi di macOS 26.
            line.area.height = if is_cut && bottom - top > 8. { 15. } else { bottom - top };
            // Satu baris yang terpotong bisa terbaca sebagai dua irisan yang bersebelahan.
            if is_cut {
                line.area.width = 50.;
                let area = Area { x: line.area.x + 65., y: line.area.y + 0.4, ..line.area };
                lines.push(Line { text: format!("a{index}-"), area });
            }
            lines.push(line);
        }
        Sight::new(WINDOW, lines)
    }

    fn talk(count: usize) -> Vec<String> {
        // Tiap pesan ketiga berbunyi sama.
        (0..count).map(|n| if n % 3 == 2 { "Siap".into() } else { format!("Pesan nomor {n}") }).collect()
    }

    fn body(text: &str) -> Vec<&str> {
        let mut lines: Vec<_> = text.lines().collect();
        // Masing-masing hanya sekali, dan "Siap" di daftar samping tampil sebelum yang di percakapan.
        for still in ["Grup Keluarga", "Budi", "Siap", "Tulis pesan"] {
            let index = lines.iter().position(|line| *line == still).unwrap();
            lines.remove(index);
        }
        lines
    }

    #[test]
    fn a_long_conversation_becomes_one_text_without_twins_or_holes() {
        let talk = talk(60);
        let last = talk.len() as f64 * ROW - (BOTTOM - TOP);
        for step in (50..=180).map(f64::from) {
            let mut down = Pages::new(Way::Down, screen(&talk, 0.));
            let mut up = Pages::new(Way::Up, screen(&talk, last));
            let mut at = 0.;
            while at < last {
                let is_whole = at + step <= last;
                at = f64::min(at + step, last);
                let has_more = [down.add(screen(&talk, at)), up.add(screen(&talk, last - at))];
                assert!(!is_whole || has_more == [true, true], "{step} {at}");
            }
            for (way, text) in [("turun", down.text()), ("naik", up.text())] {
                assert_eq!(body(&text), talk, "{way} {step}");
                assert!(text.starts_with("Grup Keluarga\nBudi\nSiap\nTulis pesan\n"), "{text}");
            }
        }
    }

    /// Judul yang tetap di tempatnya kadang terbaca dengan tanda di depannya, atau tidak terbaca di satu layar.
    #[test]
    fn a_heading_that_flickers_is_not_a_message() {
        let talk = talk(60);
        let reads = |lines: &mut Vec<Line>, turn: usize| match turn {
            0 => {}
            1 => {
                let heading = lines.iter_mut().find(|line| line.text == "Grup Keluarga").unwrap();
                heading.text = "• Grup Keluarga".into();
                heading.area.x -= 11.;
            }
            2 => lines.retain(|line| line.text != "Grup Keluarga"),
            _ => {}
        };
        for order in [[0, 1, 0, 1], [1, 0, 1, 0], [0, 0, 2, 0], [0, 0, 2, 1]] {
            let seen = |index: usize| {
                // Sesudah digeser, tempat judulnya jatuh di sela dua pesan, jadi tidak ada pesan yang menggantikannya.
                let offset = if index == 0 { 0. } else { index as f64 * 154. - 7. };
                let mut sight = screen(&talk, offset);
                reads(&mut sight.lines, order[index]);
                sight
            };
            let mut pages = Pages::new(Way::Down, seen(0));
            (1..order.len()).for_each(|index| assert!(pages.add(seen(index))));
            let text = pages.text();
            assert_eq!(text.matches("Grup Keluarga").count(), 1, "{order:?}: {text}");
            assert!(text.contains("Pesan nomor 30\n"), "{text}");
            assert!(text.find("Grup Keluarga") < text.find("Tulis pesan"), "bukan bagian isinya: {text}");
        }
    }

    /// Pembacaan macOS yang sebenarnya atas jendela di `tests/gulir_macos.rs`. Letak yang bergetar dan baris terpotong
    /// yang tiap kali terbaca lain tidak tertiru oleh layar buatan.
    #[test]
    fn what_macos_really_read_becomes_one_text() {
        let words = ["Rapat jam", "Laporan toko", "Siap", "Kirim barang", "Stok gudang"];
        let row = |n: usize| if n % 5 == 2 { "Siap".into() } else { format!("{} {}", words[n % 5], n + 100) };
        let talk: Vec<String> = (0..40).map(row).collect();
        let sights =
            [include_str!("../tests/rekaman/gulir-330.txt"), include_str!("../tests/rekaman/gulir-40.txt")];
        for (way, sights) in sights.into_iter().flat_map(recorded) {
            let mut sights = sights.into_iter();
            let mut pages = Pages::new(way, sights.next().unwrap());
            for sight in sights {
                pages.add(sight);
            }
            let text = pages.text();
            let (still, body) = text.split_once("Tulis pesan\n").unwrap();
            assert_eq!(body.lines().collect::<Vec<_>>(), talk, "{way:?}");
            assert_eq!(still.matches("Grup Keluarga").count(), 2, "judul dan daftarnya: {still}");
        }
    }

    /// Tiap baris rekaman berisi `UP`, `DOWN` atau `ADD` dengan letak jendelanya, atau `L` dengan letak dan tulisannya.
    fn recorded(record: &str) -> Vec<(Way, Vec<Sight>)> {
        let mut runs: Vec<(Way, Vec<Sight>)> = Vec::new();
        for line in record.lines() {
            let parts: Vec<&str> = line.splitn(6, '|').collect();
            let at = |index: usize| parts[index].parse::<f64>().unwrap();
            let area = Area { x: at(1), y: at(2), width: at(3), height: at(4) };
            match parts[0] {
                "UP" => runs.push((Way::Up, Vec::new())),
                "DOWN" => runs.push((Way::Down, Vec::new())),
                _ => {}
            }
            let sights = &mut runs.last_mut().unwrap().1;
            match parts.get(5) {
                Some(text) => sights.last_mut().unwrap().lines.push(Line { text: (*text).into(), area }),
                None => sights.push(Sight { area, lines: Vec::new() }),
            }
        }
        runs
    }

    #[test]
    fn the_end_is_noticed() {
        let talk = talk(20);
        let mut pages = Pages::new(Way::Down, screen(&talk, 100.));
        assert!(pages.add(screen(&talk, 160.)));
        assert!(!pages.add(screen(&talk, 160.)), "tidak bergeser lagi");
        // Isi yang muat di satu layar tetap utuh.
        let short = screen(&talk[..3], 0.);
        let whole = short.text();
        let mut pages = Pages::new(Way::Down, short);
        assert!(!pages.add(screen(&talk[..3], 0.)));
        assert_eq!(pages.text(), whole);
    }

    /// Geseran yang melewati semua yang terlihat tidak menghilangkan apa yang sudah dibaca, walaupun daftar di sampingnya
    /// lebih panjang dari isinya.
    #[test]
    fn screens_without_a_common_line_are_put_one_after_the_other() {
        let talk: Vec<String> = (0..60).map(|n| format!("Pesan nomor {n}")).collect();
        let beside = |offset: f64| {
            let mut sight = screen(&talk, offset);
            sight.lines.extend((0..25).map(|row| Line {
                text: format!("Obrolan {row}"),
                area: Area {
                    x: WINDOW.x + 10.,
                    y: WINDOW.y + 16. * f64::from(row),
                    width: 120.,
                    height: 12.,
                },
            }));
            sight
        };
        // Sekali melompat pada geseran pertama, sekali sesudah yang diam diketahui.
        for (before, first, then) in [(&[][..], 3, 33), (&[154.][..], 10, 40)] {
            let mut pages = Pages::new(Way::Down, beside(0.));
            before.iter().for_each(|offset| assert!(pages.add(beside(*offset))));
            assert!(pages.add(beside(before.iter().sum::<f64>() + 660.)));
            let text = pages.text();
            let at = |number: usize| text.find(&format!("Pesan nomor {number}\n"));
            assert!(at(first).is_some() && at(first) < at(then), "{text}");
        }
    }

    /// Satu tulisan yang bergetar lebih jauh dari biasanya tidak membuat layar yang diam dianggap bergeser.
    #[test]
    fn a_shaky_reading_is_not_a_scroll() {
        let read = |moved: [f64; 5]| -> Vec<Line> {
            let line = |(row, by): (usize, f64)| Line {
                text: format!("Pesan nomor {row}"),
                area: Area { x: 300., y: 100. + 22. * row as f64 + by, width: 90., height: 14. },
            };
            moved.into_iter().enumerate().map(line).collect()
        };
        let old = read([0.; 5]);
        for (way, sign) in [(Way::Up, 1.), (Way::Down, -1.)] {
            let shift = |moved: [f64; 5]| shift_of(way, &old, &read(moved.map(|by| by * sign)));
            assert_eq!(shift([0.6, 1.2, 4.4, 1.8, 0.6]), None);
            assert!(shift([5.4, 6.2, 5.8, 6., 5.1]).is_some(), "geseran terakhir yang pendek");
        }
    }

    /// Yang terlalu panjang membuang yang terjauh dari layar pertama, dan mengakuinya.
    #[test]
    fn a_text_that_is_too_long_keeps_the_side_it_started_from() {
        let talk: Vec<String> = (0..60).map(|n| format!("Pesan nomor {n} {}", "x".repeat(300))).collect();
        let last = talk.len() as f64 * ROW - (BOTTOM - TOP);
        for way in [Way::Up, Way::Down] {
            let offset = |at: f64| if way == Way::Up { last - at } else { at };
            let mut pages = Pages::new(way, screen(&talk, offset(0.)));
            let mut at = 0.;
            while !pages.is_full() {
                at += 154.;
                assert!(pages.add(screen(&talk, offset(at))));
            }
            let text = pages.text();
            assert!(text.chars().count() > READ_CHARS, "penyimpan tidak tahu teksnya terpotong");
            let kept: String = text.chars().take(READ_CHARS).collect();
            let near = if way == Way::Up { "Pesan nomor 59 " } else { "Pesan nomor 0 " };
            assert!(kept.contains(near) && kept.starts_with("Grup Keluarga\n"), "{way:?}");
            assert!(way == Way::Down || kept.ends_with('x'), "pesan terbaru utuh");
        }
    }
}
