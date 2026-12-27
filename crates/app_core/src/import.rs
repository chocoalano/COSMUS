//! Berkas yang dipilih pengguna sebagai sumber. Isinya data: tidak pernah dijalankan atau dipakai sebagai instruksi, dan
//! dibaca seluruhnya di perangkat ini.

use std::{fs::File, io::Read, path::Path};

use cosmus_documents::{Broken, LeftOut, docx, xlsx};
use cosmus_domain::{
    legible,
    work::{DOCUMENT_BYTES, IMPORT_BYTES},
};
use cosmus_platform_bridge::{PdfError, read_pdf};

pub(crate) struct Text {
    pub title: String,
    pub kind: &'static str,
    pub text: String,
    pub notes: ImportNotes,
}

/// Yang perlu diketahui orangnya tentang hasil bacaannya.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImportNotes {
    pub pages: Option<Pages>,
    pub left_out: Vec<LeftOut>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pages {
    pub count: usize,
    /// Dibaca dari gambarnya, jadi bisa salah baca.
    pub recognised: usize,
    pub blank: usize,
}

/// Sumber yang baru tersimpan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub id: String,
    pub notes: ImportNotes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("jenis berkas ini tidak bisa diimpor")]
    Kind,
    #[error("berkasnya tidak ada atau tidak bisa dibaca")]
    Unreadable,
    #[error("berkasnya terlalu besar")]
    TooLarge,
    #[error("tulisan di dalamnya terlalu panjang")]
    TooLong,
    #[error("berkas ini bukan teks UTF-8")]
    NotText,
    #[error("dokumennya rusak atau isinya bukan jenis itu")]
    Damaged,
    #[error("dokumennya dikunci kata sandi")]
    Locked,
    #[error("pembuat dokumennya melarang isinya disalin")]
    Barred,
    #[error("halamannya terlalu banyak")]
    TooManyPages,
    #[error("halaman pindaiannya terlalu banyak")]
    TooManyScans,
    #[error("pengenal tulisan belum siap")]
    ReaderNotReady,
    #[error("tidak ada tulisan di dalamnya")]
    Empty,
    #[error("jenis ini belum bisa dibaca di perangkat ini")]
    Unsupported,
}

impl From<Broken> for ImportError {
    fn from(broken: Broken) -> Self {
        match broken {
            Broken::Damaged => Self::Damaged,
            Broken::Locked => Self::Locked,
            Broken::TooLarge => Self::TooLong,
            Broken::Empty => Self::Empty,
        }
    }
}

impl From<PdfError> for ImportError {
    fn from(error: PdfError) -> Self {
        match error {
            PdfError::Damaged => Self::Damaged,
            PdfError::Locked => Self::Locked,
            PdfError::Barred => Self::Barred,
            PdfError::TooManyPages => Self::TooManyPages,
            PdfError::TooManyScans => Self::TooManyScans,
            PdfError::ReaderNotReady => Self::ReaderNotReady,
            PdfError::Empty => Self::Empty,
            PdfError::Unsupported => Self::Unsupported,
        }
    }
}

pub(crate) fn read(path: &Path) -> Result<Text, ImportError> {
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or_default();
    let mut notes = ImportNotes::default();
    let (kind, text) = match extension.to_ascii_lowercase().as_str() {
        "md" | "markdown" => ("markdown", plain(path)?),
        "txt" => ("text", plain(path)?),
        "docx" => {
            let read = docx(&bytes(path, DOCUMENT_BYTES)?)?;
            notes.left_out = read.left_out;
            ("markdown", legible(&read.text))
        }
        "xlsx" => {
            let read = xlsx(&bytes(path, DOCUMENT_BYTES)?)?;
            notes.left_out = read.left_out;
            ("markdown", legible(&read.text))
        }
        "pdf" => {
            let read = read_pdf(&bytes(path, DOCUMENT_BYTES)?)?;
            notes.pages = Some(Pages { count: read.pages, recognised: read.recognised, blank: read.blank });
            ("text", legible(&read.text))
        }
        _ => return Err(ImportError::Kind),
    };
    if text.trim().is_empty() {
        return Err(ImportError::Empty);
    }
    if text.len() > IMPORT_BYTES {
        return Err(ImportError::TooLong);
    }
    let title = path.file_stem().and_then(|title| title.to_str()).ok_or(ImportError::Unreadable)?.to_owned();
    Ok(Text { title, kind, text, notes })
}

fn plain(path: &Path) -> Result<String, ImportError> {
    let text = String::from_utf8(bytes(path, IMPORT_BYTES)?).map_err(|_| ImportError::NotText)?;
    if text.contains('\0') {
        return Err(ImportError::NotText);
    }
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).replace("\r\n", "\n").replace('\r', "\n"))
}

fn bytes(path: &Path, most: usize) -> Result<Vec<u8>, ImportError> {
    // Selain file biasa, pembacaan bisa menggantung, misalnya pada pipa.
    if !path.metadata().is_ok_and(|about| about.is_file()) {
        return Err(ImportError::Unreadable);
    }
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(|_| ImportError::Unreadable)?;
    file.take(most as u64 + 1).read_to_end(&mut bytes).map_err(|_| ImportError::Unreadable)?;
    if bytes.len() > most { Err(ImportError::TooLarge) } else { Ok(bytes) }
}
