//! Panggilan ke `swift/suara.swift`.

#![allow(unsafe_code)]

use std::ffi::c_void;

use crate::{Ends, Heard, Hearing, Hears, Said, Voice};

type Report = extern "C" fn(*mut c_void, i32, *const u8, isize);

unsafe extern "C" {
    safe fn cosmus_voice_state() -> i32;
    safe fn cosmus_voice_prepare() -> i32;
    fn cosmus_voice_listen(context: *mut c_void, report: Report) -> bool;
    safe fn cosmus_voice_stop();
    safe fn cosmus_voice_can_read() -> bool;
    fn cosmus_voice_read(text: *const u8, count: isize, context: *mut c_void, report: Report) -> bool;
    safe fn cosmus_voice_hush();
}

/// `Kind` di `suara.swift`.
const ENDED: i32 = 0;
const SETTLED: i32 = 1;
const TENTATIVE: i32 = 2;

pub(crate) struct Mac;

struct Listening {
    said: Said,
    hears: Hears,
}

struct Reading {
    ends: Ends,
}

fn hearing(state: i32) -> Hearing {
    match state {
        1 => Hearing::Denied,
        2 => Hearing::Unprepared,
        3 => Hearing::Ready,
        _ => Hearing::Unsupported,
    }
}

extern "C" fn hears(context: *mut c_void, kind: i32, text: *const u8, count: isize) {
    let context = context.cast::<Listening>();
    if kind == ENDED {
        // SAFETY: `listen_with` membuat konteksnya lewat `Box::into_raw`. Swift mengirim `ended` tepat satu kali dan tidak
        // memanggil lagi sesudahnya.
        let mut listening = unsafe { Box::from_raw(context) };
        return (listening.hears)(Heard::Ended);
    }
    // SAFETY: sampai `ended`, konteksnya hidup dan Swift memanggil satu per satu di bawah satu kunci.
    let listening = unsafe { &mut *context };
    let text = match usize::try_from(count) {
        // SAFETY: Swift menjamin sebanyak `count` byte bisa dibaca selama panggilan ini.
        Ok(count) if count > 0 && !text.is_null() => unsafe { std::slice::from_raw_parts(text, count) },
        _ => &[],
    };
    let text = String::from_utf8_lossy(text);
    match kind {
        SETTLED => listening.said.settle(&text),
        TENTATIVE => listening.said.guess(&text),
        _ => return (listening.hears)(Heard::Failed),
    }
    let whole = listening.said.whole();
    (listening.hears)(Heard::Text(whole));
}

extern "C" fn ends(context: *mut c_void, _: i32, _: *const u8, _: isize) {
    // SAFETY: `read` membuat konteksnya lewat `Box::into_raw`, dan pembacaan hanya mengirim `ended`, tepat satu kali.
    let reading = unsafe { Box::from_raw(context.cast::<Reading>()) };
    (reading.ends)();
}

/// `start` menerima konteks dan penerimanya, dan mengembalikan `false` bila keduanya tidak akan pernah dipakai.
fn listen_with(told: Hears, start: impl FnOnce(*mut c_void, Report) -> bool) -> bool {
    let context = Box::into_raw(Box::new(Listening { said: Said::default(), hears: told }));
    let is_started = start(context.cast(), hears);
    if !is_started {
        // SAFETY: Swift menolak memulai, jadi konteksnya tidak disimpan siapa pun.
        drop(unsafe { Box::from_raw(context) });
    }
    is_started
}

impl Voice for Mac {
    fn hearing(&self) -> Hearing {
        hearing(cosmus_voice_state())
    }

    fn prepare(&self) -> Hearing {
        hearing(cosmus_voice_prepare())
    }

    fn listen(&self, hears: Hears) -> bool {
        // SAFETY: penerimanya cocok dengan bentuk yang diminta Swift, dan konteksnya hidup sampai `ended`.
        listen_with(hears, |context, report| unsafe { cosmus_voice_listen(context, report) })
    }

    fn stop(&self) {
        cosmus_voice_stop();
    }

    fn can_read(&self) -> bool {
        cosmus_voice_can_read()
    }

    fn read(&self, text: &str, told: Ends) -> bool {
        let context = Box::into_raw(Box::new(Reading { ends: told }));
        let count = text.len().cast_signed();
        // SAFETY: Swift menyalin teksnya sebelum kembali, dan konteksnya hidup sampai `ended`.
        let is_started = unsafe { cosmus_voice_read(text.as_ptr(), count, context.cast(), ends) };
        if !is_started {
            // SAFETY: Swift menolak memulai, jadi konteksnya tidak disimpan siapa pun.
            drop(unsafe { Box::from_raw(context) });
        }
        is_started
    }

    fn hush(&self) {
        cosmus_voice_hush();
    }
}

#[cfg(feature = "test-support")]
pub mod testing {
    use std::{ffi::c_void, path::Path};

    use super::{Report, listen_with};
    use crate::Hears;

    unsafe extern "C" {
        safe fn cosmus_voice_test_language() -> i32;
        safe fn cosmus_voice_test_install() -> bool;
        fn cosmus_voice_test_hear(
            path: *const u8,
            count: isize,
            context: *mut c_void,
            report: Report,
        ) -> bool;
        safe fn cosmus_voice_test_reserved() -> i32;
        fn cosmus_voice_test_render(text: *const u8, count: isize, path: *const u8, length: isize) -> isize;
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Language {
        Unsupported,
        Missing,
        Installed,
    }

    pub fn language() -> Language {
        match cosmus_voice_test_language() {
            2 => Language::Installed,
            1 => Language::Missing,
            _ => Language::Unsupported,
        }
    }

    /// Bahasa lain yang sudah ada di Mac ini terbaca siap tanpa mengunduh. `None` bila tidak ada bahasa seperti itu.
    pub fn recognises_installed() -> Option<bool> {
        match cosmus_voice_test_reserved() {
            0 => None,
            found => Some(found == 2),
        }
    }

    /// Mengunduh paket bahasanya. Hanya untuk mesin CI.
    pub fn install_language() -> bool {
        cosmus_voice_test_install()
    }

    /// Mendengarkan berkas suara lewat jalur yang sama dengan mikrofon.
    pub fn hear_file(path: &Path, hears: Hears) -> bool {
        let path = path.to_str().expect("alamat berkasnya UTF-8");
        listen_with(hears, |context, report| {
            // SAFETY: Swift menyalin alamatnya sebelum kembali, dan konteksnya hidup sampai `ended`.
            unsafe { cosmus_voice_test_hear(path.as_ptr(), path.len().cast_signed(), context, report) }
        })
    }

    /// Membacakan ke berkas, tanpa bunyi. Mengembalikan jumlah potongan suaranya.
    pub fn render(text: &str, path: &Path) -> usize {
        let path = path.to_str().expect("alamat berkasnya UTF-8");
        let (count, length) = (text.len().cast_signed(), path.len().cast_signed());
        // SAFETY: Swift menyalin keduanya sebelum mulai bekerja, dan baru kembali sesudah selesai.
        let frames = unsafe { cosmus_voice_test_render(text.as_ptr(), count, path.as_ptr(), length) };
        frames.unsigned_abs()
    }
}
