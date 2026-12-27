//! Boleh tidaknya sebuah tombol ditekan, dinilai dari namanya, tempatnya, dan tulisan di sekitarnya. Pembayaran,
//! transfer, penghapusan, login, dan perubahan pengamanan dikerjakan orang sendiri. Lihat `docs/01-prd.md`.

use cosmus_domain::latin_look;

use crate::gates::Denied;

/// Tombol yang artinya jelas tidak mengirim apa pun ke luar. Selain ini dianggap mengirim.
const LOCAL: &[&str] =
    &["batal", "cancel", "tutup", "close", "kembali", "back", "berikutnya", "next", "simpan", "save"];

/// Hanya meninggalkan sebuah dialog, apa pun isinya.
const WAY_OUT: &[&str] = &["batal", "cancel", "tutup", "close"];

const PROHIBITED: &[&str] = &[
    "bayar",
    "membayar",
    "pembayaran",
    "beli",
    "belanja",
    "checkout",
    "pay",
    "payment",
    "purchase",
    "buy",
    "order",
    "pesan sekarang",
    "subscribe",
    "langganan",
    "transfer",
    "hapus",
    "menghapus",
    "delete",
    "erase",
    "remove",
    "uninstall",
    "discard",
    "jangan simpan",
    "don't save",
    "format",
    "reset",
    "kosongkan",
    "empty trash",
    "destroy",
    "buang",
    "masuk",
    "sign in",
    "log in",
    "login",
    "izinkan",
    "allow",
    "authorize",
    "password",
    "kata sandi",
];

/// Yang ditarik ke sini dibuang.
const BINS: &[&str] = &["sampah", "trash", "recycle bin", "spam", "junk"];

/// Nama dokumen dan daftar yang memuat kata di atas tanpa melakukannya. Harus cocok dengan seluruh namanya.
const RECORDS: &[&str] = &[
    "sales order",
    "purchase order",
    "work order",
    "delivery order",
    "service order",
    "barang masuk",
    "stok masuk",
    "surat masuk",
    "kotak masuk",
    "pesan masuk",
    "email masuk",
    "faktur masuk",
    "dokumen masuk",
    "kas masuk",
    "format tanggal",
    "format angka",
    "format teks",
    "format sel",
    "format paragraf",
    "format cells",
    "format text",
    "reset filter",
    "reset pencarian",
    "reset zoom",
];

/// Membuka atau menulis dokumennya. "Buat transfer" tidak ikut, karena itu sudah memulai transfernya.
const OPENS: &[&str] =
    &["buka", "lihat", "buat", "tambah", "cari", "pilih", "open", "view", "new", "create", "add", "search"];

/// Yang hanya menampilkan catatan, sehingga kata seperti "transfer" sesudah atau sebelumnya adalah kata benda.
const LISTS: &[&str] =
    &["daftar", "riwayat", "laporan", "status", "detail", "rincian", "list", "history", "report", "details"];
const LISTED: &[&str] = &["transfer", "pembayaran", "payment", "order", "belanja", "purchase", "langganan"];

/// Nama yang tidak menyebutkan apa pun yang akan dilakukannya.
const GENERAL: &[&str] = &[
    "ok",
    "oke",
    "okay",
    "ya",
    "yes",
    "lanjut",
    "lanjutkan",
    "continue",
    "proceed",
    "konfirmasi",
    "confirm",
    "setuju",
    "setujui",
    "agree",
    "accept",
    "terima",
    "submit",
    "ajukan",
    "proses",
    "process",
    "selesai",
    "selesaikan",
    "done",
    "finish",
    "terapkan",
    "apply",
    "jalankan",
    "run",
    "mulai",
    "start",
];
const SENDS: &[&str] = &["kirim", "send"];

/// Yang sampai ke orang lain. Pintasan untuk menyimpan atau membuat dokumen tidak pernah dipakai bila aplikasinya
/// memasangkannya ke salah satu dari ini.
const REACHES: &[&str] = &[
    "kirim",
    "kirimkan",
    "mengirim",
    "send",
    "balas",
    "reply",
    "teruskan",
    "forward",
    "bagikan",
    "share",
    "terbitkan",
    "publikasikan",
    "publish",
    "posting",
    "post",
    "tweet",
    "siarkan",
    "broadcast",
];

