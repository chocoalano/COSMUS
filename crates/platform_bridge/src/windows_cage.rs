#![expect(unsafe_code, reason = "AppContainer dan job object hanya tersedia lewat C")]

//! Kurungan runtime GGUF di Windows, setara dengan `sandbox-exec` di macOS.
//!
//! Programnya berjalan di AppContainer tanpa kapabilitas apa pun, sehingga tidak punya jaringan IP dan tidak bisa
//! membaca berkas pengguna. Izinnya ditambahkan satu per satu: membaca foldernya sendiri dan satu model, lalu membuat
//! satu soket. Job object membatasi memori, waktu CPU, dan jumlah prosesnya, dan mematikannya bila pemegangnya hilang.
//! Kode ini tidak dipakai untuk membuka aplikasi lain.

use std::{
    ffi::{OsStr, OsString, c_void},
    fs, io, iter,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr, slice,
};

use windows_sys::{
    Win32::{
        Foundation::{
            ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
            LocalFree, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR,
        },
        Security::{
            Authorization::{
                ACCESS_MODE, ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
                EXPLICIT_ACCESS_W, GRANT_ACCESS, GetNamedSecurityInfoW, REVOKE_ACCESS, SDDL_REVISION_1,
                SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_W,
            },
            DACL_SECURITY_INFORMATION, FreeSid, GetTokenInformation,
            Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile, GetAppContainerFolderPath},
            NO_INHERITANCE, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES,
            SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            FILE_ADD_FILE, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_GENERIC_EXECUTE,
            FILE_GENERIC_READ, FILE_READ_ATTRIBUTES, FILE_TRAVERSE, PIPE_ACCESS_OUTBOUND, SYNCHRONIZE,
            WriteFile,
        },
        System::{
            Com::CoTaskMemFree,
            IO::{
                CancelIo, CreateIoCompletionPort, GetOverlappedResult, GetQueuedCompletionStatus, OVERLAPPED,
            },
            JobObjects::{
                CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
                JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_LIMIT_PROCESS_TIME,
                JOBOBJECT_ASSOCIATE_COMPLETION_PORT, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectAssociateCompletionPortInformation, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_TYPE_BYTE,
            },
            SystemInformation::GetSystemWindowsDirectoryW,
            SystemServices::{JOB_OBJECT_MSG_END_OF_PROCESS_TIME, JOB_OBJECT_MSG_PROCESS_MEMORY_LIMIT},
            Threading::{
                BELOW_NORMAL_PRIORITY_CLASS, CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessW,
                DETACHED_PROCESS, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
                GetCurrentProcess, INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
                OpenProcessToken, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
                PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
                UpdateProcThreadAttribute, WaitForMultipleObjects, WaitForSingleObject,
            },
        },
    },
    core::{BOOL, HRESULT, PWSTR},
};

