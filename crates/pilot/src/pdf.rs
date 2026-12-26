//! PDF bukti persetujuan. Ditulis langsung memakai huruf bawaan setiap pembaca PDF, tanpa pustaka tambahan, dan
//! hasilnya selalu sama untuk rekaman yang sama.

use crate::{Consent, Decision, Part, date, moment};

const PAGE: (f32, f32) = (595., 842.);
const MARGIN: f32 = 56.;
const FOOTER: f32 = 34.;
const REGULAR: &str = "F1";
const BOLD: &str = "F2";
const LABEL: f32 = 132.;

/// Lebar Helvetica dalam seperseribu ukuran huruf, untuk kode 32 sampai 126.
const ASCII: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556,
    556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278,
    500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469,
    556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
    278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
/// Untuk kode 160 sampai 255.
const LATIN: [u16; 96] = [
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 333, 400, 584, 333, 333, 333,
    556, 537, 278, 333, 333, 365, 556, 834, 834, 834, 611, 667, 667, 667, 667, 667, 667, 1000, 722, 667, 667,
    667, 667, 278, 278, 278, 278, 722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667,
    611, 556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278, 556, 556, 556, 556,
    556, 556, 556, 584, 611, 556, 556, 556, 556, 500, 556, 500,
];
/// Tanda baca di WinAnsi yang tidak ada di Latin-1, bersama lebarnya.
const EXTRA: [(char, u8, u16); 9] = [
    ('€', 0x80, 556),
    ('…', 0x85, 1000),
    ('‘', 0x91, 222),
    ('’', 0x92, 222),
    ('“', 0x93, 333),
    ('”', 0x94, 333),
    ('•', 0x95, 350),
    ('–', 0x96, 556),
    ('—', 0x97, 1000),
];

/// Kode WinAnsi sebuah huruf. `None` bila huruf bawaan PDF tidak punya bentuknya.
pub(crate) fn code_of(c: char) -> Option<u8> {
    match u32::from(c) {
        code @ (0x20..=0x7E | 0xA0..=0xFF) => u8::try_from(code).ok(),
        _ => EXTRA.iter().find(|(known, ..)| *known == c).map(|(_, code, _)| *code),
    }
}

fn width_of(c: char) -> f32 {
    let width = match u32::from(c) {
        code @ 0x20..=0x7E => ASCII[code as usize - 0x20],
        code @ 0xA0..=0xFF => LATIN[code as usize - 0xA0],
        _ => EXTRA.iter().find(|(known, ..)| *known == c).map_or(556, |(.., width)| *width),
    };
    f32::from(width) / 1000.
}

/// Helvetica-Bold paling banyak sebelas persen lebih lebar.
fn measure(text: &str, size: f32, font: &str) -> f32 {
    let wide = if font == BOLD { 1.11 } else { 1. };
    text.chars().map(width_of).sum::<f32>() * size * wide
}

