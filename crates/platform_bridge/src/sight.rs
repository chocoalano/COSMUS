//! Tulisan di satu jendela sesudah gambarnya dilepas: mencari yang disetujui, dan menentukan titik kliknya.
//! Semua letak dalam titik layar, dihitung dari sudut kiri atas.

use cosmus_approval::{Mark, Place, is_prohibited, looks_same, plain};
use cosmus_domain::{automation::LABEL_CHARS, is_readable};

/// Jarak terjauh antara sebuah nama dan kolomnya.
const RIGHT: f64 = 400.;
const BELOW: f64 = 60.;
/// Lebih pendek dari kolom atau tulisan mana pun, jadi tidak ada yang terlompati.
const STEP: f64 = 8.;
const MARGIN: f64 = 4.;
/// Kolom di bawah namanya dicari sejauh ini dari tepi kiri nama itu.
const INDENT: f64 = 16.;

/// Sebuah dialog menaruh pertanyaannya di atas tombolnya.
const ABOVE: f64 = 260.;
const UNDER: f64 = 60.;
const ASIDE: f64 = 280.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    fn right(self) -> f64 {
        self.x + self.width
    }

    fn bottom(self) -> f64 {
        self.y + self.height
    }

    fn middle(self) -> f64 {
        self.y + self.height / 2.
    }

    /// `margin` yang negatif mengecilkan daerahnya.
    pub fn holds(self, (x, y): (f64, f64), margin: f64) -> bool {
        x >= self.x - margin
            && x <= self.right() + margin
            && y >= self.y - margin
            && y <= self.bottom() + margin
    }

    fn meets(self, other: Self) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }

    fn is_beside(self, other: Self) -> bool {
        (self.middle() - other.middle()).abs() < self.height.max(other.height) / 2.
    }
}

pub struct Line {
    pub text: String,
    pub area: Area,
}

/// Satu jendela menurut tulisannya.
pub struct Sight {
    area: Area,
    lines: Vec<Line>,
}

impl Sight {
    pub fn new(area: Area, mut lines: Vec<Line>) -> Self {
        lines.sort_by(|one, other| one.area.middle().total_cmp(&other.area.middle()));
        // Yang sebaris diurutkan dari kiri.
        let mut from = 0;
        while from < lines.len() {
            let first = lines[from].area;
            let row = lines[from..].iter().take_while(|line| line.area.is_beside(first)).count().max(1);
            lines[from..from + row].sort_by(|one, other| one.area.x.total_cmp(&other.area.x));
            from += row;
        }
        Self { area, lines }
    }