/// Nama AppContainer-nya. Pengenal keamanannya dihitung Windows dari nama ini, jadi selalu sama.
const NAME: &str = "id.cosmus.runtime";
/// Selang antara dua pemeriksaan apakah programnya masih diinginkan, dalam milidetik.
const ASK_EVERY: u32 = 100;
const PIPE_BYTES: u32 = 4_096;
/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED` di `winbase.h`.
const NO_CHILDREN: u32 = 1;
/// Bendera `PROCESS_CREATION_MITIGATION_POLICY_*_ALWAYS_ON` di `winbase.h`: tanpa panggilan ke win32k (jendela,
/// papan klip, dan sebagian besar driver layar), tanpa titik sambung pihak ketiga, tanpa kode yang dibuat saat
/// berjalan, tanpa font luar, dan tanpa pustaka dari jaringan atau dari proses berhak rendah.
const MITIGATIONS: u64 = 1 << 28 | 1 << 32 | 1 << 36 | 1 << 48 | 1 << 52 | 1 << 56;

/// Satu program di dalam kurungannya. Semua path-nya path asli, tanpa awalan `\\?\`.
pub struct Cage<'a> {
    /// Seluruh isi foldernya boleh dibaca dan dijalankan.
    pub binary: &'a Path,
    pub arguments: &'a [OsString],
    /// Satu-satunya berkas pengguna yang boleh dibaca.
    pub model: &'a Path,
    /// Folder kosong tempat programnya membuat soketnya.
    pub door: &'a Path,
    /// Pipa tempat programnya mengambil `key`, satu kali.
    pub key_pipe: &'a OsStr,
    pub key: &'a [u8],
    /// Dalam byte.
    pub memory_limit: u64,
    pub cpu_seconds: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CageEnd {
    Exited,
    OverMemory,
    OverCpu,
}

/// Program yang sedang terkurung. Melepasnya mematikan programnya dan mencabut izinnya.
pub struct Caged {
    process: OwnedHandle,
    id: u32,
    /// Windows mematikan programnya begitu pegangan ini hilang, juga bila proses ini dimatikan paksa.
    _job: OwnedHandle,
    limits: OwnedHandle,
    end: Option<CageEnd>,
    container: Container,
    model: PathBuf,
    door: PathBuf,
}

impl Cage<'_> {
    /// Kembali setelah kuncinya diterima. `is_wanted` ditanya selama menunggu itu.
    pub fn start(&self, is_wanted: &dyn Fn() -> bool) -> io::Result<Caged> {
        let folder = self.binary.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let container = Container::fresh()?;
        let read = FILE_GENERIC_READ;
        container.allow(folder, read | FILE_GENERIC_EXECUTE, SUB_CONTAINERS_AND_OBJECTS_INHERIT)?;
        // Cukup untuk membuat soket. Berkas yang sudah ada di sana, termasuk soketnya, tidak bisa dibuka lagi.
        let create = FILE_ADD_FILE | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE;
        container.allow(self.door, create, NO_INHERITANCE)?;
        container.allow(self.model, read, NO_INHERITANCE)?;

        let started = key_pipe(self.key_pipe, &container).and_then(|pipe| {
            let (job, limits) = job(self.memory_limit, self.cpu_seconds)?;
            let (process, id) = launch(self, folder, &container, &job)?;
            Ok((pipe, job, limits, process, id))
        });
        let (pipe, job, limits, process, id) = match started {
            Ok(started) => started,
            Err(error) => {
                let _ = container.forbid(self.model);
                return Err(error);
            }
        };
        let (model, door) = (self.model.to_owned(), self.door.to_owned());
        let caged = Caged { process, id, _job: job, limits, end: None, container, model, door };
        caged.hand_over(&pipe, self.key, is_wanted)?;
        Ok(caged)
    }
}

impl Caged {
    pub fn id(&self) -> u32 {
        self.id
    }

    /// `None` selama masih hidup dan di dalam batasnya. Yang melewati batas bisa saja masih hidup.
    pub fn ending(&mut self) -> Option<CageEnd> {
        // Dibaca sebelum pesannya, supaya sebab dari proses yang sudah mati tidak terlewat.
        let is_over = is_signaled(&self.process);
        loop {
            let (mut message, mut key, mut subject) = (0, 0, ptr::null_mut());
            // SAFETY: port milik struct ini, dan ketiga penampungnya hidup selama pemanggilan.
            let is_read = unsafe {
                GetQueuedCompletionStatus(raw(&self.limits), &mut message, &mut key, &mut subject, 0)
            };
            if is_read == 0 {
                break;
            }
            match message {
                JOB_OBJECT_MSG_PROCESS_MEMORY_LIMIT => self.end = Some(CageEnd::OverMemory),
                JOB_OBJECT_MSG_END_OF_PROCESS_TIME => self.end = Some(CageEnd::OverCpu),
                _ => {}
            }
        }
        if is_over { self.end.or(Some(CageEnd::Exited)) } else { self.end }
    }

    /// Setelah soketnya ada, programnya tidak lagi boleh membuat berkas apa pun.
    pub fn seal(&self) -> io::Result<()> {
        self.container.forbid(&self.door)
    }

    /// Mematikan programnya dan menunggu sampai ia hilang.
    pub fn end(&mut self) {
        // SAFETY: pegangannya milik struct ini. Proses yang sudah mati membuat panggilan pertama gagal tanpa akibat.
        unsafe {
            TerminateProcess(raw(&self.process), 1);
            WaitForSingleObject(raw(&self.process), INFINITE);
        }
    }

    /// Mengirim kunci lewat pipa, hanya kepada program yang baru dimulai ini.
    fn hand_over(&self, pipe: &OwnedHandle, key: &[u8], is_wanted: &dyn Fn() -> bool) -> io::Result<()> {
        // SAFETY: tanpa atribut dan nama, jadi tidak ada penunjuk yang harus hidup.
        let event = owned(unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) })?;
        let mut waiting = OVERLAPPED { hEvent: raw(&event), ..Default::default() };
        // SAFETY: `waiting` hidup sampai pembacaannya selesai atau dibatalkan di bawah.
        if unsafe { ConnectNamedPipe(raw(pipe), &mut waiting) } == 0 {
            match last_error() {
                ERROR_PIPE_CONNECTED => {}
                ERROR_IO_PENDING => {
                    if let Err(error) = self.wait_for(&event, is_wanted) {
                        let mut moved = 0;
                        // SAFETY: menunggu pembatalannya selesai, sehingga Windows tidak lagi menulis ke `waiting`.
                        unsafe {
                            CancelIo(raw(pipe));
                            GetOverlappedResult(raw(pipe), &waiting, &mut moved, 1);
                        }
                        return Err(error);
                    }
                }
                error => return Err(of(error)),
            }
        }
        let mut reader = 0;
        // SAFETY: pipanya terhubung, dan `reader` hidup selama pemanggilan.
        check(unsafe { GetNamedPipeClientProcessId(raw(pipe), &mut reader) })?;
        if reader != self.id {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let length = u32::try_from(key.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        let mut writing = OVERLAPPED { hEvent: raw(&event), ..Default::default() };
        // SAFETY: `key` dan `writing` hidup sampai hasilnya ditunggu tepat di bawah.
        let is_written = unsafe { WriteFile(raw(pipe), key.as_ptr(), length, ptr::null_mut(), &mut writing) };
        if is_written == 0 && last_error() != ERROR_IO_PENDING {
            return Err(io::Error::last_os_error());
        }
        let mut moved = 0;
        // SAFETY: menunggu penulisan di atas, dengan `writing` yang sama.
        check(unsafe { GetOverlappedResult(raw(pipe), &writing, &mut moved, 1) })?;
        if moved == length { Ok(()) } else { Err(io::ErrorKind::WriteZero.into()) }
    }

    /// Menunggu `event`, kecuali programnya mati atau tidak lagi diinginkan.
    fn wait_for(&self, event: &OwnedHandle, is_wanted: &dyn Fn() -> bool) -> io::Result<()> {
        let both = [raw(event), raw(&self.process)];
        while is_wanted() {
            // SAFETY: kedua pegangannya hidup selama pemanggilan.
            match unsafe { WaitForMultipleObjects(2, both.as_ptr(), 0, ASK_EVERY) } {
                WAIT_OBJECT_0 => return Ok(()),
                WAIT_TIMEOUT => {}
                _ => return Err(io::ErrorKind::BrokenPipe.into()),
            }
        }
        Err(io::ErrorKind::Interrupted.into())
    }
}

impl Drop for Caged {
    fn drop(&mut self) {
        self.end();
        let _ = self.container.forbid(&self.model);
    }
}

/// AppContainer untuk satu start. Profilnya terdaftar hanya selama nilai ini hidup.
struct Container(PSID);

impl Container {
    fn fresh() -> io::Result<Self> {
        let (name, title) = (wide(NAME), wide("Runtime model COSMUS"));
        forget();
        let mut sid = ptr::null_mut();
        // SAFETY: ketiga teksnya berakhir nol dan hidup selama pemanggilan. Kapabilitasnya memang kosong.
        succeed(unsafe {
            let (name, title) = (name.as_ptr(), title.as_ptr());
            CreateAppContainerProfile(name, title, title, ptr::null(), 0, &mut sid)
        })?;
        let container = Self(sid);
        // Windows memberi tiap profil folder yang bisa ditulis programnya. Runtime tidak membutuhkannya.
        let folder = container.folder()?;
        let folder = folder.parent().filter(|folder| folder.ends_with(NAME));
        fs::remove_dir_all(folder.ok_or(io::ErrorKind::InvalidData)?)?;
        Ok(container)
    }

    fn folder(&self) -> io::Result<PathBuf> {
        let spelled = wide(self.spelled()?);
        let mut text: PWSTR = ptr::null_mut();
        // SAFETY: `spelled` berakhir nol, dan `text` hidup selama pemanggilan.
        succeed(unsafe { GetAppContainerFolderPath(spelled.as_ptr(), &mut text) })?;
        // SAFETY: pemanggilan yang berhasil menghasilkan teks yang berakhir nol.
        let folder = PathBuf::from(unsafe { read_wide(text) });
        // SAFETY: teksnya dialokasikan pemanggilan di atas dan tidak dipakai lagi.
        unsafe { CoTaskMemFree(text.cast()) };
        Ok(folder)
    }

    fn spelled(&self) -> io::Result<String> {
        // SAFETY: SID-nya milik struct ini.
        unsafe { spelled(self.0) }
    }

    fn allow(&self, path: &Path, access: u32, inheritance: u32) -> io::Result<()> {
        self.change(path, GRANT_ACCESS, access, inheritance)
    }

    fn forbid(&self, path: &Path) -> io::Result<()> {
        self.change(path, REVOKE_ACCESS, 0, NO_INHERITANCE)
    }

    /// Mengubah izin container ini saja. Izin yang lain di `path` tetap.
    fn change(&self, path: &Path, mode: ACCESS_MODE, access: u32, inheritance: u32) -> io::Result<()> {
        let name = wide(path);
        let (mut old, mut new, mut descriptor) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        // SAFETY: `name` berakhir nol. `old` menunjuk ke dalam `descriptor`, yang dibebaskan paling akhir.
        succeed_with(unsafe {
            let (none, kind) = (ptr::null_mut(), DACL_SECURITY_INFORMATION);
            let old = &mut old;
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                kind,
                none,
                none,
                old,
                ptr::null_mut(),
                &mut descriptor,
            )
        })?;
        let _descriptor = Local(descriptor);
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: access,
            grfAccessMode: mode,
            grfInheritance: inheritance,
            // Dengan bentuk ini, kolom nama memuat penunjuk ke SID.
            Trustee: TRUSTEE_W {
                TrusteeForm: TRUSTEE_IS_SID,
                ptstrName: self.0.cast(),
                ..Default::default()
            },
        };
        // SAFETY: satu entri, dengan SID yang hidup selama struct ini.
        succeed_with(unsafe { SetEntriesInAclW(1, &entry, old, &mut new) })?;
        let _new = Local(new.cast());
        // SAFETY: `new` adalah daftar yang baru dibuat di atas dan hidup sampai akhir fungsi.
        succeed_with(unsafe {
            let (none, kind) = (ptr::null_mut(), DACL_SECURITY_INFORMATION);
            SetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, kind, none, none, new, ptr::null())
        })
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: SID-nya dialokasikan `CreateAppContainerProfile` dan tidak dipakai lagi.
        unsafe { FreeSid(self.0) };
        forget();
    }
}

/// Menghapus pendaftaran profil, juga yang tertinggal dari start yang dimatikan paksa.
fn forget() {
    // SAFETY: namanya berakhir nol. Profil yang tidak ada hanya menghasilkan kode kesalahan.
    unsafe { DeleteAppContainerProfile(wide(NAME).as_ptr()) };
}

/// Memori yang dialokasikan Windows dan dibebaskan dengan `LocalFree`.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: hanya dibuat dari penunjuk yang harus dibebaskan pemanggilnya dengan `LocalFree`.
        unsafe { LocalFree(self.0) };
    }
}

/// Pipa satu arah untuk satu pembaca di komputer ini. Yang boleh membukanya hanya pengguna ini dan `container`.
fn key_pipe(name: &OsStr, container: &Container) -> io::Result<OwnedHandle> {
    let rules = wide(format!("D:P(A;;GA;;;{})(A;;GR;;;{})", user()?, container.spelled()?));
    let mut descriptor = ptr::null_mut();
    // SAFETY: `rules` berakhir nol, dan `descriptor` hidup selama pemanggilan.
    check(unsafe {
        let revision = SDDL_REVISION_1;
        let rules = rules.as_ptr();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rules,
            revision,
            &mut descriptor,
            ptr::null_mut(),
        )
    })?;
    let _descriptor = Local(descriptor);
    let security = SECURITY_ATTRIBUTES {
        nLength: size_u32::<SECURITY_ATTRIBUTES>(),
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let access = PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED;
    let kind = PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS;
    let name = wide(name);
    // SAFETY: nama dan atributnya hidup selama pemanggilan.
    owned(unsafe { CreateNamedPipeW(name.as_ptr(), access, kind, 1, PIPE_BYTES, 0, 0, &security) })
}

/// SID pengguna yang menjalankan proses ini.
fn user() -> io::Result<String> {
    let mut token = ptr::null_mut();
    // SAFETY: GetCurrentProcess tidak punya syarat, dan `token` hidup selama pemanggilan.
    check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
    let token = owned(token)?;
    // Cukup untuk TOKEN_USER dan SID terpanjang, dan sejajar untuk keduanya.
    let mut room = [0_u64; 16];
    let mut written = 0;
    // SAFETY: `room` ditulis paling banyak sebesar ukurannya.
    check(unsafe {
        let size = size_of_val(&room) as u32;
        GetTokenInformation(raw(&token), TokenUser, room.as_mut_ptr().cast(), size, &mut written)
    })?;
    // SAFETY: pemanggilan yang berhasil mengisi `room` dengan TOKEN_USER, dan SID-nya berada di `room` juga.
    unsafe { spelled((*room.as_ptr().cast::<TOKEN_USER>()).User.Sid) }
}

/// Job object dengan batasnya, dan port tempat Windows mengabarkan batas yang dilewati.
fn job(memory_limit: u64, cpu_seconds: u64) -> io::Result<(OwnedHandle, OwnedHandle)> {
    // SAFETY: tanpa atribut dan nama.
    let job = owned(unsafe { CreateJobObjectW(ptr::null(), ptr::null()) })?;
    // SAFETY: membuat port baru tanpa berkas.
    let port = owned(unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, ptr::null_mut(), 0, 1) })?;
    let bell =
        JOBOBJECT_ASSOCIATE_COMPLETION_PORT { CompletionKey: ptr::null_mut(), CompletionPort: raw(&port) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_PROCESS_TIME
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    // Windows menghitungnya dalam satuan 100 nanodetik.
    let ticks = cpu_seconds.checked_mul(10_000_000).and_then(|ticks| i64::try_from(ticks).ok());
    limits.BasicLimitInformation.PerProcessUserTimeLimit = ticks.ok_or(io::ErrorKind::InvalidInput)?;
    limits.ProcessMemoryLimit = usize::try_from(memory_limit).map_err(|_| io::ErrorKind::InvalidInput)?;
    // SAFETY: tiap jenis informasi diberi struct yang diminta Windows untuk jenis itu, dengan ukurannya sendiri.
    unsafe {
        let (kind, size) = (JobObjectAssociateCompletionPortInformation, size_u32_of(&bell));
        check(SetInformationJobObject(raw(&job), kind, ptr::from_ref(&bell).cast(), size))?;
        let (kind, size) = (JobObjectExtendedLimitInformation, size_u32_of(&limits));
        check(SetInformationJobObject(raw(&job), kind, ptr::from_ref(&limits).cast(), size))?;
    }
    Ok((job, port))
}

/// Memulai programnya langsung di dalam container dan job-nya, tanpa pernah berjalan di luar keduanya.
fn launch(
    cage: &Cage<'_>,
    folder: &Path,
    container: &Container,
    job: &OwnedHandle,
) -> io::Result<(OwnedHandle, u32)> {
    // Keluarannya bisa memuat isi pekerjaan, jadi tidak ditampung di mana pun.
    let file = OwnedHandle::from(fs::OpenOptions::new().read(true).write(true).open("NUL")?);
    let nowhere = raw(&file);
    // SAFETY: `file` hidup sampai akhir fungsi ini.
    check(unsafe { SetHandleInformation(nowhere, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
    let capabilities = SECURITY_CAPABILITIES { AppContainerSid: container.0, ..Default::default() };
    let job = raw(job);
    let attributes = Attributes::new(&[
        (PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, value(&capabilities)),
        // Hanya pegangan ini yang diwariskan.
        (PROC_THREAD_ATTRIBUTE_HANDLE_LIST, value(&nowhere)),
        (PROC_THREAD_ATTRIBUTE_JOB_LIST, value(&job)),
        (PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, value(&NO_CHILDREN)),
        (PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, value(&MITIGATIONS)),
    ])?;
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_u32::<STARTUPINFOEXW>();
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = nowhere;
    startup.StartupInfo.hStdOutput = nowhere;
    startup.StartupInfo.hStdError = nowhere;
    startup.lpAttributeList = attributes.list();
    let (program, mut line) = (wide(cage.binary), command_line(cage.binary, cage.arguments));
    let (environment, folder) = (environment()?, wide(folder));
    let flags = EXTENDED_STARTUPINFO_PRESENT
        | CREATE_UNICODE_ENVIRONMENT
        | DETACHED_PROCESS
        // Antarmuka tetap lebih dulu dari model.
        | BELOW_NORMAL_PRIORITY_CLASS;
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: semua teksnya berakhir nol, dan semua nilai yang ditunjuk hidup selama pemanggilan.
    check(unsafe {
        CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            flags,
            environment.as_ptr().cast(),
            folder.as_ptr(),
            &startup.StartupInfo,
            &mut started,
        )
    })?;
    drop(owned(started.hThread));
    Ok((owned(started.hProcess)?, started.dwProcessId))
}

fn value<T>(value: &T) -> (*const c_void, usize) {
    (ptr::from_ref(value).cast(), size_of::<T>())
}

/// Daftar atribut untuk satu `CreateProcessW`. Nilai yang ditunjuk harus hidup lebih lama dari daftarnya.
struct Attributes {
    room: Vec<usize>,
}

impl Attributes {
    fn new(all: &[(u32, (*const c_void, usize))]) -> io::Result<Self> {
        let count = all.len() as u32;
        let mut size = 0;
        // SAFETY: pemanggilan pertama hanya menghitung ukuran, dan memang gagal.
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), count, 0, &mut size) };
        let mut room = vec![0_usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: `room` sebesar yang diminta.
        check(unsafe { InitializeProcThreadAttributeList(room.as_mut_ptr().cast(), count, 0, &mut size) })?;
        let attributes = Self { room };
        for (kind, (value, size)) in all {
            // SAFETY: tiap nilai berukuran `size` dan masih dipegang pemanggil.
            check(unsafe {
                let (list, kind) = (attributes.list(), *kind as usize);
                UpdateProcThreadAttribute(list, 0, kind, *value, *size, ptr::null_mut(), ptr::null())
            })?;
        }
        Ok(attributes)
    }

    fn list(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.room.as_ptr().cast_mut().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: daftarnya sudah disiapkan di `new`.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// Winsock mencari pustakanya lewat `SystemRoot`. Tiga nama lainnya wajib ada karena Windows menggantinya dengan
/// folder milik container, yang di sini sudah dihapus. Tidak ada yang berasal dari environment COSMUS.
fn environment() -> io::Result<Vec<u16>> {
    let mut room = [0_u16; 260];
    // SAFETY: `room` ditulis paling banyak sebesar panjangnya.
    let length = unsafe { GetSystemWindowsDirectoryW(room.as_mut_ptr(), room.len() as u32) } as usize;
    let system = room.get(..length).filter(|system| !system.is_empty()).ok_or(io::ErrorKind::NotFound)?;
    let mut block = Vec::new();
    for name in ["LOCALAPPDATA", "SystemRoot", "TEMP", "TMP"] {
        block.extend(name.encode_utf16().chain([u16::from(b'=')]).chain(system.iter().copied()).chain([0]));
    }
    block.push(0);
    Ok(block)
}

/// Satu baris perintah yang dipecah kembali menjadi argumen yang sama oleh programnya.
fn command_line(program: &Path, arguments: &[OsString]) -> Vec<u16> {
    let [space, quote, slash] = b" \"\\".map(u16::from);
    let mut line = Vec::new();
    for argument in iter::once(program.as_os_str()).chain(arguments.iter().map(OsString::as_os_str)) {
        if !line.is_empty() {
            line.push(space);
        }
        line.push(quote);
        let mut slashes = 0;
        for unit in argument.encode_wide() {
            if unit == quote {
                line.extend(iter::repeat_n(slash, slashes + 1));
            }
            slashes = if unit == slash { slashes + 1 } else { 0 };
            line.push(unit);
        }
        line.extend(iter::repeat_n(slash, slashes));
        line.push(quote);
    }
    line.push(0);
    line
}

fn is_signaled(handle: &OwnedHandle) -> bool {
    // SAFETY: pegangannya hidup selama pemanggilan.
    unsafe { WaitForSingleObject(raw(handle), 0) == WAIT_OBJECT_0 }
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// # Safety
/// `text` menunjuk ke teks yang berakhir nol.
unsafe fn read_wide(text: PWSTR) -> OsString {
    // SAFETY: pembacaannya berhenti di nol yang dijanjikan pemanggil.
    let length = (0..).take_while(|at| unsafe { *text.add(*at) } != 0).count();
    // SAFETY: panjangnya baru saja dihitung.
    OsString::from_wide(unsafe { slice::from_raw_parts(text, length) })
}

/// # Safety
/// `sid` adalah SID yang sah.
unsafe fn spelled(sid: PSID) -> io::Result<String> {
    let mut text: PWSTR = ptr::null_mut();
    // SAFETY: SID-nya dijamin pemanggil, dan `text` hidup selama pemanggilan.
    check(unsafe { ConvertSidToStringSidW(sid, &mut text) })?;
    let _text = Local(text.cast());
    // SAFETY: pemanggilan yang berhasil menghasilkan teks yang berakhir nol.
    unsafe { read_wide(text) }.into_string().map_err(|_| io::ErrorKind::InvalidData.into())
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle()
}

fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: hanya dipanggil dengan pegangan yang baru dibuat dan belum dimiliki siapa pun.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn check(is_done: BOOL) -> io::Result<()> {
    if is_done == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn succeed(result: HRESULT) -> io::Result<()> {
    if result < 0 { Err(io::Error::from_raw_os_error(result)) } else { Ok(()) }
}

fn succeed_with(error: WIN32_ERROR) -> io::Result<()> {
    if error == 0 { Ok(()) } else { Err(of(error)) }
}

fn of(error: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(error.cast_signed())
}

fn last_error() -> WIN32_ERROR {
    io::Error::last_os_error().raw_os_error().unwrap_or_default().cast_unsigned()
}

const fn size_u32<T>() -> u32 {
    size_of::<T>() as u32
}

const fn size_u32_of<T>(_: &T) -> u32 {
    size_u32::<T>()
}
