//! Tulisan di dalam PDF, dibaca PDFKit milik macOS. Tautan, formulir, dan skrip di dalamnya tidak pernah dijalankan,
//! karena yang menjalankannya hanya `PDFView`.
#![expect(unsafe_code, reason = "PDFKit hanya tersedia lewat Objective-C")]

use std::{ptr, thread, time::Duration};

use objc2::{AnyThread, rc::autoreleasepool};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
};
use objc2_foundation::NSData;
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument, PDFPage};

use crate::{PdfError, PdfText, macos_screen, sight::Line};

const PAGES: usize = 500;
/// Halaman yang dibaca dari gambarnya, sekitar satu detik per halaman.
const SCANS: usize = 50;
/// Halaman pindaian sering tetap punya sedikit tulisan, misalnya nomor halamannya.
const SPARSE: usize = 20;
/// Sisi terpanjang gambarnya, setara pindaian 200 titik per inci untuk kertas A4.
const LONG_SIDE: f64 = 2_400.;

pub fn read(bytes: &[u8]) -> Result<PdfText, PdfError> {
    let document = autoreleasepool(|_| {
        // SAFETY: isinya disalin ke NSData, jadi tidak bergantung pada `bytes`.
        unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(bytes)) }
    });
    let document = document.ok_or(PdfError::Damaged)?;
    // SAFETY: hanya membaca keterangan dokumennya.
    let (is_locked, may_copy, count) =
        unsafe { (document.isLocked(), document.allowsCopying(), document.pageCount()) };
    if is_locked {
        return Err(PdfError::Locked);
    }
    if !may_copy {
        return Err(PdfError::Barred);
    }
    if count > PAGES {
        return Err(PdfError::TooManyPages);
    }
    let mut read = PdfText { text: String::new(), pages: count, recognised: 0, blank: 0 };
    let mut scans = 0;
    for at in 0..count {
        let words = autoreleasepool(|_| {
            // SAFETY: nomornya di bawah jumlah halaman.
            let page = unsafe { document.pageAtIndex(at) }.ok_or(PdfError::Damaged)?;
            page_text(&page, &mut scans, &mut read.recognised)
        })?;
        if words.is_empty() {
            read.blank += 1;
            continue;
        }
        if !read.text.is_empty() {
            read.text.push_str("\n\n");
        }
        read.text.push_str(&words);
    }
    if read.text.is_empty() {
        return Err(PdfError::Empty);
    }
    read.text.push('\n');
    Ok(read)
}

fn page_text(page: &PDFPage, scans: &mut usize, recognised: &mut usize) -> Result<String, PdfError> {
    // SAFETY: hanya membaca tulisannya.
    let typed = unsafe { page.string() }.map(|text| text.to_string()).unwrap_or_default();
    let typed = typed.trim();
    // Huruf dari font tanpa keterangan terbaca sebagai kode pribadi, yang bukan huruf.
    let count = |text: &str| text.chars().filter(|letter| letter.is_alphanumeric()).count();
    if count(typed) >= SPARSE {
        return Ok(typed.to_owned());
    }
    *scans += 1;
    if *scans > SCANS {
        return Err(PdfError::TooManyScans);
    }
    let seen = match picture(page).map(lines_of) {
        Some(Ok(lines)) => joined(&lines),
        // Yang sudah tertulis tetap dipakai. Tanpa itu, halamannya tidak boleh hilang diam-diam.
        Some(Err(_)) if count(typed) > 0 => String::new(),
        Some(Err(error)) => return Err(error),
        None => return Err(PdfError::Damaged),
    };
    if count(&seen) <= count(typed) {
        return Ok(typed.to_owned());
    }
    *recognised += 1;
    Ok(seen)
}

/// Pembacaan pertama sesudah COSMUS dipasang bisa gagal selagi macOS menyiapkan pengenalnya.
fn lines_of(picture: CFRetained<CGImage>) -> Result<Vec<Line>, PdfError> {
    let read = || macos_screen::lines_on_paper(&picture);
    read()
        .or_else(|_| {
            thread::sleep(Duration::from_secs(1));
            read()
        })
        .map_err(|_| PdfError::ReaderNotReady)
}

/// Yang sebaris di kertasnya tetap sebaris, sehingga jumlah tetap di samping nama barangnya. Kolomnya terpisah dua
/// spasi.
fn joined(lines: &[Line]) -> String {
    let mut text = String::new();
    let mut before: Option<&Line> = None;
    for line in lines {
        text.push_str(match before.map(|before| before.area) {
            Some(before) if line.area.is_beside(before) => {
                let gap = line.area.x - (before.x + before.width);
                if gap > line.area.height { "  " } else { " " }
            }
            Some(_) => "\n",
            None => "",
        });
        text.push_str(line.text.trim());
        before = Some(line);
    }
    text
}

/// Halamannya di atas kertas putih, sudah diputar seperti yang dilihat orangnya.
fn picture(page: &PDFPage) -> Option<CFRetained<CGImage>> {
    const BITS: usize = 8;
    // SAFETY: hanya membaca ukuran dan putarannya.
    let (bounds, turn) = unsafe { (page.boundsForBox(PDFDisplayBox::CropBox), page.rotation()) };
    let (width, height) = (bounds.size.width.abs(), bounds.size.height.abs());
    let (width, height) = if turn.rem_euclid(180) == 90 { (height, width) } else { (width, height) };
    if !(width.is_finite() && height.is_finite() && width >= 1. && height >= 1.) {
        return None;
    }
    let scale = LONG_SIDE / width.max(height);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "antara 1 dan LONG_SIDE")]
    let pixels = |points: f64| (points * scale).ceil().max(1.) as usize;
    let (wide, high) = (pixels(width), pixels(height));
    let gray = CGColorSpace::new_device_gray()?;
    // SAFETY: tanpa penampung sendiri, jadi memorinya milik CoreGraphics.
    let context = unsafe {
        CGBitmapContextCreate(ptr::null_mut(), wide, high, BITS, 0, Some(&gray), CGImageAlphaInfo::None.0)
    }?;
    let context: Option<&CGContext> = Some(&context);
    CGContext::set_gray_fill_color(context, 1., 1.);
    let paper = CGSize { width: width * scale, height: height * scale };
    CGContext::fill_rect(context, CGRect { origin: CGPoint { x: 0., y: 0. }, size: paper });
    CGContext::scale_ctm(context, scale, scale);
    // SAFETY: konteksnya hidup selama digambar.
    unsafe { page.drawWithBox_toContext(PDFDisplayBox::CropBox, context?) };
    CGBitmapContextCreateImage(context)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sight::Area;

    /// Pengenalnya kadang memecah satu baris menjadi beberapa bagian. Yang berdekatan tetap satu kalimat.
    #[test]
    fn words_on_one_row_stay_on_one_row_and_columns_stay_apart() {
        let line = |text: &str, x: f64, y: f64, width: f64| Line {
            text: text.into(),
            area: Area { x, y, width, height: 20. },
        };
        let lines = [
            line("Kertas A4", 0., 0., 100.),
            line("40", 260., 1., 22.),
            line("rim", 290., 0., 30.),
            line("Tinta", 0., 30., 50.),
        ];
        assert_eq!(joined(&lines), "Kertas A4  40 rim\nTinta");
        assert_eq!(joined(&[]), "");
    }
}
