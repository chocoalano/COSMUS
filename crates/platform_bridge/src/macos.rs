#![expect(unsafe_code, reason = "Quartz, sysctl, dan proc_pid_rusage hanya tersedia lewat C")]

use std::{
    ffi::{CStr, c_int},
    ptr,
};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSBeep, NSWorkspace};
use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{CGColorRenderingIntent, CGDataProvider, CGImage, CGSessionCopyCurrentDictionary};
use objc2_foundation::{NSString, NSURL};

use crate::OsSession;

pub fn reduces_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// Kebalikan dari "Kurangi transparansi". Menyalakan "Tingkatkan kontras" juga mematikan transparansi.
pub fn allows_transparency() -> bool {
    !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
}

/// Membuka sebuah alamat di aplikasi bawaannya. `false` bila alamatnya tidak sah atau tidak ada yang menerimanya.
pub fn open_link(address: &str) -> bool {
    let url = NSURL::URLWithString(&NSString::from_str(address));
    url.is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url))
}

pub fn set_badge(count: usize) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let label = (count > 0).then(|| NSString::from_str(&count.to_string()));
    NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(label.as_deref());
}

pub fn beep() {
    if MainThreadMarker::new().is_some() {
        NSBeep();
    }
}

/// Tulisan di gambar contoh.
pub(crate) const SAMPLE: &str = "COSMUS 2468";

/// Gambar bawaan untuk menguji pengenal tulisan, dibuat sekali untuk COSMUS. Tidak pernah berisi layar pengguna.
pub(crate) fn sample_text() -> Option<CFRetained<CGImage>> {
    let png = CFData::from_static_bytes(include_bytes!("../../../assets/otomasi/contoh-tulisan.png"));
    let source = CGDataProvider::with_cf_data(Some(&png))?;
    // SAFETY: `decode` boleh kosong, dan artinya nilai warnanya dipakai apa adanya.
    unsafe {
        CGImage::with_png_data_provider(
            Some(&source),
            ptr::null(),
            false,
            CGColorRenderingIntent::RenderingIntentDefault,
        )
    }
}

pub fn os_session() -> OsSession {
    let Some(session) = CGSessionCopyCurrentDictionary() else { return OsSession::NotInteractive };
    // SAFETY: Quartz mendokumentasikan kamus ini berkunci CFString dan bernilai tipe Core Foundation.
    let session = unsafe { CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(session) };
    let flag = |key: &'static str| {
        let value = session.get(&CFString::from_static_str(key))?;
        let number = value.downcast_ref::<CFNumber>().and_then(CFNumber::as_i64).map(|n| n != 0);
        number.or_else(|| value.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool))
    };
    classify(flag("kCGSSessionOnConsoleKey"), flag("CGSSessionScreenIsLocked"))
}

/// Memori fisik milik satu proses, dengan cara hitung yang sama seperti Activity Monitor.
pub fn memory_of(pid: u32) -> Option<u64> {
    let pid = c_int::try_from(pid).ok()?;
    // SAFETY: seluruh isinya bilangan bulat, jadi nol adalah nilai yang sah.
    let mut usage: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: `RUSAGE_INFO_V4` menulis tepat satu `rusage_info_v4`, dan `usage` hidup selama pemanggilan.
    let result =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, ptr::from_mut(&mut usage).cast()) };
    (result == 0).then_some(usage.ri_phys_footprint)
}

pub fn ram_total() -> Option<u64> {
    let mut value = [0; 8];
    (sysctl(c"hw.memsize", &mut value)? == 8).then(|| u64::from_ne_bytes(value))
}

/// Persentase yang menurut kernel masih bisa dipakai tanpa menekan aplikasi lain. Angka yang sama dipakai
/// `memory_pressure`.
pub fn ram_free_percent() -> Option<u64> {
    let mut value = [0; 4];
    let length = sysctl(c"kern.memorystatus_level", &mut value)?;
    let percent = u64::try_from(i32::from_ne_bytes(value)).ok()?;
    (length == 4 && percent <= 100).then_some(percent)
}

pub fn chip() -> Option<String> {
    let mut value = [0; 128];
    let length = sysctl(c"machdep.cpu.brand_string", &mut value)?;
    let text = CStr::from_bytes_until_nul(value.get(..length)?).ok()?;
    text.to_str().ok().map(str::to_owned)
}

/// Mengembalikan jumlah byte yang ditulis kernel.
pub(crate) fn sysctl(name: &CStr, value: &mut [u8]) -> Option<usize> {
    let mut length = value.len();
    // SAFETY: kernel menulis paling banyak `length` byte ke `value`, dan tidak ada nilai baru yang dipasang.
    let result = unsafe {
        libc::sysctlbyname(name.as_ptr(), value.as_mut_ptr().cast(), &mut length, ptr::null_mut(), 0)
    };
    (result == 0).then_some(length)
}

/// Kunci `CGSSessionScreenIsLocked` tidak didokumentasikan Apple dan hanya muncul saat layar terkunci.
fn classify(on_console: Option<bool>, locked: Option<bool>) -> OsSession {
    match (on_console, locked) {
        (_, Some(true)) => OsSession::Locked,
        (Some(true), _) => OsSession::Interactive,
        _ => OsSession::NotInteractive,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_uncertain_or_locked_session_is_never_interactive() {
        for (on_console, locked, expected) in [
            (Some(true), None, OsSession::Interactive),
            (Some(true), Some(false), OsSession::Interactive),
            (Some(true), Some(true), OsSession::Locked),
            (Some(false), Some(true), OsSession::Locked),
            (Some(false), None, OsSession::NotInteractive),
            (None, None, OsSession::NotInteractive),
            (None, Some(false), OsSession::NotInteractive),
        ] {
            assert_eq!(classify(on_console, locked), expected, "{on_console:?} {locked:?}");
        }
    }
}
