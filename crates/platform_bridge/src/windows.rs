#![expect(unsafe_code, reason = "token proses dan profil perangkat hanya tersedia lewat C")]

use std::{io, os::windows::ffi::OsStrExt, path::Path, ptr};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::{
        ErrorReporting::{WER_FAULT_REPORTING_FLAG_NOHEAP, WerSetFlags},
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
    },
};
use windows_sys::{
    Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW},
    core::{BOOL, w},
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

/// RAM seluruhnya dan yang tersedia sekarang.
pub fn ram() -> Option<(u64, u64)> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: panjangnya sudah diisi, dan `status` hidup selama pemanggilan.
    let is_read = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    is_read.then_some((status.ullTotalPhys, status.ullAvailPhys))
}

/// Ruang yang boleh dipakai pengguna ini, bukan seluruh ruang kosong di disknya.
pub fn disk_free(folder: &Path) -> Option<u64> {
    let folder: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: `folder` berakhir nol, `free` hidup selama pemanggilan, dan dua angka lainnya tidak diminta.
    let is_read =
        unsafe { GetDiskFreeSpaceExW(folder.as_ptr(), &mut free, ptr::null_mut(), ptr::null_mut()) } != 0;
    is_read.then_some(free)
}

pub fn chip() -> Option<String> {
    let mut name = [0_u16; 128];
    let mut size = size_of_val(&name) as u32;
    // SAFETY: kedua teksnya berakhir nol, dan `name` ditulis paling banyak sebesar `size`.
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            name.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let name = String::from_utf16_lossy(&name);
    let name = name.split('\0').next().unwrap_or_default().trim();
    (result == 0 && !name.is_empty()).then(|| name.to_owned())
}

pub fn memory_of(pid: u32) -> Option<u64> {
    // SAFETY: hanya meminta pegangan baru, yang ditutup di bawah.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut usage = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: Windows mengenali bentuk yang lebih panjang ini dari `size`.
    let is_read = unsafe { GetProcessMemoryInfo(process, ptr::from_mut(&mut usage).cast(), size) } != 0;
    // SAFETY: `process` milik fungsi ini dan tidak dipakai lagi.
    unsafe { CloseHandle(process) };
    is_read.then_some(usage.PrivateUsage as u64)
}
