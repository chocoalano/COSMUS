//! Rekaman sesi Kendali AI: gambar jendela aplikasinya, disegel satu per satu di folder `rekaman`. Folder itu tidak ikut
//! cadangan dan salinan otomatis.

use std::{collections::HashSet, fs, io::ErrorKind, path::PathBuf};

use cosmus_domain::{
    automation::SEEN_TEXT_MS,
    film::{FILM_BYTES, FRAME_BYTES, FRAMES},
    new_id,
};
use rusqlite::{OptionalExtension, params};
use serde_json::json;
use zeroize::Zeroizing;

use crate::{Actor, StoreError, Workspace};

/// Rekaman satu sesi, tanpa gambarnya.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Film {
    pub frames: usize,
    pub from_ms: i64,
    pub until_ms: i64,
}

pub struct Frame {
    pub at_ms: i64,
    /// JPEG.
    pub picture: Zeroizing<Vec<u8>>,
}

impl Workspace {
    /// Apakah sesi Kendali AI yang baru direkam. Bawaannya tidak.
    pub fn records(&self) -> Result<bool, StoreError> {
        let stored = self.conn.query_row("SELECT is_on FROM recording_settings", [], |row| row.get(0));
        Ok(stored.optional()?.unwrap_or(false))
    }

    pub fn set_records(&self, by: &Actor<'_>, is_on: bool) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO recording_settings (slot, is_on, updated_at_ms) VALUES (1, ?1, ?2) \
             ON CONFLICT (slot) DO UPDATE SET is_on = excluded.is_on, updated_at_ms = excluded.updated_at_ms",
            params![is_on, by.now_ms],
        )?;
        self.allowed(&tx, by, "film.set", ("workspace", &self.id()?), json!({ "on": is_on }))?;
        Ok(tx.commit()?)
    }

    /// Menyimpan satu gambar. `false` bila rekamannya sudah penuh.
    pub fn keep_frame(&self, run_id: &str, picture: &[u8], now_ms: i64) -> Result<bool, StoreError> {
        if picture.is_empty() || picture.len() > FRAME_BYTES {
            return Err(StoreError::InvalidState);
        }
        let taken = "SELECT count(*), coalesce(max(number), 0), coalesce(sum(bytes), 0) FROM recording_frames \
                     WHERE run_id = ?1";
        let (count, last, bytes): (usize, usize, usize) = self
            .conn
            .prepare_cached(taken)?
            .query_row([run_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        if count >= FRAMES || bytes + picture.len() > FILM_BYTES {
            return Ok(false);
        }
        // Barisnya lebih dulu, supaya pembersihan di koneksi lain tidak menganggap berkasnya tertinggal.
        let id = new_id();
        self.conn.execute(
            "INSERT INTO recording_frames (id, run_id, number, bytes, at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, run_id, last + 1, picture.len(), now_ms],
        )?;
        if let Err(error) = self.seal_in(&self.films(), &id, picture) {
            self.conn.execute("DELETE FROM recording_frames WHERE id = ?1", [&id])?;
            return Err(error);
        }
        Ok(true)
    }

    /// Kosong bila sesinya tidak direkam, atau rekamannya sudah dihapus.
    pub fn film(&self, run_id: &str) -> Result<Option<Film>, StoreError> {
        let film = "SELECT count(*), min(at_ms), max(at_ms) FROM recording_frames WHERE run_id = ?1";
        let film = self.conn.prepare_cached(film)?.query_row([run_id], |row| {
            let frames = row.get(0)?;
            if frames == 0 {
                return Ok(None);
            }
            Ok(Some(Film { frames, from_ms: row.get(1)?, until_ms: row.get(2)? }))
        })?;
        Ok(film)
    }

    /// Gambar ke-`number`, mulai dari 1.
    pub fn frame(&self, run_id: &str, number: usize) -> Result<Frame, StoreError> {
        let found: Option<(String, i64)> = self
            .conn
            .prepare_cached("SELECT id, at_ms FROM recording_frames WHERE run_id = ?1 AND number = ?2")?
            .query_row(params![run_id, number], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let (id, at_ms) = found.ok_or(StoreError::Missing)?;
        Ok(Frame { at_ms, picture: self.open_in(&self.films(), &id)? })
    }

    pub fn remove_film(&self, by: &Actor<'_>, run_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if tx.execute("DELETE FROM recording_frames WHERE run_id = ?1", [run_id])? == 0 {
            return Err(StoreError::Missing);
        }
        self.allowed(&tx, by, "film.remove", ("run", run_id), json!({}))?;
        tx.commit()?;
        self.sweep_films()
    }

    /// Menghapus rekaman yang lewat masa simpannya, dan berkas yang barisnya sudah tidak ada.
    pub fn purge_films(&self, now_ms: i64) -> Result<usize, StoreError> {
        let removed = self.conn.execute(
            "DELETE FROM recording_frames WHERE run_id IN ( \
               SELECT run_id FROM recording_frames GROUP BY run_id HAVING max(at_ms) < ?1)",
            [now_ms - SEEN_TEXT_MS],
        )?;
        self.sweep_films()?;
        Ok(removed)
    }

    /// Berkas tanpa baris berasal dari rekaman yang dihapus.
    pub(crate) fn sweep_films(&self) -> Result<(), StoreError> {
        let files = match fs::read_dir(self.films()) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            files => files?,
        };
        let known: HashSet<String> = self
            .conn
            .prepare_cached("SELECT id FROM recording_frames")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for file in files {
            let file = file?;
            let name = file.file_name();
            // Yang sedang ditulis masih berakhiran `.part`.
            let id = name.to_string_lossy();
            if !known.contains(id.trim_end_matches(".part")) {
                fs::remove_file(file.path())?;
            }
        }
        Ok(())
    }

    fn films(&self) -> PathBuf {
        self.artifacts.with_file_name("rekaman")
    }
}
