//! Mengambil tulisan dari dokumen yang dipilih orangnya. Isinya data: makro, rumus, tautan, dan objek di dalamnya tidak
//! pernah dijalankan atau dibuka, dan bagian yang tidak dibaca disebutkan.

mod archive;
mod docx;
mod table;
mod xlsx;

pub use docx::docx;
pub use table::{Table, csv, tables};
pub use xlsx::xlsx;

/// Isi satu bagian dokumen sesudah dibuka, dan jumlah semuanya. Berkas kecil bisa mengembang ribuan kali.
const PART_BYTES: usize = 32 * 1024 * 1024;
const WHOLE_BYTES: usize = 64 * 1024 * 1024;
/// Sel yang berisi, di semua lembar.
const CELLS: usize = 200_000;
/// Susunan di dalam susunan. Dokumen biasa tidak sampai sepersepuluhnya.
const DEPTH: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extract {
    pub text: String,
    pub left_out: Vec<LeftOut>,
}

/// Yang ada di dokumennya tetapi tidak ikut terbaca.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    Pictures(usize),
    /// Catatan kaki dan catatan akhir.
    Notes(usize),
    HiddenSheets(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Broken {
    #[error("the document is damaged")]
    Damaged,
    #[error("the document is locked with a password")]
    Locked,
    #[error("the document is too large")]
    TooLarge,
    #[error("the document has no text")]
    Empty,
}

/// Yang berjumlah nol tidak disebut.
fn left_out(parts: &[LeftOut]) -> Vec<LeftOut> {
    let is_any = |part: &LeftOut| match *part {
        LeftOut::Pictures(count) | LeftOut::Notes(count) | LeftOut::HiddenSheets(count) => count > 0,
    };
    parts.iter().copied().filter(is_any).collect()
}

/// Tulisan di dalam satu elemen.
fn written(node: roxmltree::Node<'_, '_>) -> String {
    node.children().filter_map(|part| part.text().filter(|_| part.is_text())).collect()
}
