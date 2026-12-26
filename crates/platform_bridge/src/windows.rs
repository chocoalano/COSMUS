#![expect(unsafe_code, reason = "token proses hanya tersedia lewat C")]

use std::{io, ptr};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::{
        ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerSetFlags},
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};
use windows_sys::{
    Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW},
    core::BOOL,
};

/// Token yang tidak bisa dibaca dianggap berhak tinggi, sehingga COSMUS menolak berjalan.
pub fn is_elevated() -> bool {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: GetCurrentProcess tidak punya syarat, dan `token` hidup selama pemanggilan.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return true;
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 1 };
    let size = size_of::<TOKEN_ELEVATION>() as u32;
    let mut written = 0;
    // SAFETY: `token` baru saja dibuka, dan penampungnya sebesar `size`.
    let is_read = unsafe {
        GetTokenInformation(token, TokenElevation, ptr::from_mut(&mut elevation).cast(), size, &mut written)
    };
    // SAFETY: `token` milik fungsi ini dan tidak dipakai lagi.
    unsafe { CloseHandle(token) };
    is_read == 0 || elevation.TokenIsElevated != 0
}

/// Kebalikan dari "Tampilkan animasi" di pengaturan Windows.
pub fn reduces_motion() -> bool {
    let mut shows_animation: BOOL = 1;
    let target = ptr::from_mut(&mut shows_animation).cast();
    // SAFETY: SPI_GETCLIENTAREAANIMATION menulis satu BOOL, dan `target` hidup selama pemanggilan.
    let is_read = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, target, 0) };
    is_read != 0 && shows_animation == 0
}

/// Laporan kesalahan Windows tidak lagi menyertakan heap.
pub fn forbid_core_dumps() -> io::Result<()> {
    // SAFETY: hanya mengubah tanda milik proses ini.
    let result = unsafe { WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP) };
    if result < 0 { Err(io::Error::from_raw_os_error(result)) } else { Ok(()) }
}