/// Menu yang menjalankan program, makro, atau skrip lain.
const RUNNERS: &[&str] = &[
    "layanan",
    "services",
    "makro",
    "macro",
    "macros",
    "skrip",
    "script",
    "scripts",
    "applescript",
    "automator",
    "visual basic",
    "terminal",
    "shell",
];
/// Ada di bilah menu hampir semua editor, dan di sana berarti tampilan tulisannya.
const BAR_TITLES: &[&str] = &["format"];

/// Tombol yang akibatnya sampai ke orang lain, menyimpan sesuatu, atau tidak bisa ditarik. Model tidak menekannya
/// tanpa orangnya. "Simpan" selalu ikut, karena dari namanya tidak terlihat siapa yang akan melihat perubahannya.
const ASKED: &[&str] = &[
    "kirim",
    "kirimkan",
    "mengirim",
    "send",
    "balas",
    "reply",
    "teruskan",
    "forward",
    "bagikan",
    "share",
    "terbitkan",
    "publikasikan",
    "publish",
    "posting",
    "post",
    "tweet",
    "siarkan",
    "broadcast",
    "unggah",
    "upload",
    "simpan",
    "save",
    "perbarui",
    "update",
    "ajukan",
    "submit",
    "setujui",
    "approve",
    "tolak",
    "reject",
    "decline",
    "terima",
    "accept",
    "konfirmasi",
    "confirm",
    "undang",
    "invite",
    "gabung",
    "join",
    "keluar",
    "leave",
    "logout",
    "log out",
    "sign out",
    "telepon",
    "panggil",
    "hubungi",
    "call",
    "blokir",
    "block",
    "arsipkan",
    "archive",
    "jadwalkan",
    "schedule",
    "impor",
    "import",
    "ekspor",
    "export",
    "cetak",
    "print",
    "sinkronkan",
    "sync",
    "pasang",
    "install",
    "aktifkan",
    "nonaktifkan",
    "enable",
    "disable",
    "ganti",
    "replace",
    "pindahkan",
    "move",
];

/// Kolom yang isinya tidak pernah ditulis model, juga bila aplikasinya tidak menandainya sebagai kolom rahasia.
const SECRET_FIELDS: &[&str] = &[
    "password",
    "passcode",
    "passphrase",
    "kata sandi",
    "sandi",
    "pin",
    "otp",
    "kode verifikasi",
    "verification code",
    "security code",
    "kode keamanan",
    "cvv",
    "cvc",
    "nomor kartu",
    "card number",
    "secret",
    "token",
    "api key",
    "kunci api",
];

/// Kata di sebuah pertanyaan yang jawabannya hanya boleh dari orang. Kata seperti "masuk" dan "order" terlalu umum di
/// kalimat, jadi tidak ikut.
const HARM: &[&str] = &[
    "hapus",
    "menghapus",
    "dihapus",
    "terhapus",
    "penghapusan",
    "delete",
    "deletes",
    "deleted",
    "deleting",
    "erase",
    "erased",
    "remove",
    "removed",
    "uninstall",
    "kosongkan",
    "mengosongkan",
    "dikosongkan",
    "buang",
    "dibuang",
    "destroy",
    "discard",
    "discarded",
    "permanen",
    "permanently",
    "cannot be undone",
    "can't be undone",
    "cannot undo",
    "can't undo",
    "tidak bisa dibatalkan",
    "tidak dapat dibatalkan",
    "tidak bisa dikembalikan",
    "tidak dapat dikembalikan",
    "tidak bisa diurungkan",
    "tidak dapat diurungkan",
    "bayar",
    "membayar",
    "dibayar",
    "pembayaran",
    "pay",
    "payment",
    "purchase",
    "buy",
    "beli",
    "membeli",
    "pembelian",
    "checkout",
    "berlangganan",
    "subscribe",
    "transfer",
    "mentransfer",
    "ditransfer",
    "password",
    "kata sandi",
    "sign in",
    "log in",
    "login",
    "izinkan",
    "mengizinkan",
    "allow",
    "authorize",
    "reset",
    "format",
];

/// Nama kolom di formulir uang. Harus menjadi seluruh tulisannya, supaya pesan yang menyebutnya tidak ikut.
const MONEY_FORM: &[&str] = &[
    "nominal",
    "amount",
    "jumlah transfer",
    "nominal transfer",
    "transfer",
    "transfer ke",
    "rekening tujuan",
    "rekening penerima",
    "nomor rekening",
    "no rekening",
    "account number",
    "saldo",
    "total bayar",
    "total pembayaran",
];

