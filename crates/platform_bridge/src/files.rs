//! Berkas yang dipilih orangnya untuk dibuka di aplikasi lain. Isinya hanya dibaca untuk dicocokkan.

use std::{fs::File, io::Read, path::Path};

use cosmus_approval::{Digest, Document};
use cosmus_domain::automation::FILE_BYTES;

/// Berkas seperti sekarang. Kosong bila bukan berkas biasa, terlalu besar, atau bukan jenis dokumen yang boleh dibuka.
/// Tautan simbolik diikuti di sini, supaya yang disetujui adalah tempat sebenarnya.
pub fn picked(path: &Path) -> Option<Document> {
    let document = read(path.canonicalize().ok()?.to_str()?)?;
    document.is_allowed().then_some(document)
}

/// Isinya masih tepat yang dipilih, di tempat yang sama, dan tidak satu pun bagian jalurnya menjadi tautan.
pub fn is_same(document: &Document) -> bool {
    document.is_allowed() && read(&document.path).as_ref() == Some(document)
}

fn read(path: &str) -> Option<Document> {
    let place = Path::new(path);
    if place.canonicalize().ok()? != place || !place.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut content = Vec::new();
    // Satu byte lebih, supaya berkas yang terlalu besar tidak terbaca seperti berkas yang pas.
    File::open(place).ok()?.take(FILE_BYTES + 1).read_to_end(&mut content).ok()?;
    Some(Document {
        path: path.to_owned(),
        bytes: u64::try_from(content.len()).ok()?,
        sha256: Digest::of_data(&content).to_string(),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Jalur Windows belum diterima, jadi di sana tidak ada berkas yang bisa dipilih.
    #[cfg(not(windows))]
    #[test]
    fn a_document_is_the_same_only_with_the_same_content_in_the_same_place() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let file = folder.join("Laporan.txt");
        fs::write(&file, "stok 40").unwrap();
        let picked = picked(&file).unwrap();
        assert_eq!((picked.name(), picked.bytes), ("Laporan.txt", 7));
        assert!(is_same(&picked));

        fs::write(&file, "stok 41").unwrap();
        assert!(!is_same(&picked), "panjangnya sama, isinya tidak");
        fs::write(&file, "stok 40").unwrap();
        assert!(is_same(&picked));
        assert!(!is_same(&Document { bytes: 8, ..picked.clone() }));
        fs::remove_file(&file).unwrap();
        assert!(!is_same(&picked));
        fs::create_dir(&file).unwrap();
        assert!(!is_same(&picked), "folder");
    }

    #[test]
    fn other_kinds_and_oversized_files_are_not_picked() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["jalankan.command", "halaman.html", "tanpa-jenis"] {
            fs::write(dir.path().join(name), "x").unwrap();
            assert_eq!(picked(&dir.path().join(name)), None, "{name}");
        }
        fs::write(dir.path().join("kosong.txt"), "").unwrap();
        assert_eq!(picked(&dir.path().join("kosong.txt")), None);
        let large = File::create(dir.path().join("besar.txt")).unwrap();
        large.set_len(FILE_BYTES + 1).unwrap();
        assert_eq!(picked(&dir.path().join("besar.txt")), None);
        assert_eq!(picked(&dir.path().join("tidak-ada.txt")), None);
    }

    /// Yang disetujui orangnya adalah tempat sebenarnya, dan tautan yang dipasang sesudah itu tidak diikuti.
    #[cfg(unix)]
    #[test]
    fn a_link_is_resolved_when_picked_and_refused_later() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let (real, link) = (folder.join("asli.txt"), folder.join("tautan.txt"));
        fs::write(&real, "stok 40").unwrap();
        symlink(&real, &link).unwrap();
        let picked = picked(&link).unwrap();
        assert_eq!(picked.path, real.to_str().unwrap());

        let moved = folder.join("dipindah.txt");
        fs::rename(&real, &moved).unwrap();
        symlink(&moved, &real).unwrap();
        assert!(!is_same(&picked), "isinya sama, tetapi lewat tautan");

        // Bukan berkasnya, melainkan foldernya yang menjadi tautan.
        let (inside, elsewhere) = (folder.join("dalam"), folder.join("lain"));
        fs::create_dir(&inside).unwrap();
        fs::write(inside.join("a.txt"), "stok 40").unwrap();
        let picked = super::picked(&inside.join("a.txt")).unwrap();
        assert!(is_same(&picked));
        fs::rename(&inside, &elsewhere).unwrap();
        symlink(&elsewhere, &inside).unwrap();
        assert!(!is_same(&picked), "isinya sama, tetapi foldernya tautan");
    }
}
