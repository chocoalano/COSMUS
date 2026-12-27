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

/// Daftar percakapan mulai di sepertiga kiri jendelanya. Ujung kanannya mengikuti kolom waktunya, atau sepertiga ini bila
/// kolom itu tidak terlihat.
const LIST: f64 = 1. / 3.;
/// Judul percakapan yang terbuka paling jauh dari tepi atas jendelanya.
const HEADING: f64 = 76.;
/// Gambar dan jarak di sebelah kiri judul itu.
const PICTURE: f64 = 90.;
/// Awal nama yang cukup untuk mengenali nama yang terpotong di daftarnya.
const CUT_NAME_CHARS: usize = 4;
/// Huruf yang boleh terbaca lain di judulnya, paling banyak separuh namanya.
const MISREAD: usize = 4;
/// Nama yang lebih pendek dari ini harus terbaca sama persis.
const LEAST_LETTERS: usize = 4;

/// Waktu di daftar percakapan rata kanan, dan letaknya paling jauh berbeda sebesar ini.
const EDGE: f64 = 16.;
/// Satu baris dengan waktu bisa berarti apa saja.
const LEAST_TALKS: usize = 2;
const DAYS: [&str; 19] = [
    "hari ini",
    "kemarin",
    "senin",
    "selasa",
    "rabu",
    "kamis",
    "jumat",
    "jum'at",
    "sabtu",
    "minggu",
    "today",
    "yesterday",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Area {
    pub fn right(self) -> f64 {
        self.x + self.width
    }

    fn bottom(self) -> f64 {
        self.y + self.height
    }

    pub fn middle(self) -> f64 {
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

    pub fn is_beside(self, other: Self) -> bool {
        (self.middle() - other.middle()).abs() < self.height.max(other.height) / 2.
    }
}

#[derive(Clone)]
pub struct Line {
    pub text: String,
    pub area: Area,
}

/// Satu jendela menurut tulisannya.
#[derive(Clone)]
pub struct Sight {
    pub area: Area,
    pub lines: Vec<Line>,
    /// Ujung kanan daftar di sebelah kiri. Yang mulai sesudah ini adalah isi yang sedang terbuka.
    list_end: f64,
}

/// Dari atas ke bawah. Yang sebaris diurutkan dari kiri.
pub fn in_reading_order(lines: &mut [Line]) {
    lines.sort_by(|one, other| one.area.middle().total_cmp(&other.area.middle()));
    let mut from = 0;
    while from < lines.len() {
        let first = lines[from].area;
        let row = lines[from..].iter().take_while(|line| line.area.is_beside(first)).count().max(1);
        lines[from..from + row].sort_by(|one, other| one.area.x.total_cmp(&other.area.x));
        from += row;
    }
}

impl Sight {
    pub fn new(area: Area, mut lines: Vec<Line>) -> Self {
        in_reading_order(&mut lines);
        let list_end = area.x + area.width * LIST;
        let mut sight = Self { area, lines, list_end };
        if let Some((_, edge)) = sight.timed() {
            sight.list_end = edge + EDGE;
        }
        sight
    }

    pub fn text(&self) -> String {
        self.lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n")
    }

    pub fn find(&self, text: &str) -> Vec<&Line> {
        self.lines.iter().filter(|line| looks_same(&line.text, text)).collect()
    }

    /// Baris dengan nama itu di daftar sebelah kiri.
    pub fn listed(&self, name: &str) -> Vec<&Line> {
        self.find(name).into_iter().filter(|line| self.is_in_list(line)).collect()
    }

    /// Seperti `listed`. Bila tidak ada, baris yang hanya berbeda simbolnya juga diterima, karena orang jarang mengetik
    /// emoji di sebuah nama. Huruf dan angkanya tetap harus sama seluruhnya.
    pub fn called(&self, name: &str) -> Vec<&Line> {
        let same = self.listed(name);
        if same.is_empty() { self.list().filter(|line| is_exactly(&line.text, name)).collect() } else { same }
    }

    pub fn list(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|line| self.is_in_list(line))
    }

    /// Titik di atas daftar percakapannya, tempat daftar itu bisa digulir. Menu di sebelah kirinya bisa lebih lebar dari
    /// daftarnya sendiri dan tidak ikut bergulir, jadi letaknya diambil dari nama dan waktu yang terbaca di sana.
    pub fn over_list(&self) -> Option<(f64, f64)> {
        let (rows, edge) = self.timed()?;
        let from = rows.iter().map(|row| row.area.x).min_by(f64::total_cmp)?;
        let far = |row: &Line| (row.area.middle() - self.area.middle()).abs();
        let row = rows.iter().min_by(|one, other| far(one).total_cmp(&far(other)))?;
        Some((f64::midpoint(from, edge), row.area.middle()))
    }

    /// Judul percakapan itu, bila sedang terbuka di sebelah kanan daftarnya.
    pub fn heading(&self, name: &str) -> Option<&Line> {
        self.headings().find(|line| is_same_name(&line.text, name))
    }

    /// Judul yang hurufnya sama seluruhnya. Untuk mengirim, yang hanya mirip atau terpotong tidak cukup.
    pub fn exact_heading(&self, name: &str) -> Option<&Line> {
        self.headings().find(|line| is_exactly(&line.text, name))
    }

    /// Berapa baris daftarnya yang bernama itu, juga bila yang berbeda hanya emojinya.
    pub fn namesakes(&self, name: &str) -> usize {
        self.list().filter(|row| is_exactly(&row.text, name)).count()
    }

    fn headings(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|line| !self.is_in_list(line) && line.area.middle() - self.area.y <= HEADING)
    }

    /// Judul yang tampil sesudah `name` diklik di `before`. Emoji sering terbaca lain di daftar dan di judulnya, jadi
    /// judul yang hampir sama juga diterima. Yang ditolak adalah judul yang sama dekatnya dengan percakapan lain di
    /// daftarnya, atau yang sudah terbukti milik salah satu `others`.
    pub fn opened(&self, name: &str, before: &Self, others: &[String]) -> Option<&Line> {
        self.heading(name).or_else(|| {
            let far = |line: &Line| misread(&line.text, name);
            let title = self.headings().filter(|line| is_near(line, name)).min_by_key(|line| far(line))?;
            let is_rival =
                |row: &Line| !looks_same(&row.text, name) && misread(&title.text, &row.text) <= far(title);
            // Baris yang terpilih berganti warna, dan namanya sendiri bisa ikut terbaca lain. Daftar yang sekarang hanya
            // dipakai bila namanya masih ada di sana.
            let now = (!self.listed(name).is_empty()).then_some(self);
            let has_rival = [Some(before), now].into_iter().flatten().any(|sight| sight.list().any(is_rival))
                || others.iter().any(|other| looks_same(other, &title.text));
            (!has_rival).then_some(title)
        })
    }

    /// Hanya yang ada di bawah dan di sebelah kanan judul itu, tanpa daftarnya.
    pub fn under_heading(&self, name: &str) -> Option<Self> {
        let heading = self.heading(name)?.area;
        let from = (heading.x - PICTURE).max(self.list_end);
        let is_under = |line: &&Line| line.area.x >= from && line.area.y > heading.bottom();
        Some(Self { lines: self.lines.iter().filter(is_under).cloned().collect(), ..*self })
    }

    /// Nama di daftarnya. Cuplikan pesan di bawah nama tidak punya waktu sendiri, dan waktu di sebelah kanan daftarnya
    /// milik pesan yang sedang terbuka.
    fn talks(&self) -> Vec<&Line> {
        let is_name = |line: &&Line| {
            is_readable(&line.text, LABEL_CHARS)
                && !plain(&line.text).is_empty()
                && self.listed(&line.text).len() == 1
        };
        self.timed().map(|(rows, _)| rows.into_iter().filter(is_name).collect()).unwrap_or_default()
    }

    /// Baris itu terbukti nama di daftar percakapan, karena waktunya ada di kolom daftar itu.
    pub fn is_talk(&self, line: &Line) -> bool {
        self.timed().is_some_and(|(rows, _)| rows.iter().any(|row| std::ptr::eq(*row, line)))
    }

    /// Baris daftar yang di ujung kanannya ada waktu, dan ujung kanan kolom waktu itu. Kosong bila tidak cukup banyak
    /// untuk disebut daftar.
    fn timed(&self) -> Option<(Vec<&Line>, f64)> {
        let time_of = |line: &Line| {
            let right = |other: &&Line| other.area.is_beside(line.area) && other.area.x >= line.area.right();
            let next =
                self.lines.iter().filter(right).min_by(|one, other| one.area.x.total_cmp(&other.area.x));
            next.filter(|next| is_moment(&next.text)).map(|next| next.area.right())
        };
        let rows: Vec<_> = self
            .list()
            .filter(|line| !is_moment(&line.text))
            .filter_map(|line| Some((line, time_of(line)?)))
            .collect();
        let edge = rows.iter().map(|(_, edge)| *edge).min_by(f64::total_cmp)?;
        let rows: Vec<_> =
            rows.into_iter().filter(|(_, at)| at - edge <= EDGE).map(|(line, _)| line).collect();
        (rows.len() >= LEAST_TALKS).then_some((rows, edge))
    }

    fn is_in_list(&self, line: &Line) -> bool {
        line.area.x < self.list_end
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

/// Daftar yang sempit memotong nama yang panjang, sedangkan judulnya menampilkan nama itu utuh.
fn is_same_name(heading: &str, name: &str) -> bool {
    let cut = name.trim_end().strip_suffix('…').or_else(|| name.trim_end().strip_suffix("..."));
    let begins = |start: &str| start.chars().count() >= CUT_NAME_CHARS && plain(heading).starts_with(start);
    looks_same(heading, name) || cut.is_some_and(|start| begins(&plain(start)))
}

fn is_exactly(line: &str, name: &str) -> bool {
    let wanted = letters(name);
    !wanted.is_empty() && letters(line) == wanted
}

/// Tanpa spasi dan tanda.
pub fn letters(text: &str) -> Vec<char> {
    plain(text).chars().filter(|letter| letter.is_alphanumeric()).collect()
}

/// Berapa huruf yang berbeda antara judul dan nama itu. Nama yang terpotong dibandingkan dengan awal judulnya.
fn misread(title: &str, name: &str) -> usize {
    let is_cut = name.trim_end().ends_with('…') || name.trim_end().ends_with("...");
    let (title, name) = (letters(title), letters(name));
    let mut row: Vec<usize> = (0..=name.len()).collect();
    let mut least = name.len();
    for (index, letter) in title.iter().enumerate() {
        let mut before = index;
        row[0] = index + 1;
        for (at, other) in name.iter().enumerate() {
            let swapped = before + usize::from(letter != other);
            before = row[at + 1];
            row[at + 1] = swapped.min(before + 1).min(row[at] + 1);
        }
        least = least.min(row[name.len()]);
    }
    if is_cut && name.len() >= CUT_NAME_CHARS { least } else { row[name.len()] }
}

fn is_near(title: &Line, name: &str) -> bool {
    let shortest = letters(&title.text).len().min(letters(name).len());
    let far = misread(&title.text, name);
    shortest >= LEAST_LETTERS && far <= MISREAD && far * 2 <= shortest
}

/// Nama percakapan di daftar sebelah kiri jendelanya, dari atas ke bawah. Dikenali dari waktu pesan terakhirnya, yang
/// berjajar di tepi kanan daftar itu. Kosong bila tidak ada jendela dengan daftar seperti itu.
pub fn talks(windows: &[(String, Sight)]) -> Vec<Mark> {
    let mut best = Vec::new();
    for (title, sight) in windows {
        let is_alone = windows.len() == 1;
        let twins = windows.iter().filter(|(other, _)| other == title).count();
        if !is_alone && (twins > 1 || !is_readable(title, LABEL_CHARS)) {
            continue;
        }
        let names = sight.talks();
        if names.len() > best.len() {
            let window = (!is_alone).then(|| title.clone());
            let mark = |line: &Line| Mark { text: line.text.clone(), window: window.clone() };
            best = names.into_iter().map(mark).collect();
        }
    }
    best
}

/// "10.32", "9:05 PM", "24/12/2026", "Kemarin", atau nama hari.
fn is_moment(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    if DAYS.contains(&text.as_str()) {
        return true;
    }
    // Pengenal cepat membaca "24/12/26" sebagai "24112126".
    let is_slashed = |digits: &[u8]| {
        let [d, _, b'1', m, n, b'1', _, _] = digits else { return false };
        digits.iter().all(u8::is_ascii_digit) && *d <= b'3' && (*m == b'0' || *m == b'1' && *n <= b'2')
    };
    if is_slashed(text.as_bytes()) {
        return true;
    }
    let time = text.trim_end_matches("am").trim_end_matches("pm").trim();
    let parts: Vec<_> = time.split(['.', ':', '/', '-']).collect();
    (2..=3).contains(&parts.len())
        && parts
            .iter()
            .all(|part| (1..=4).contains(&part.len()) && part.bytes().all(|digit| digit.is_ascii_digit()))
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

    /// Daftar percakapan di kiri, percakapan yang terbuka di kanan.
    fn chat() -> Vec<Line> {
        vec![
            line("Chat", 10., 5., 40.),
            line("Diarsipkan", 10., 30., 60.),
            line("3", 150., 30., 6.),
            line("Tim Gudang", 40., 60., 60.),
            line("10.32", 130., 60., 28.),
            line("Budi: stok aman", 40., 76., 80.),
            line("Tim Toko", 40., 100., 50.),
            line("Kemarin", 118., 101., 40.),
            line("Sari: kasir rusak", 40., 116., 80.),
            line("Hapus akun", 40., 140., 60.),
            line("24/12/26", 114., 140., 44.),
            line("Tim Gudang", 220., 10., 60.),
            line("Barang sudah datang semua", 200., 76., 120.),
            line("10.30", 330., 77., 26.),
            line("Siap", 200., 116., 20.),
            line("10.32", 226., 117., 26.),
        ]
    }

    /// Menu lebar di sebelah kiri tidak bergulir bersama daftarnya. Ukurannya seperti jendela yang dikeluhkan pada 27
    /// Desember 2026: menu 210, daftar 380, dan percakapannya di sisa 1200.
    #[test]
    fn the_list_is_scrolled_where_its_rows_are() {
        let area = Area { x: 0., y: 34., width: 1200., height: 800. };
        let line = |text: &str, x: f64, y: f64, width: f64| Line {
            text: text.into(),
            area: Area { x, y, width, height: 16. },
        };
        let menu = ["Obrolan", "Panggilan", "Arsip"].into_iter().zip([90., 140., 190.]);
        let mut lines: Vec<_> = menu.map(|(name, y)| line(name, 52., y, 90.)).collect();
        for (name, y) in [("Tim Toko", 200.), ("Budi", 272.), ("Citra", 344.), ("Warga RT 05", 416.)] {
            lines.extend([line(name, 284., y, 90.), line("14.05", 540., y, 34.)]);
        }
        lines.extend([
            line("Budi", 660., 50., 40.),
            line("Sampai besok", 640., 500., 90.),
            line("09.02", 1100., 500., 34.),
        ]);
        let (x, y) = Sight::new(area, lines).over_list().unwrap();
        assert!((284. ..574.).contains(&x), "{x}");
        assert!((416. ..432.).contains(&y), "baris yang paling dekat ke tengah jendela: {y}");
        assert!(sight(vec![line("Simpan", 300., 200., 40.)]).over_list().is_none());
    }

    #[test]
    fn talks_are_the_named_rows_of_the_list() {
        let names = |windows: &[(String, Sight)]| {
            talks(windows).into_iter().map(|mark| (mark.text, mark.window)).collect::<Vec<_>>()
        };
        let one = [("WhatsApp".to_owned(), sight(chat()))];
        // Cuplikan yang sebaris dengan pesan di kanan bukan nama. Grup yang namanya menyebut kata terlarang tetap ikut,
        // karena yang memutuskan boleh dibuka atau tidak adalah aturannya di layar.
        let all = |window: Option<String>| {
            ["Tim Gudang", "Tim Toko", "Hapus akun"].map(|name| (name.to_owned(), window.clone()))
        };
        assert_eq!(names(&one), all(None));

        let other =
            ("Pengaturan".to_owned(), sight(vec![line("Jam", 10., 10., 20.), line("10.00", 60., 10., 20.)]));
        let window = Some("WhatsApp".to_owned());
        let both = [one[0].clone(), other];
        assert_eq!(names(&both), all(window));

        // Dua nama yang sama tidak bisa dibedakan, jadi keduanya tidak ikut.
        let mut twins = chat();
        twins.extend([line("Tim Toko", 40., 180., 50.), line("Senin", 130., 180., 28.)]);
        let left = ["Tim Gudang", "Hapus akun"].map(|name| (name.to_owned(), None));
        assert_eq!(names(&[(String::new(), sight(twins))]), left);
        // Tanpa daftar, waktu di isi percakapan tidak dianggap daftar.
        let page = vec![line("Rapat", 20., 40., 40.), line("Mulai 10.00", 20., 60., 60.)];
        assert_eq!(names(&[(String::new(), sight(page))]), []);
    }

    /// Hanya baris yang waktunya ada di kolom daftar itu yang dinilai sebagai percakapan. Tombol, cuplikan pesan, dan isi
    /// di sebelah kanan tetap dinilai seperti tombol.
    #[test]
    fn only_rows_with_a_time_in_the_list_are_talks() {
        let mut lines = chat();
        // Dialog yang digambar aplikasinya sendiri di atas daftar itu, tanpa waktu di sebelahnya.
        lines.extend([line("Hapus chat ini?", 40., 170., 80.), line("Lanjutkan", 60., 190., 50.)]);
        let seen = sight(lines);
        let of = |text: &str, x: f64| {
            seen.is_talk(seen.lines.iter().find(|line| line.text == text && line.area.x == 100. + x).unwrap())
        };
        for (text, x) in [("Tim Gudang", 40.), ("Tim Toko", 40.), ("Hapus akun", 40.)] {
            assert!(of(text, x), "{text}");
        }
        for (text, x) in [
            ("Chat", 10.),
            ("Diarsipkan", 10.),
            ("10.32", 130.),
            ("Budi: stok aman", 40.),
            ("Lanjutkan", 60.),
            ("Hapus chat ini?", 40.),
            ("Tim Gudang", 220.),
            ("Siap", 200.),
        ] {
            assert!(!of(text, x), "{text} di {x}");
        }
        // Satu baris yang kebetulan punya waktu belum menjadi daftar.
        let lone = sight(vec![line("Hapus akun", 40., 60., 60.), line("10.32", 130., 60., 28.)]);
        assert!(!lone.is_talk(&lone.lines[0]));
    }

    #[test]
    fn only_whole_times_and_days_mark_a_talk() {
        for text in ["10.32", "9:05 PM", "24/12/2026", "24.12.26", "Kemarin", "SENIN", "24112126"] {
            assert!(is_moment(text), "{text}");
        }
        for text in [
            "3",
            "10.32 siap",
            "Rp 10.000",
            "besok",
            "",
            ".",
            "12:",
            "10000.2",
            "24192126",
            "99112126",
            "2411212",
        ] {
            assert!(!is_moment(text), "{text}");
        }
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

    /// Lebar daftar WhatsApp bisa digeser orangnya, jadi sepertiga jendela bukan batas yang bisa dipercaya.
    #[test]
    fn the_list_ends_where_its_times_end() {
        for width in [290., 400., 520.] {
            let area = Area { x: 0., y: 34., width: 1_200., height: 800. };
            let at = |text: &str, x: f64, y: f64, width: f64| Line {
                text: text.into(),
                area: Area { x, y: 34. + y, width, height: 14. },
            };
            let row = |name: &str, time: &str, y: f64| {
                [
                    at(name, 140., y, 90.),
                    at(time, width - 14. - 32., y, 32.),
                    at("Budi: siap", 140., y + 18., 70.),
                ]
            };
            let rows =
                [("Tim Gudang", "10.32", 90.), ("Tim Toko", "09.15", 160.), ("Warga RT 05", "Kemarin", 230.)];
            let list = rows.into_iter().flat_map(|(name, time, y)| row(name, time, y));
            let open = [
                at("Tim Toko", width + 40., 30., 60.),
                at("Barang sudah datang", width + 30., 160., 120.),
                at("10.30", width + 160., 161., 26.),
                at("Siap diantar", width + 30., 232., 80.),
                at("10.31", width + 160., 233., 26.),
            ];
            let sight = Sight::new(area, list.chain(open).collect());
            let names: Vec<_> = sight.talks().iter().map(|line| line.text.clone()).collect();
            assert_eq!(names, ["Tim Gudang", "Tim Toko", "Warga RT 05"], "{width}");
            assert!(sight.heading("Tim Toko").is_some(), "{width}: judulnya bukan bagian dari daftarnya");
            assert_eq!(
                sight.under_heading("Tim Toko").unwrap().text(),
                "Barang sudah datang\n10.30\nSiap diantar\n10.31",
                "{width}: waktu di daftarnya bukan isi percakapan"
            );
        }
    }

    /// Nama yang sama di daftar, di judul, dan di dalam pesan adalah tiga hal yang berbeda.
    #[test]
    fn a_conversation_is_told_apart_from_its_row_and_its_messages() {
        let open = |heading: &str| {
            sight(vec![
                line("Keluarga", 20., 60., 60.),
                line("Budi", 20., 100., 30.),
                line(heading, 200., 40., 80.),
                line("Budi", 190., 90., 30.),
                line("Sampai besok", 190., 110., 80.),
            ])
        };
        let family = open("Keluarga");
        assert_eq!(family.listed("Budi").len(), 1);
        assert_eq!(family.listed("Sampai besok").len(), 0);
        assert!(family.heading("Keluarga").is_some());
        assert!(family.heading("Budi").is_none(), "nama pengirim bukan judul percakapannya");
        assert_eq!(family.under_heading("Keluarga").unwrap().text(), "Budi\nSampai besok");
        let long = open("Keluarga Besar Pak Darmo");
        assert!(long.heading("Keluarga Besar P…").is_some());
        assert!(long.heading("Keluarga Besar P...").is_some());
        assert!(long.heading("Keluarga").is_none(), "nama lain dengan awal yang sama");
        assert!(long.heading("Kel…").is_none(), "terlalu pendek untuk dikenali");
    }

    /// Bacaan macOS yang sungguhan untuk nama beremoji: di daftar, lalu di judulnya.
    /// Mengirim ke orang lain lebih buruk daripada tidak mengirim, jadi judul yang diterima saat membaca ditolak di sini.
    #[test]
    fn only_the_exact_heading_may_receive_a_message() {
        let opened = |title: &str| talk(title, &[("Toko Makmur Jaya", 200.)]);
        for title in ["Toko Makmur Jaya", "TOKO MAKMUR JAYA", "Toko Makmur Jaya 🎉"] {
            assert!(opened(title).exact_heading("Toko Makmur Jaya").is_some(), "{title}");
        }
        for title in ["Toko Makmur Jay", "Toko Makmur Jaya 2", "Toko Makmur Jaia", "🎉", ""] {
            assert!(opened(title).exact_heading("Toko Makmur Jaya").is_none(), "{title}");
        }
        assert!(opened("Toko Makmur Jaya").heading("Toko Makmur…").is_some(), "cukup untuk membaca");
        assert!(opened("Toko Makmur Jaya").exact_heading("Toko Makmur…").is_none());
        let twins = talk("Tim A", &[("Tim A", 200.), ("Tim A 🎉", 270.), ("Tim B", 340.)]);
        assert_eq!((twins.namesakes("Tim A"), twins.namesakes("Tim B"), twins.namesakes("Tim C")), (2, 1, 0));
    }

    #[test]
    fn a_name_typed_without_its_emoji_is_still_that_talk() {
        let list = [("Tim Gudang", 60.), ("Koala Biru 🐨", 100.), ("Koala Biru 2", 140.), ("Koala", 180.)];
        let sight = talk("Tim Gudang", &list);
        let called = |name: &str| sight.called(name).iter().map(|line| line.text.clone()).collect::<Vec<_>>();
        assert_eq!(called("koala biru"), ["Koala Biru 🐨"]);
        assert_eq!(called("koala biru 2"), ["Koala Biru 2"]);
        assert_eq!(called("koala"), ["Koala"]);
        for other in ["koala bir", "koala biru 3", "biru", "🐨"] {
            assert!(called(other).is_empty(), "{other}");
        }
        // Yang sama persis didahulukan, dan yang sama-sama cocok tidak dipilihkan.
        let twins =
            talk("Tim Gudang", &[("Tim A 🎉", 60.), ("Tim A 🚚", 100.), ("Tim B", 140.), ("Tim B 🎉", 180.)]);
        assert_eq!((twins.called("tim a").len(), twins.called("tim b").len()), (2, 1));
        assert_eq!(twins.called("tim b")[0].text, "Tim B");
    }

    #[test]
    fn a_name_with_emoji_is_recognised_when_its_heading_reads_differently() {
        for (name, title) in [
            ("JUAL BELI MOTOR 8%", "JUAL BELI MOTOR 36"),
            ("Alumni SMA 3 Angkatan 98", "Alumni SMA 3 % Angkatan 98"),
            ("• Promo Harian ()", "Promo Harian 1"),
            ("Futsal e", "Futsal"),
            ("JUAL BELI MOTOR 8% SURA…", "JUAL BELI MOTOR 36 SURABAYA TIMUR"),
        ] {
            let list = [("Tim Gudang", 60.), (name, 100.), ("Budi: stok aman", 116.)];
            let (before, after) = (talk("Tim Gudang", &list), talk(title, &list));
            assert_eq!(after.heading(name).map(|line| &line.text), None, "{name}");
            assert_eq!(
                after.opened(name, &before, &[]).map(|line| line.text.as_str()),
                Some(title),
                "{name}"
            );
            // Barisnya sendiri bisa ikut terbaca lain begitu terpilih.
            let chosen = talk(title, &[("Tim Gudang", 60.), (title, 100.)]);
            assert!(chosen.opened(name, &before, &[]).is_some(), "{name}");
            assert!(before.opened(name, &before, &[]).is_none(), "{name}: kliknya tidak membuka apa pun");
        }
    }

    #[test]
    fn a_heading_that_may_belong_to_another_talk_proves_nothing() {
        let list = [("Warga RT 05", 60.), ("Warga RT 06", 100.)];
        let before = talk("Tim Gudang", &list);
        assert!(talk("Warga RT 05", &list).opened("Warga RT 05", &before, &[]).is_some());
        assert!(
            talk("Warga RT 06", &list).opened("Warga RT 05", &before, &[]).is_none(),
            "yang lain terbuka"
        );
        assert!(talk("Warga RT 08", &list).opened("Warga RT 05", &before, &[]).is_none(), "sama dekatnya");
        // Pesan baru menaikkan percakapan lain ke tempat yang diklik.
        let alone = [("Warga RT 05", 60.)];
        let moved = talk("Warga RT 06", &[("Warga RT 06", 60.), ("Warga RT 05", 100.)]);
        assert!(moved.opened("Warga RT 05", &talk("Tim Gudang", &alone), &[]).is_none());
        // Barisnya sendiri tidak lagi terbaca seperti semula, jadi hanya daftar sebelumnya yang masih bisa dipercaya.
        let lost = talk("Warga RT 06", &[("Warga RT 06", 100.)]);
        assert!(lost.opened("Warga RT 05", &before, &[]).is_none());
        // Kliknya tertelan, dan yang masih tampil adalah percakapan sebelumnya yang sudah tergulung dari daftarnya.
        let still = talk("Warga RT 06", &alone);
        assert!(still.opened("Warga RT 05", &still, &["Warga RT 06".into()]).is_none());
        assert!(talk("HR 1", &[("HR 8", 60.)]).opened("HR 8", &before, &[]).is_none(), "terlalu pendek");
        assert!(talk("Tim Gudang", &[("Tim Toko", 60.)]).opened("Tim Toko", &before, &[]).is_none());
    }

    /// Daftar dengan nama-nama itu, dan percakapan yang terbuka di sebelahnya.
    fn talk(title: &str, list: &[(&str, f64)]) -> Sight {
        let rows = list.iter().map(|(name, y)| line(name, 40., *y, 80.));
        sight(rows.chain([line(title, 220., 10., 60.), line("Siap", 200., 116., 20.)]).collect())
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
