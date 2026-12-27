use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use cosmus_secure_store::{DataKey, Zeroizing};
use rusqlite::{
    Connection, ErrorCode, OpenFlags, TransactionBehavior,
    backup::{Backup, StepResult},
};

use crate::StoreError;

const ATTEMPTS: u32 = 100;

/// Folder yang hanya bisa dibaca pengguna OS. Folder yang sudah ada dan terlalu longgar diperketat.
pub fn prepare_dir(dir: &Path) -> Result<(), StoreError> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn open(path: &Path, key: &DataKey) -> Result<Connection, StoreError> {
    let path = without_symlinks(path)?;
    match create_private(&path) {
        Err(StoreError::AlreadyExists) => refuse_plain_database(&path)?,
        created => drop(created?),
    }

    match connect(&path, key, Way::Shared) {
        // WAL dan indeksnya membutuhkan file baru, yang tidak bisa dibuat saat disk penuh. Data yang ada tetap harus
        // bisa dibaca. COSMUS hanya berjalan satu proses, jadi tidak ada penulis lain.
        Err(StoreError::Database(error)) if needs_new_files(&error) => {
            let has_wal = fs::metadata(path.with_file_name(wal_name(&path))).is_ok_and(|wal| wal.len() > 0);
            connect(&path, key, if has_wal { Way::Alone } else { Way::Frozen })
        }
        conn => conn,
    }
}

/// Cara sebuah database dibuka.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Shared,
    /// Satu koneksi dengan indeks WAL di memori, supaya baris yang belum dipindahkan ikut terbaca.
    Alone,
    /// Hanya baca, tanpa membuat file apa pun.
    Frozen,
}

fn needs_new_files(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::CannotOpen | ErrorCode::DiskFull | ErrorCode::ReadOnly | ErrorCode::SystemIoFailure)
    )
}

fn wal_name(path: &Path) -> std::ffi::OsString {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push("-wal");
    name
}

/// Path untuk URI SQLite. Selain huruf, angka, dan pemisah, semuanya ditulis sebagai byte.
fn encoded(path: &Path) -> Result<String, StoreError> {
    let path = path.to_str().ok_or_else(|| std::io::Error::from(ErrorKind::InvalidInput))?;
    let is_plain = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.');
    let mut out = String::with_capacity(path.len());
    for byte in path.as_bytes() {
        if is_plain(byte) {
            out.push(char::from(*byte));
        } else {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("%{byte:02X}"));
        }
    }
    Ok(out)
}

fn connect(path: &Path, key: &DataKey, way: Way) -> Result<Connection, StoreError> {
    let common = OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let mut conn = if way == Way::Frozen {
        let flags = common | OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI;
        Connection::open_with_flags(format!("file:{}?immutable=1", encoded(path)?), flags)?
    } else {
        Connection::open_with_flags(path, common | OpenFlags::SQLITE_OPEN_READ_WRITE)?
    };
    if way == Way::Alone {
        conn.pragma_update(None, "locking_mode", "EXCLUSIVE")?;
    }
    unlock(&conn, key)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    if way != Way::Frozen {
        conn.execute_batch("PRAGMA journal_mode = WAL;")?;
        // Transaksi yang baru menulis di tengahnya langsung gagal bila koneksi lain sedang menulis. Yang meminta giliran
        // menulis sejak awal menunggu sampai batas waktu di atas.
        conn.set_transaction_behavior(TransactionBehavior::Immediate);
    }
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA synchronous = FULL;
         PRAGMA fullfsync = ON;
         PRAGMA recursive_triggers = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA secure_delete = ON;
         PRAGMA trusted_schema = OFF;",
    )?;
    // PRAGMA yang tidak dikenal diabaikan SQLite tanpa error, jadi hasilnya dibaca ulang.
    for name in ["foreign_keys", "recursive_triggers"] {
        if conn.pragma_query_value(None, name, |row| row.get::<_, i64>(0))? != 1 {
            return Err(StoreError::EngineUnsafe);
        }
    }
    Ok(conn)
}