/// Tempat sebuah tombol menurut aplikasinya sendiri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    Window,
    /// Dialog, lembar, atau popover. Tombolnya menjawab sebuah pertanyaan.
    Dialog,
    /// Aplikasinya tidak menyebutkan. Bisa jadi dialog yang digambarnya sendiri.
    Unsure,
}

/// Yang ada di sekitar sebuah tombol. Hanya dinilai, tidak pernah disimpan.
#[derive(Clone, PartialEq, Eq)]
pub struct Around {
    pub frame: Frame,
    pub texts: Vec<String>,
}

/// Tulisannya milik aplikasi lain, jadi tidak ikut tercetak.
impl std::fmt::Debug for Around {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Around")
            .field("frame", &self.frame)
            .field("texts", &self.texts.len())
            .finish()
    }
}

/// Menolak tombol yang dampaknya terlarang atau tidak bisa ditentukan. `around` kosong bila sekitarnya tidak terbaca.
pub fn judge_press(label: Option<&str>, around: Option<&Around>) -> Result<(), Denied> {
    let name = plain(label.unwrap_or_default());
    if is_prohibited(label.unwrap_or_default()) {
        return Err(Denied::Prohibited);
    }
    if is_one_of(&name, WAY_OUT) {
        return Ok(());
    }
    let around = around.filter(|_| !name.is_empty()).ok_or(Denied::ImpactUnknown)?;
    let texts: Vec<_> = around.texts.iter().map(|text| plain(text)).filter(|text| !text.is_empty()).collect();
    let is_general = is_one_of(&name, GENERAL);
    let is_answer = around.frame != Frame::Window;
    if (is_answer || is_general) && texts.iter().any(|text| has_any(text, HARM)) {
        return Err(Denied::ProhibitedHere);
    }
    if (is_general || is_one_of(&name, SENDS)) && texts.iter().any(|text| is_one_of(text, MONEY_FORM)) {
        return Err(Denied::ProhibitedHere);
    }
    let needs_words = is_general || around.frame == Frame::Dialog;
    if needs_words && texts.is_empty() { Err(Denied::ImpactUnknown) } else { Ok(()) }
}

/// Enter di sebuah kolom menekan tombol utama jendelanya. Tanpa tombol utama, akibatnya hanya bisa dinilai dari
/// sekitarnya, jadi ia diperlakukan seperti tombol yang namanya tidak menyebutkan apa pun.
pub fn judge_enter(enters: Option<&str>, around: Option<&Around>) -> Result<(), Denied> {
    judge_press(Some(enters.unwrap_or(GENERAL[0])), around)
}

/// Setiap nama di jalurnya ikut dinilai, karena "Hapus › Semua" berbahaya walaupun "Semua" tidak.
pub fn is_prohibited_menu(path: &[String]) -> bool {
    path.iter().enumerate().any(|(level, name)| {
        let is_bar_title = level == 0 && is_one_of(&plain(name), BAR_TITLES);
        has_any(&plain(name), RUNNERS) || (!is_bar_title && is_prohibited(name))
    })
}

pub fn reaches_others(label: &str) -> bool {
    has_any(&plain(label), REACHES)
}

/// Tombol yang lolos [`judge_press`] tetapi tetap ditanyakan ke orangnya bila model yang memilihnya. Jawaban atas sebuah
/// dialog selalu ditanyakan, kecuali yang hanya menutupnya.
pub(crate) fn asks_first(label: Option<&str>, around: Option<&Around>) -> bool {
    let name = plain(label.unwrap_or_default());
    if is_one_of(&name, WAY_OUT) {
        return false;
    }
    let is_in_window = around.is_some_and(|around| around.frame != Frame::Dialog);
    name.is_empty() || !is_in_window || is_one_of(&name, GENERAL) || has_any(&name, ASKED)
}

pub(crate) fn holds_a_secret(label: &str) -> bool {
    has_any(&plain(label), SECRET_FIELDS)
}