/// Memecah teks menjadi baris. Kata yang lebih lebar dari barisnya, misalnya sidik jari, dipotong per huruf.
fn wrap(text: &str, size: f32, font: &str, width: f32) -> Vec<String> {
    let (mut lines, mut line) = (Vec::new(), String::new());
    for word in text.split_whitespace() {
        let joined = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if measure(&joined, size, font) <= width {
            line = joined;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        for c in word.chars() {
            line.push(c);
            if measure(&line, size, font) > width {
                line.pop();
                lines.push(std::mem::replace(&mut line, c.to_string()));
            }
        }
    }
    lines.push(line);
    lines
}

/// Teks sebagai string PDF. Yang tidak punya bentuk sudah ditolak sebelum sampai ke sini.
fn literal(text: &str) -> Vec<u8> {
    let mut out = vec![b'('];
    for code in text.chars().map(|c| code_of(c).unwrap_or(b'?')) {
        if matches!(code, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(code);
    }
    out.push(b')');
    out
}

struct Writer {
    pages: Vec<Vec<u8>>,
    y: f32,
}

impl Writer {
    fn new() -> Self {
        Self { pages: vec![Vec::new()], y: PAGE.1 - MARGIN }
    }

    /// Menyediakan tempat setinggi `height`, di halaman baru bila perlu.
    fn room(&mut self, height: f32) {
        if self.y - height < MARGIN {
            self.pages.push(Vec::new());
            self.y = PAGE.1 - MARGIN;
        }
    }

    fn put(&mut self, x: f32, font: &str, size: f32, text: &str) {
        let page = self.pages.last_mut().expect("selalu ada satu halaman");
        page.extend_from_slice(format!("BT /{font} {size:.1} Tf {x:.1} {:.1} Td ", self.y).as_bytes());
        page.extend_from_slice(&literal(text));
        page.extend_from_slice(b" Tj ET\n");
    }

    fn block(&mut self, indent: f32, font: &str, size: f32, text: &str) {
        for line in wrap(text, size, font, PAGE.0 - 2. * MARGIN - indent) {
            self.room(size * 1.45);
            self.y -= size * 1.45;
            self.put(MARGIN + indent, font, size, &line);
        }
    }

    fn gap(&mut self, height: f32) {
        self.y -= height;
    }

    fn heading(&mut self, size: f32, text: &str) {
        self.gap(size * 0.9);
        // Judul tidak ditinggal sendirian di dasar halaman.
        self.room(size * 1.45 + 32.);
        self.block(0., BOLD, size, text);
        self.gap(3.);
    }

    fn fact(&mut self, label: &str, value: &str) {
        let lines = wrap(value, 10., REGULAR, PAGE.0 - 2. * MARGIN - LABEL);
        for (index, line) in lines.iter().enumerate() {
            self.room(16.);
            self.y -= 16.;
            if index == 0 {
                self.put(MARGIN, BOLD, 10., label);
            }
            self.put(MARGIN + LABEL, REGULAR, 10., line);
        }
    }

    fn rule(&mut self) {
        self.gap(10.);
        let page = self.pages.last_mut().expect("selalu ada satu halaman");
        let line =
            format!("0.75 G 0.6 w {MARGIN:.1} {:.1} m {:.1} {:.1} l S\n", self.y, PAGE.0 - MARGIN, self.y);
        page.extend_from_slice(line.as_bytes());
    }
}

/// Bukti yang bisa dibuka pembaca PDF mana pun. Isinya hanya yang perlu dicocokkan pemilik produk.
pub fn render(consent: &Consent) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.block(0., BOLD, 18., "Bukti persetujuan uji coba COSMUS");
    writer.gap(4.);
    writer.block(
        0.,
        REGULAR,
        10.,
        "Dibuat di perangkat peserta. Cocokkan ID bukti sebelum menerbitkan lisensi.",
    );
    writer.rule();
    writer.gap(4.);
    let participant = &consent.participant;
    let decided = moment(consent.decided_at_ms);
    let decision = match consent.decision {
        Decision::Accepted => {
            "Menyetujui Syarat dan Ketentuan Uji Coba, dan sudah menerima Pemberitahuan Privasi"
        }
        Decision::Declined => "Menolak Syarat dan Ketentuan Uji Coba",
    };
    let version =
        |document: &crate::Document| format!("Versi {}, berlaku {}", document.version, document.effective);
    writer.fact("ID bukti", &consent.id);
    writer.fact("ID peserta", &participant.id);
    writer.fact("Nama", &participant.name);
    if let Some(organization) = &participant.organization {
        writer.fact("Organisasi", &organization.name);
        writer.fact("Kapasitas", &organization.capacity);
    }
    writer.fact("Waktu keputusan", &decided);
    writer.fact("Keputusan", decision);
    writer.fact("Syarat", &version(&consent.terms));
    writer.fact("Privasi", &version(&consent.privacy));
    writer.fact("Versi aplikasi", &consent.app_version);
    writer.fact("Sidik jari syarat", &consent.terms.digest());
    writer.fact("Sidik jari privasi", &consent.privacy.digest());
    writer.fact("Sidik jari rekaman", &consent.digest());
    writer.gap(8.);
    writer.block(
        0.,
        REGULAR,
        9.5,
        "Persetujuan ini hanya untuk Syarat dan Ketentuan Uji Coba. Izin perangkat, pemrosesan data opsional, dan \
         tindakan agen diminta terpisah saat dibutuhkan, dan tidak dianggap disetujui oleh dokumen ini.",
    );
    writer.rule();
    for part in consent.terms.parts() {
        match part {
            Part::Title(text) => writer.heading(14., text),
            Part::Heading(text) => writer.heading(11.5, text),
            Part::Paragraph(text) => {
                writer.block(0., REGULAR, 10., &text);
                writer.gap(5.);
            }
            Part::Item(text) => {
                writer.room(14.5);
                let (page, y) = (writer.pages.len(), writer.y);
                writer.block(14., REGULAR, 10., &text);
                // Butirnya sejajar dengan baris pertama.
                if writer.pages.len() == page {
                    let end = std::mem::replace(&mut writer.y, y - 14.5);
                    writer.put(MARGIN + 3., REGULAR, 10., "-");
                    writer.y = end;
                }
                writer.gap(2.);
            }
        }
    }
    assemble(writer.pages, consent)
}

fn assemble(pages: Vec<Vec<u8>>, consent: &Consent) -> Vec<u8> {
    let count = pages.len();
    let first = 6;
    let kids: String = (0..count).map(|index| format!("{} 0 R ", first + index * 2)).collect();
    let font = |name: &str| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>").into_bytes()
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Lang (id-ID) /ViewerPreferences << /DisplayDocTitle true >> >>"
            .to_vec(),
        format!("<< /Type /Pages /Kids [ {kids}] /Count {count} >>").into_bytes(),
        font("Helvetica"),
        font("Helvetica-Bold"),
        info(consent),
    ];
    for (index, mut content) in pages.into_iter().enumerate() {
        let footer =
            format!("{} · {} · halaman {} dari {count}", consent.id, date(consent.decided_at_ms), index + 1);
        content.extend_from_slice(format!("BT /{REGULAR} 8 Tf {MARGIN:.1} {FOOTER:.1} Td ").as_bytes());
        content.extend_from_slice(&literal(&footer));
        content.extend_from_slice(b" Tj ET\n");
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {} 0 R /Resources << /Font << /{REGULAR} \
             3 0 R /{BOLD} 4 0 R >> >> >>",
            PAGE.0,
            PAGE.1,
            first + index * 2 + 1
        );
        let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
        stream.append(&mut content);
        stream.extend_from_slice(b"endstream");
        objects.push(page.into_bytes());
        objects.push(stream);
    }

    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let table = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{table}\n%%EOF\n",
        objects.len() + 1
    );
    out.extend_from_slice(trailer.as_bytes());
    out
}

