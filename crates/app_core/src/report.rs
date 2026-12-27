//! Laporan riwayat aktivitas untuk dibaca di luar COSMUS. Judul tugas, nama anggota, dan isi pekerjaan tidak ikut.

use std::fmt::Write as _;

use chrono::{DateTime, FixedOffset, SecondsFormat};
use cosmus_documents::{csv, tables};
use cosmus_domain::{legible, work::Ability};
use cosmus_storage_sqlite::{Activity, ActivityFilter, StoreError, Subject};

use crate::{AppError, AppService};

/// Riwayat disimpan 90 hari, jadi batas ini hanya menahan ruang kerja yang luar biasa sibuk.
const MOST_ROWS: usize = 50_000;
const WIB_SECONDS: i32 = 7 * 3_600;

/// Bentuk sebuah hasil di luar COSMUS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultForm {
    /// Seluruh hasilnya, sebagai teks atau Markdown.
    Text,
    /// Satu tabel di dalamnya sebagai CSV, dihitung dari nol.
    Table(usize),
}

impl AppService {
    /// Isi satu hasil untuk disimpan orangnya sebagai file. Siapa pun yang boleh membacanya boleh menyimpannya, dan
    /// penyimpanannya tercatat.
    pub fn export_result(&self, run_id: &str, form: ResultForm) -> Result<String, AppError> {
        self.change(Ability::Read, "result.export", |workspace, by| {
            let text = legible(&workspace.result_text(run_id)?);
            let (name, content) = match form {
                ResultForm::Text => ("text", text),
                ResultForm::Table(at) => ("csv", tables(&text).get(at).map(csv).ok_or(StoreError::Missing)?),
            };
            workspace.record_result_export(by, run_id, name)?;
            Ok(content)
        })
    }

    /// CSV dari riwayat yang lolos saringan, di semua halaman. `words` memberi kalimat tindakan dan hasilnya.
    pub fn history_report(
        &self,
        filter: &ActivityFilter,
        words: impl Fn(&Activity) -> (String, String),
    ) -> Result<String, AppError> {
        let filter = ActivityFilter { page: 0, per_page: MOST_ROWS, ..filter.clone() };
        let entries = self.change(Ability::ExportHistory, "history.export", |workspace, by| {
            let entries = workspace.activities(&filter)?.entries;
            workspace.record_export(by, entries.len())?;
            Ok(entries)
        })?;
        let mut csv =
            String::from("\u{feff}waktu_wib,pelaku,agen,tindakan,hasil,kode,jenis_objek,id_objek\r\n");
        for entry in &entries {
            let (action, outcome) = words(entry);
            let (kind, id) = match &entry.subject {
                Subject::Task { run_id: Some(run), .. } => ("run", Some(run.as_str())),
                Subject::Task { task_id, .. } => ("tugas", Some(task_id.as_str())),
                Subject::Flow(id) => ("run_otomasi", Some(id.as_str())),
                Subject::Other(kind, id) => (kind.as_str(), id.as_deref()),
            };
            // Nama anggota bisa berupa alamat email, jadi hanya potongan ID yang ditulis.
            let actor = entry.actor_id.as_deref().map_or_else(
                || "COSMUS".to_owned(),
                |id| format!("anggota-{}", id.chars().take(8).collect::<String>()),
            );
            let fields = [
                &moment(entry.at_ms),
                &actor,
                entry.agent.as_deref().unwrap_or_default(),
                &action,
                &outcome,
                entry.code.as_deref().unwrap_or_default(),
                kind,
                id.unwrap_or_default(),
            ];
            let fields: Vec<String> = fields.into_iter().map(field).collect();
            let _ = write!(csv, "{}\r\n", fields.join(","));
        }
        Ok(csv)
    }
}

fn moment(at_ms: i64) -> String {
    let wib = FixedOffset::east_opt(WIB_SECONDS).expect("WIB berada di UTC+7");
    DateTime::from_timestamp_millis(at_ms)
        .map(|at| at.with_timezone(&wib).to_rfc3339_opts(SecondsFormat::Secs, false))
        .unwrap_or_default()
}

/// Nama agen bebas diisi pengguna. Yang diawali tanda rumus dijadikan teks, supaya tidak dijalankan aplikasi tabel.
fn field(text: &str) -> String {
    let guard = if text.starts_with(['=', '+', '-', '@', '\t']) { "'" } else { "" };
    format!("\"{guard}{}\"", text.replace('"', "\"\""))
}