/// Membuka satu percakapan untuk dibaca, dari baris yang terbukti bagian dari daftarnya. Nama grup dan cuplikan pesannya
/// boleh menyebut "bayar" atau "hapus", karena di sana kata itu bukan nama tombol. `button` adalah nama tombol terlarang
/// di titik itu menurut aplikasinya. Yang menyerupai tombol atau berada di dialog tetap dinilai [`judge_press`].
pub fn judge_row(name: &str, button: Option<&str>, around: &Around) -> Result<(), Denied> {
    let row = plain(name);
    let is_button_word = [PROHIBITED, GENERAL, SENDS].into_iter().any(|list| is_one_of(&row, list));
    if around.frame == Frame::Dialog || is_button_word {
        return if button.is_some() {
            Err(Denied::Prohibited)
        } else {
            judge_press(Some(name), Some(around))
        };
    }
    if row.is_empty() || button.is_some_and(|button| !is_about_row(button, &row)) {
        return Err(Denied::Prohibited);
    }
    Ok(())
}

/// Aplikasi bisa menamai seluruh barisnya, mulai dari nama percakapannya sampai isi pesannya. Kata terlarang sebelum nama
/// itu berarti tombolnya melakukan sesuatu pada percakapannya, misalnya "Hapus Tim Gudang".
fn is_about_row(button: &str, row: &str) -> bool {
    let button = plain(button);
    let first = row.split(' ').next().unwrap_or_default();
    let mut before = button.split(' ').take_while(|word| *word != first).collect::<Vec<_>>();
    let has_name = before.len() < button.split(' ').count();
    before.retain(|word| !word.is_empty());
    has_name && !has_any(&before.join(" "), PROHIBITED)
}

/// Artinya baru diketahui dari tulisan di seluruh jendelanya.
pub fn needs_window(label: &str) -> bool {
    let name = plain(label);
    is_one_of(&name, GENERAL) || is_one_of(&name, SENDS)
}

pub fn stays_local(label: &str) -> bool {
    LOCAL.contains(&words(label).as_str())
}

/// Tombol dengan nama seperti ini tidak pernah ditekan, apa pun persetujuannya.
pub fn is_prohibited(label: &str) -> bool {
    has_any(&plain(label), PROHIBITED) && !is_record(label)
}

/// Tempat yang tidak boleh menjadi akhir sebuah tarikan: yang terlarang ditekan, dan tempat sampah.
pub fn is_no_place(label: &str) -> bool {
    is_prohibited(label) || has_any(&plain(label), BINS) || is_one_of(&plain(label), &["bin"])
}

fn is_record(label: &str) -> bool {
    let words = words(label);
    // Jumlah di belakangnya, seperti "Barang Masuk (12)".
    let name = plain(words.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' '));
    let without = |name: &str, words: &[&str]| {
        let first = name.split_once(' ').filter(|(first, _)| is_one_of(first, words)).map(|(_, rest)| rest);
        let last = || name.rsplit_once(' ').filter(|(_, last)| is_one_of(last, words)).map(|(rest, _)| rest);
        first.or_else(last).map(ToOwned::to_owned)
    };
    let listed = without(&name, LISTS);
    let opened = || name.split_once(' ').filter(|(first, _)| is_one_of(first, OPENS)).map(|(_, rest)| rest);
    listed.as_ref().is_some_and(|name| is_one_of(name, LISTED) || is_one_of(name, RECORDS))
        || is_one_of(opened().unwrap_or(&name), RECORDS)
}

fn is_one_of(name: &str, list: &[&str]) -> bool {
    list.iter().any(|known| plain(known) == name)
}

fn has_any(text: &str, list: &[&str]) -> bool {
    let text = format!(" {text} ");
    list.iter().any(|word| text.contains(&format!(" {} ", plain(word))))
}

/// Dua tulisan yang bagi orang sama. Pembaca layar kadang tertukar antara huruf yang mirip.
pub fn looks_same(one: &str, other: &str) -> bool {
    plain(one) == plain(other)
}

/// Kata-kata sebuah label setelah huruf yang mirip disamakan dan karakter tak terlihat dibuang.
pub fn plain(label: &str) -> String {
    words(label).chars().filter_map(latin_look).collect()
}

/// Huruf kecil dipisah satu spasi, tanpa tanda baca seperti "…" di akhir label, dan tanpa kursor ketikan yang terbaca
/// sebagai "|". Simbol lain dipertahankan supaya
/// "Save & Send" tidak menyerupai label yang dikenal.
pub fn words(label: &str) -> String {
    let split = |c: char| {
        c.is_whitespace() || matches!(c, '.' | '…' | ':' | '!' | '?' | ',' | '(' | ')' | '-' | '/' | '|')
    };
    label.to_lowercase().split(split).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}