const EVIDENCE: &str = "/CosmusBukti";
const PARTICIPANT: &str = "/CosmusPeserta";
const RECORD: &str = "/CosmusRekaman";

fn info(consent: &Consent) -> Vec<u8> {
    let mut out = b"<< /Producer (COSMUS) /Title ".to_vec();
    out.extend_from_slice(&literal(&format!("Bukti persetujuan {}", consent.id)));
    for (key, value) in
        [(EVIDENCE, &consent.id), (PARTICIPANT, &consent.participant.id), (RECORD, &consent.digest())]
    {
        out.extend_from_slice(format!(" {key} ").as_bytes());
        out.extend_from_slice(&literal(value));
    }
    out.extend_from_slice(b" >>");
    out
}

/// ID yang tertanam di sebuah bukti, untuk dicocokkan penerbit lisensi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marks {
    pub evidence_id: String,
    pub participant_id: String,
    pub record_sha256: String,
}

/// `None` bila berkasnya bukan bukti yang dibuat COSMUS. Ini bukan pemeriksaan keaslian: yang mengikat lisensi
/// adalah sidik jari seluruh berkasnya.
pub fn marks_of(pdf: &[u8]) -> Option<Marks> {
    if !pdf.starts_with(b"%PDF-") {
        return None;
    }
    let field = |key: &str| {
        let needle = format!("{key} (");
        let start = pdf.windows(needle.len()).position(|part| part == needle.as_bytes())? + needle.len();
        let length = pdf.get(start..)?.iter().take(80).position(|byte| *byte == b')')?;
        let text = str::from_utf8(pdf.get(start..start + length)?).ok()?;
        let is_id = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        is_id.then(|| text.to_owned())
    };
    Some(Marks {
        evidence_id: field(EVIDENCE)?,
        participant_id: field(PARTICIPANT)?,
        record_sha256: field(RECORD)?,
    })
}