/// `user_version` mencatat jumlah migrasi yang sudah dijalankan pada stream ini.
fn version(conn: &Connection) -> Result<u32, StoreError> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// Berisi data dari versi COSMUS sebelumnya, yang akan dinaikkan oleh [`migrate`].
pub fn is_behind(conn: &Connection, migrations: &[&str]) -> Result<bool, StoreError> {
    Ok((1..migrations.len()).contains(&(version(conn)? as usize)))
}

pub fn migrate(conn: &Connection, migrations: &[&str]) -> Result<(), StoreError> {
    let done = version(conn)?;
    let pending = migrations.get(done as usize..).ok_or(StoreError::SchemaTooNew)?;
    for (version, sql) in (done + 1..).zip(pending) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn snapshot(source: &Connection, key: &DataKey, destination: &Path) -> Result<(), StoreError> {
    let destination = without_symlinks(destination)?;
    create_private(&destination)?;
    let mut target = Connection::open_with_flags(
        &destination,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    unlock(&target, key)?;
    // Satu langkah, sehingga penulis lain tidak membuatnya mengulang dari awal. Di mode WAL mereka tidak menunggu.
    let copying = Backup::new(source, &mut target)?;
    for _ in 0..ATTEMPTS {
        match copying.step(-1)? {
            StepResult::Done => return Ok(()),
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    Err(StoreError::Busy)
}

/// Mengirim kunci mentah, lalu membuktikannya dengan membaca skema. Error dari PRAGMA kunci sengaja tidak
/// diteruskan, karena pesan rusqlite dapat memuat SQL-nya.
fn unlock(conn: &Connection, key: &DataKey) -> Result<(), StoreError> {
    let mut sql = Zeroizing::new(String::with_capacity(96));
    sql.push_str("PRAGMA key = \"x'");
    for byte in key.expose() {
        for nibble in [byte >> 4, byte & 0xF] {
            sql.push(char::from_digit(nibble.into(), 16).expect("nibble selalu satu digit heksadesimal"));
        }
    }
    sql.push_str("'\"");
    conn.execute_batch(&sql).map_err(|_| StoreError::WrongKey)?;

    // Tanpa SQLCipher, PRAGMA kunci diabaikan dan data akan tertulis sebagai teks biasa.
    let cipher = conn.pragma_query_value(None, "cipher_version", |row| row.get::<_, String>(0));
    if cipher.is_err() {
        return Err(StoreError::EngineUnsafe);
    }
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())).map_err(|error| {
        match error.sqlite_error_code() {
            Some(ErrorCode::NotADatabase) => StoreError::WrongKey,
            _ => error.into(),
        }
    })
}

/// `SQLITE_OPEN_NOFOLLOW` menolak symlink di seluruh path, sedangkan `/var` di macOS memang symlink.
/// Foldernya diselesaikan lebih dulu, sehingga yang ditolak tinggal symlink pada file database itu sendiri.
fn without_symlinks(path: &Path) -> Result<PathBuf, StoreError> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(std::io::Error::from(ErrorKind::InvalidInput).into());
    };
    Ok(fs::canonicalize(dir)?.join(name))
}

/// Membuat file kosong yang hanya bisa dibaca pengguna OS. SQLite meniru izin ini untuk WAL dan SHM.
pub fn create_private(path: &Path) -> Result<File, StoreError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(file) => Ok(file),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(StoreError::AlreadyExists),
        Err(error) => Err(error.into()),
    }
}

fn refuse_plain_database(path: &Path) -> Result<(), StoreError> {
    let mut header = [0; 16];
    match File::open(path)?.read_exact(&mut header) {
        Ok(()) if &header == b"SQLite format 3\0" => Err(StoreError::NotEncrypted),
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => Ok(()),
        Err(error) => Err(error.into()),
    }
}
