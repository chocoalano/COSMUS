//! Gambar jendela untuk rekaman sesi Kendali AI, sebagai JPEG di memori. Berkas ini tidak menulis apa pun ke disk.
#![expect(unsafe_code, reason = "penyandi JPEG macOS hanya tersedia lewat Objective-C")]

use cosmus_domain::film::FRAME_BYTES;
use objc2::{AnyThread, rc::autoreleasepool, runtime::AnyObject};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImageCompressionFactor};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSDictionary, NSNumber};

/// Yang pertama cukup untuk membaca tulisan kecil. Yang berikutnya dicoba bila gambarnya terlalu besar.
const QUALITIES: [f64; 3] = [0.6, 0.4, 0.2];

/// Kosong bila gambarnya tetap melebihi [`FRAME_BYTES`].
pub fn jpeg(image: &CGImage) -> Option<Vec<u8>> {
    autoreleasepool(|_| {
        let picture = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);
        QUALITIES.into_iter().find_map(|quality| {
            let quality = NSNumber::new_f64(quality);
            // SAFETY: konstanta AppKit, hidup sepanjang proses.
            let factor = unsafe { NSImageCompressionFactor };
            let options = NSDictionary::<_, AnyObject>::from_slices(&[factor], &[quality.as_ref()]);
            // SAFETY: untuk JPEG, faktor kompresinya sebuah NSNumber.
            let data =
                unsafe { picture.representationUsingType_properties(NSBitmapImageFileType::JPEG, &options) }?;
            (data.length() <= FRAME_BYTES).then(|| data.to_vec())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macos;

    #[test]
    fn a_window_becomes_a_small_jpeg_of_the_same_size() {
        let image = macos::sample_text().unwrap();
        let picture = jpeg(&image).unwrap();
        assert!(picture.starts_with(&[0xFF, 0xD8, 0xFF]) && picture.ends_with(&[0xFF, 0xD9]));
        assert!(picture.len() <= FRAME_BYTES);
        assert_eq!(jpeg(&image), Some(picture), "gambar yang sama harus bisa dikenali");
    }
}
