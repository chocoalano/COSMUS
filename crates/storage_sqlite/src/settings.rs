//! Pengaturan perangkat dan kantor. Yang belum pernah diubah memakai nilai bawaan.

use cosmus_domain::{OfficeView, Theme};
use rusqlite::{OptionalExtension, params};
use serde_json::json;

use crate::{Outcome, Registry, StoreError, Workspace};

/// Berlaku untuk seluruh perangkat, juga sebelum ada yang masuk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceSettings {
    /// 1 sampai 60. Kunci otomatis tidak bisa dimatikan.
    pub lock_after_minutes: u8,
    pub theme: Theme,
    /// 1 sampai 60. Model yang menganggur selama ini dilepas dari memori.
    pub unload_model_after_minutes: u8,
    /// Tetap menyala saat jendelanya ditutup, supaya Telegram tetap dilayani.
    pub keep_running: bool,
    /// Pemberitahuan OS dan lencana Dock. Isinya hanya jumlah.
    pub notifies: bool,
    /// Suara peringatan OS bersama pemberitahuannya.
    pub notify_sound: bool,
    /// Hasil tugas yang instruksinya didikte dibacakan begitu siap.
    pub reads_dictated: bool,
    /// Tempat tiap langkah Kendali AI ditandai sebentar di layar sebelum dikerjakan.
    pub is_calm: bool,
}

impl Default for DeviceSettings {
    fn default() -> Self {
        Self {
            lock_after_minutes: 15,
            // Profil uji coba memakai gaya layar perkenalan, yang gelap.
            theme: if cfg!(feature = "pilot") { Theme::Dark } else { Theme::System },
            unload_model_after_minutes: 5,
            keep_running: false,
            notifies: true,
            notify_sound: false,
            reads_dictated: false,
            is_calm: false,
        }
    }
}

/// Panduan awal yang selesai satu kali per perangkat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuidePart {
    /// Persiapan wajib sebelum menu lainnya terbuka.
    Setup,
    /// Tur menu, selesai atau dilewati.
    Tour,
}

impl GuidePart {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Setup => "setup",
            Self::Tour => "tour",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Guide {
    pub is_set_up: bool,
    pub is_toured: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfficePreferences {
    pub view: OfficeView,
    pub reduce_motion: bool,
    /// Tingkat dan XP agen tampil di kantor.
    pub show_xp: bool,
    pub version: i64,
}

impl Registry {
    pub fn device_settings(&self) -> Result<DeviceSettings, StoreError> {
        let sql = "SELECT lock_after_minutes, theme, unload_model_after_minutes, keep_running, notifies, \
                   notify_sound, reads_dictated, is_calm FROM device_settings";
        let stored = self.conn.query_row(sql, [], |row| {
            Ok(DeviceSettings {
                lock_after_minutes: row.get(0)?,
                theme: Theme::parse(row.get_ref(1)?.as_str()?).unwrap_or_default(),
                unload_model_after_minutes: row.get(2)?,
                keep_running: row.get(3)?,
                notifies: row.get(4)?,
                notify_sound: row.get(5)?,
                reads_dictated: row.get(6)?,
                is_calm: row.get(7)?,
            })
        });
        Ok(stored.optional()?.unwrap_or_default())
    }

    pub fn save_device_settings(
        &self,
        principal_id: &str,
        session_id: &str,
        settings: &DeviceSettings,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let DeviceSettings {
            lock_after_minutes,
            theme,
            unload_model_after_minutes,
            keep_running,
            notifies,
            notify_sound,
            reads_dictated,
            is_calm,
        } = *settings;
        if [lock_after_minutes, unload_model_after_minutes].iter().any(|minutes| !(1..=60).contains(minutes))
        {
            return Err(StoreError::InvalidSetting);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO device_settings (slot, lock_after_minutes, theme, changed_by, updated_at_ms, \
             unload_model_after_minutes, keep_running, notifies, notify_sound, reads_dictated, is_calm) \
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                lock_after_minutes,
                theme.as_str(),
                principal_id,
                now_ms,
                unload_model_after_minutes,
                keep_running,
                notifies,
                notify_sound,
                reads_dictated,
                is_calm
            ],
        )?;
        let details = json!({
            "lock_after_minutes": lock_after_minutes,
            "theme": theme.as_str(),
            "unload_model_after_minutes": unload_model_after_minutes,
            "keep_running": keep_running,
            "notifies": notifies,
            "notify_sound": notify_sound,
            "reads_dictated": reads_dictated,
            "is_calm": is_calm,
        });
        self.record(
            &tx,
            Some(principal_id),
            Some(session_id),
            "device.settings_changed",
            Outcome::Allowed,
            details,
            now_ms,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Terpisah dari [`DeviceSettings`], karena perkenalan selesai sebelum ada akun yang bisa dicatat.
    pub fn has_seen_intro(&self) -> Result<bool, StoreError> {
        Ok(self.conn.prepare("SELECT 1 FROM device_intro")?.exists([])?)
    }

    pub fn intro_was_seen(&self, now_ms: i64) -> Result<(), StoreError> {
        let sql = "INSERT INTO device_intro (slot, seen_at_ms) VALUES (1, ?1) ON CONFLICT DO NOTHING";
        self.conn.execute(sql, [now_ms])?;
        Ok(())
    }

    /// Panduan awal yang sudah selesai di perangkat ini.
    pub fn guide(&self) -> Result<Guide, StoreError> {
        let is_done = |part: GuidePart| {
            self.conn.prepare("SELECT 1 FROM device_guide WHERE part = ?1")?.exists([part.as_str()])
        };
        Ok(Guide { is_set_up: is_done(GuidePart::Setup)?, is_toured: is_done(GuidePart::Tour)? })
    }

    pub fn guide_finished(&self, part: GuidePart, now_ms: i64) -> Result<(), StoreError> {
        let sql = "INSERT INTO device_guide (part, done_at_ms) VALUES (?1, ?2) ON CONFLICT DO NOTHING";
        self.conn.execute(sql, params![part.as_str(), now_ms])?;
        Ok(())
    }
}

impl Workspace {
    pub fn office_preferences(&self) -> Result<OfficePreferences, StoreError> {
        self.conn
            .query_row(
                "SELECT office_view, reduce_motion, show_xp, version FROM workspace_preferences",
                [],
                |row| {
                    Ok(OfficePreferences {
                        view: OfficeView::parse(&row.get::<_, String>(0)?).unwrap_or_default(),
                        reduce_motion: row.get(1)?,
                        show_xp: row.get(2)?,
                        version: row.get(3)?,
                    })
                },
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }

    /// `wanted.version` adalah versi yang tadi dibaca. Mengembalikan nilai dengan versi barunya.
    pub fn save_office_preferences(
        &self,
        wanted: &OfficePreferences,
        now_ms: i64,
    ) -> Result<OfficePreferences, StoreError> {
        let changed = self.conn.execute(
            "UPDATE workspace_preferences SET office_view = ?1, reduce_motion = ?2, show_xp = ?3, \
             version = version + 1, updated_at_ms = ?4 WHERE version = ?5",
            params![wanted.view.as_str(), wanted.reduce_motion, wanted.show_xp, now_ms, wanted.version],
        )?;
        if changed == 0 {
            return Err(StoreError::VersionConflict);
        }
        Ok(OfficePreferences { version: wanted.version + 1, ..*wanted })
    }
}