    pub fn text(&self) -> String {
        self.lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    pub fn find(&self, text: &str) -> Vec<&Line> {
        self.lines.iter().filter(|line| looks_same(&line.text, text)).collect()
    }

    /// Berapa kali tanda ini terlihat. Tandanya harus menjadi satu baris utuh.
    pub fn signs(&self, sign: &str) -> usize {
        self.lines.iter().filter(|line| says(&line.text, sign)).count()
    }

    /// Letak sebuah tulisan terhadap sudut jendelanya.
    pub fn place_of(&self, line: &Line) -> (f64, f64) {
        (line.area.x + line.area.width / 2. - self.area.x, line.area.middle() - self.area.y)
    }

    /// Tulisan di atas dan di sekeliling sebuah tombol, sejauh satu dialog.
    pub fn near(&self, line: &Line) -> Vec<String> {
        let area = Area {
            x: line.area.x - ASIDE,
            y: line.area.y - ABOVE,
            width: line.area.width + 2. * ASIDE,
            height: line.area.height + ABOVE + UNDER,
        };
        let is_near = |other: &&Line| !std::ptr::eq(*other, line) && area.meets(other.area);
        self.lines.iter().filter(is_near).map(|line| line.text.clone()).collect()
    }

    /// Titik tengah sebuah tulisan. `None` bila di luar jendelanya.
    pub fn on(&self, line: &Line) -> Option<(f64, f64)> {
        let at = (line.area.x + line.area.width / 2., line.area.middle());
        self.area.holds(at, -MARGIN).then_some(at)
    }

    /// Titik di kolom yang dinamai sebuah tulisan. `is_field` menjawab menurut aplikasinya sendiri, jadi letak saja
    /// tidak pernah cukup. Pencarian berhenti di tulisan lain, karena kolom sesudahnya milik nama itu.
    pub fn field(
        &self,
        line: &Line,
        place: Place,
        is_field: impl Fn((f64, f64)) -> bool,
    ) -> Option<(f64, f64)> {
        let from = line.area;
        let steps = |start: f64, reach: f64| {
            let steps = std::iter::successors(Some(start + MARGIN), |at| Some(at + STEP));
            steps.take_while(move |at| *at <= start + reach)
        };
        match place {
            Place::On => self.on(line).filter(|at| is_field(*at)),
            Place::Right => {
                let along = steps(from.right(), RIGHT).map(|x| (x, from.middle()));
                self.first_field(line, along, (MARGIN, 0.), is_field)
            }
            Place::Below => {
                let x = from.x + (from.width / 2.).min(INDENT);
                self.first_field(line, steps(from.bottom(), BELOW).map(|y| (x, y)), (0., MARGIN), is_field)
            }
        }
    }

    fn first_field(
        &self,
        line: &Line,
        along: impl Iterator<Item = (f64, f64)>,
        inward: (f64, f64),
        is_field: impl Fn((f64, f64)) -> bool,
    ) -> Option<(f64, f64)> {
        for at in along {
            if !self.area.holds(at, -MARGIN) {
                return None;
            }
            if is_field(at) {
                // Tepinya sendiri kadang tidak menerima klik.
                let inside = (at.0 + inward.0, at.1 + inward.1);
                return Some(if is_field(inside) { inside } else { at });
            }
            if self.lines.iter().any(|other| !std::ptr::eq(other, line) && other.area.holds(at, 0.)) {
                return None;
            }
        }
        None
    }
}

/// "Belum terkirim" bukan "Terkirim", dan angka yang mirip huruf bukan huruf itu. Hanya huruf besar, spasi, dan titik
/// di akhir yang tidak dibedakan.
fn says(line: &str, sign: &str) -> bool {
    let clean = |text: &str| {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        text.trim_end_matches('.').to_owned()
    };
    !clean(sign).is_empty() && clean(line) == clean(sign)
}

/// Tulisan yang bisa ditunjuk dengan pasti. Judul jendela hanya ikut bila jendelanya lebih dari satu.
pub fn marks(windows: &[(String, Sight)]) -> Vec<Mark> {
    let mut marks = Vec::new();
    for (title, sight) in windows {
        let twins = windows.iter().filter(|(other, _)| other == title).count();
        let is_alone = windows.len() == 1;
        if !is_alone && (twins > 1 || !is_readable(title, LABEL_CHARS)) {
            continue;
        }
        let window = (!is_alone).then(|| title.clone());
        let clear = sight.lines.iter().filter(|line| {
            is_readable(&line.text, LABEL_CHARS)
                && !plain(&line.text).is_empty()
                && !is_prohibited(&line.text)
                && sight.find(&line.text).len() == 1
        });
        marks.extend(clear.map(|line| Mark { text: line.text.clone(), window: window.clone() }));
    }
    marks
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Area = Area { x: 100., y: 100., width: 400., height: 300. };

    fn line(text: &str, x: f64, y: f64, width: f64) -> Line {
        Line { text: text.into(), area: Area { x: 100. + x, y: 100. + y, width, height: 12. } }
    }

    fn sight(lines: Vec<Line>) -> Sight {
        Sight::new(WINDOW, lines)
    }

    /// Titik di kolom yang dinamai `text`, bila kolomnya ada di `fields` (kiri, atas, lebar, tinggi).
    fn field(sight: &Sight, text: &str, place: Place, fields: &[(f64, f64, f64, f64)]) -> Option<(f64, f64)> {
        let [line] = sight.find(text)[..] else { panic!("{text} bukan satu") };
        let areas = fields.iter().map(|(x, y, width, height)| Area {
            x: 100. + x,
            y: 100. + y,
            width: *width,
            height: *height,
        });
        let areas: Vec<_> = areas.collect();
        sight.field(line, place, |at| areas.iter().any(|area| area.holds(at, 0.)))
    }

    #[test]
    fn lines_come_out_in_reading_order() {
        let sight = sight(vec![
            line("Simpan", 300., 200., 40.),
            line("Judul", 20., 41., 30.),
            line("Batal", 200., 203., 30.),
            line("Rapat", 90., 38., 30.),
            line("Laporan", 150., 5., 50.),
        ]);
        assert_eq!(sight.text(), "Laporan\nJudul\nRapat\nBatal\nSimpan");
    }

    /// T83: tepat satu, walaupun ada huruf yang salah terbaca.
    #[test]
    fn a_text_is_found_by_how_it_looks_and_twins_are_counted() {
        let sight = sight(vec![
            line("Sımpan", 10., 50., 40.),
            line("Kirim", 10., 80., 40.),
            line("KIRIM", 10., 110., 40.),
            line("Kirim nanti", 10., 140., 60.),
        ]);
        assert_eq!(sight.find("Simpan").len(), 1);
        assert_eq!(sight.find("Kirim").len(), 2);
        assert_eq!(sight.find("Kirim n").len(), 0);
    }

    #[test]
    fn a_field_is_found_from_its_name_however_far_it_is() {
        let sight = sight(vec![
            line("Judul", 20., 40., 30.),
            line("Nomor faktur", 20., 80., 70.),
            line("Catatan", 20., 120., 50.),
            line("Tulis pesan", 30., 200., 60.),
        ]);
        assert_eq!(field(&sight, "Judul", Place::Right, &[(60., 36., 200., 20.)]), Some((166., 146.)));
        assert_eq!(field(&sight, "Nomor faktur", Place::Right, &[(300., 76., 90., 20.)]), Some((406., 186.)));
        assert_eq!(field(&sight, "Catatan", Place::Below, &[(20., 138., 300., 60.)]), Some((136., 248.)));
        assert_eq!(field(&sight, "Tulis pesan", Place::On, &[(20., 190., 300., 40.)]), Some((160., 306.)));
        let on = sight.find("Judul")[0];
        assert_eq!((sight.on(on), sight.place_of(on)), (Some((135., 146.)), (35., 46.)));
    }

    /// Letak saja tidak pernah cukup: aplikasinya sendiri harus menyebut ada kolom di sana, dan kolom sesudah nama lain
    /// adalah milik nama itu.
    #[test]
    fn a_place_that_is_not_surely_the_field_is_refused() {
        let sight = sight(vec![
            line("Judul", 20., 40., 30.),
            line("Penulis", 20., 66., 40.),
            line("Tepi", 360., 150., 38.),
            line("Bawah", 20., 285., 30.),
            line("Kota", 20., 200., 30.),
            line("Kode", 100., 200., 30.),
        ]);
        assert_eq!(field(&sight, "Judul", Place::Right, &[]), None, "tidak ada kolom");
        let under_the_other = [(20., 84., 200., 14.)];
        assert_eq!(field(&sight, "Judul", Place::Below, &under_the_other), None, "milik Penulis");
        assert!(field(&sight, "Penulis", Place::Below, &under_the_other).is_some());
        let beside_the_other = [(150., 196., 100., 20.)];
        assert_eq!(field(&sight, "Kota", Place::Right, &beside_the_other), None, "milik Kode");
        assert!(field(&sight, "Kode", Place::Right, &beside_the_other).is_some());
        assert_eq!(field(&sight, "Judul", Place::On, &[(60., 36., 200., 20.)]), None, "namanya sendiri");
        assert_eq!(field(&sight, "Tepi", Place::Right, &[(390., 0., 300., 300.)]), None, "di luar jendela");
        assert_eq!(field(&sight, "Bawah", Place::Below, &[(0., 299., 300., 300.)]), None, "di luar jendela");
    }

    /// Tanpa aksesibilitas, dialog yang digambar aplikasinya sendiri hanya terlihat dari tulisan di dekat tombolnya.
    #[test]
    fn the_question_above_a_button_is_near_it() {
        let sight = Sight::new(
            Area { x: 100., y: 100., width: 1_200., height: 900. },
            vec![
                line("Judul jauh di atas", 520., 20., 120.),
                line("Hapus 3 faktur?", 500., 300., 120.),
                line("Batal", 480., 400., 40.),
                line("OK", 600., 400., 30.),
                line("Daftar di samping", 20., 390., 120.),
            ],
        );
        assert_eq!(sight.near(sight.find("OK")[0]), ["Hapus 3 faktur?", "Batal"]);
    }

    /// "Belum terkirim" memuat "Terkirim", tetapi artinya kebalikannya.
    #[test]
    fn a_sign_must_be_the_whole_line() {
        let with = |text: &str| sight(vec![line(text, 20., 40., 150.)]).signs("Terkirim");
        for same in ["Terkirim", "terkirim", " Terkirim. ", "TERKIRIM"] {
            assert_eq!(with(same), 1, "{same}");
        }
        for other in
            ["Belum terkirim", "Terkirim?", "Tidak terkirim", "Terkirim sebagian", "Terk1rim", "Terkirlm", ""]
        {
            assert_eq!(with(other), 0, "{other}");
        }
        let two = sight(vec![line("Terkirim", 20., 40., 50.), line("Terkirim", 20., 80., 50.)]);
        assert_eq!((two.signs("Terkirim"), two.signs("..."), two.signs("Faktur l0")), (2, 0, 0));
        assert_eq!(sight(vec![line("Faktur 10", 20., 40., 50.)]).signs("Faktur lO"), 0, "angka bukan huruf");
    }

    #[test]
    fn only_a_clear_text_can_be_pointed_at() {
        let one = vec![(
            "Laporan".to_owned(),
            sight(vec![
                line("Kirim", 10., 40., 30.),
                line("Batal", 10., 60., 30.),
                line("BATAL", 10., 80., 30.),
                line("—", 10., 100., 30.),
                line("...", 10., 120., 30.),
                line("Нapus", 10., 130., 30.),
                line(&"x".repeat(201), 10., 140., 300.),
            ]),
        )];
        let mark =
            |text: &str, window: Option<&str>| Mark { text: text.into(), window: window.map(Into::into) };
        assert_eq!(marks(&one), [mark("Kirim", None), mark("—", None)]);
        let titled = |title: &str, text: &str| (title.to_owned(), sight(vec![line(text, 10., 40., 30.)]));
        let many = [titled("A", "Satu"), titled("B", "Dua"), titled("B", "Tiga"), titled("", "Empat")];
        assert_eq!(marks(&many), [mark("Satu", Some("A"))]);
    }
}
