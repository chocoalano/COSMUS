//! Pekerjaan yang disetujui menjadi pengetahuan proyeknya, dan tugas berikutnya yang membahas hal yang sama merujuknya.
//! Semuanya di database ini, tanpa model.

use std::{cmp::Reverse, collections::BTreeSet};

use cosmus_domain::{new_id, work::ExecutionKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::{
    Actor, Limits, Source, StoreError, Workspace,
    chat::orders_in,
    documents::check_text,
    hex_digest,
    work::{StoredTask, stored_task},
};

/// Cuplikan yang disertakan tanpa dipilih orangnya.
const RECALLED: usize = 3;
const RECALLED_CHARS: usize = 2_000;
/// Lebih pendek dari ini tidak lagi menjelaskan apa pun.
const LEAST_CHARS: usize = 400;
/// Yang dibaca sebelum kata pertama yang cocok, supaya awal kalimatnya ikut.
const LEAD_CHARS: usize = 200;
/// Semua bahan dalam byte, dengan rujukannya. Sesudah ini rujukan tidak ditambahkan lagi.
const FULL_BYTES: usize = 24_000;
/// Kalimat COSMUS sendiri di tiap permintaan.
const OWN_BYTES: usize = 3_000;
/// Dokumen yang dinilai, dari yang paling cocok menurut pencariannya.
const CANDIDATES: usize = 40;
const WORDS: usize = 24;
const WORD_CHARS: usize = 4;
/// Kata yang ada di hampir semua tugas, jadi tidak menunjukkan apa pun tentang isinya.
const COMMON: [&str; 44] = [
    "adalah", "agar", "agen", "akan", "anda", "antara", "atau", "bisa", "buat", "buatkan", "coba", "dalam",
    "dapat", "dari", "dengan", "harus", "hasil", "ingin", "jangan", "juga", "kami", "karena", "kepada",
    "kerjakan", "lalu", "laporan", "minta", "oleh", "pada", "para", "saja", "sampai", "satu", "saya",
    "sebagai", "sebuah", "semua", "setiap", "tentang", "tidak", "tolong", "tugas", "untuk", "yang",
];

impl Workspace {
    /// Dipanggil di transaksi yang menyetujui hasilnya. Yang tidak bisa menjadi dokumen dilewati, supaya tidak menahan
    /// keputusan orangnya.
    pub(crate) fn learn(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        task_id: &str,
        run_id: &str,
    ) -> Result<(), StoreError> {
        // Usulan langkah menjadi workflow, bukan bacaan.
        let is_plan = tx.prepare_cached("SELECT 1 FROM plan_offers WHERE task_id = ?1")?.exists([task_id])?;
        let text: Option<String> = tx
            .prepare_cached("SELECT result_text FROM task_results WHERE run_id = ?1")?
            .query_row([run_id], |row| row.get(0))
            .optional()?;
        let Some(text) = text.filter(|text| !is_plan && check_text(text).is_ok()) else { return Ok(()) };
        // Pembagian tugas belum mengerjakan apa pun. Hasil tiap tugasnya yang disimpan.
        if !orders_in(tx, &text)?.is_empty() {
            return Ok(());
        }
        let task = stored_task(tx, task_id, None)?;
        let id = new_id();
        tx.execute(
            "INSERT INTO documents (id, project_id, title, source_kind, created_at_ms) \
             VALUES (?1, ?2, ?3, 'markdown', ?4)",
            params![id, task.project_id, task.title, by.now_ms],
        )?;
        let written = (&*text, &*hex_digest(&text));
        self.insert_version(tx, by, "document.learn", (&id, &task.project_id), 1, written)?;
        tx.execute("INSERT INTO learned_documents (document_id, task_id) VALUES (?1, ?2)", [&*id, task_id])?;
        Ok(())
    }

    /// Tugas baru merujuk hasil yang sudah disetujui.
    pub fn recalls(&self) -> Result<bool, StoreError> {
        recalls(&self.conn)
    }

    pub fn set_recalls(&self, by: &Actor<'_>, is_on: bool) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO knowledge_settings (slot, recalls, updated_at_ms) VALUES (1, ?1, ?2) \
             ON CONFLICT (slot) DO UPDATE SET recalls = excluded.recalls, updated_at_ms = excluded.updated_at_ms",
            params![is_on, by.now_ms],
        )?;
        self.allowed(&tx, by, "knowledge.recall", ("workspace", &self.id()?), json!({ "on": is_on }))?;
        Ok(tx.commit()?)
    }
}

fn recalls(conn: &Connection) -> Result<bool, StoreError> {
    let stored = conn.query_row("SELECT recalls FROM knowledge_settings", [], |row| row.get(0));
    Ok(stored.optional()?.unwrap_or(true))
}

/// Karakter yang masih boleh ditambahkan sebagai rujukan. `snapshot` memuat permintaannya, dan `results` adalah run yang
/// hasilnya ikut dikirim. Satu token dianggap dua byte, lebih sedikit dari sebenarnya.
pub(crate) fn room<'a>(
    tx: &Connection,
    limits: Limits,
    snapshot: &Value,
    results: impl Iterator<Item = &'a str>,
) -> Result<usize, StoreError> {
    let mut length =
        tx.prepare_cached("SELECT octet_length(result_text) FROM task_results WHERE run_id = ?1")?;
    let mut used = OWN_BYTES + snapshot.to_string().len();
    for run_id in results {
        used += length.query_row([run_id], |row| row.get::<_, usize>(0)).optional()?.unwrap_or_default();
    }
    let limit = usize::try_from(limits.input_tokens).unwrap_or_default().saturating_mul(2);
    Ok(limit.min(FULL_BYTES).saturating_sub(used))
}

/// Bagian dari hasil lain di proyek yang sama yang membahas hal yang sama dengan tugas itu, yang paling cocok lebih dulu.
/// `run_id` membatasinya pada yang dipelajari sebelum run itu disusun, sehingga pengiriman yang sudah ditanyakan tetap
/// sama isinya. Kosong bila dimatikan, atau bila bahannya sudah ditentukan: checklist memeriksa bahan yang dipilih,
/// sedangkan laporan dan balasan hanya boleh memuat yang baru dibaca.
pub(crate) fn recalled(
    tx: &Connection,
    (task_id, task): (&str, &StoredTask),
    run_id: &str,
    room: usize,
) -> Result<Vec<Source>, StoreError> {
    let has_own = "SELECT 1 FROM plan_offers WHERE task_id = ?1 UNION ALL SELECT 1 FROM flow_reports WHERE task_id = ?1";
    if room < LEAST_CHARS
        || task.template.kind() != ExecutionKind::Model
        || !recalls(tx)?
        || tx.prepare_cached(has_own)?.exists([task_id])?
    {
        return Ok(Vec::new());
    }
    let about = telling(&task.title);
    let mut words = about.clone();
    words.extend(telling(&task.instructions));
    // Kata di judul lebih dulu, karena jumlah yang dicari dibatasi.
    let others = words.difference(&about);
    let query: Vec<_> = about.iter().chain(others).take(WORDS).map(|word| format!("\"{word}\"")).collect();
    if query.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = tx.prepare_cached(
        "SELECT v.id, v.content_text, d.title FROM document_fts f JOIN document_versions v ON v.id = f.version_id \
         JOIN documents d ON d.id = v.document_id JOIN learned_documents l ON l.document_id = d.id \
         WHERE document_fts MATCH ?1 AND d.project_id = ?2 AND d.deleted_at_ms IS NULL AND d.id < ?3 \
         AND l.task_id <> ?4 AND v.version_number = \
           (SELECT max(version_number) FROM document_versions WHERE document_id = d.id) \
         AND l.task_id NOT IN (SELECT prerequisite_task_id FROM task_dependencies WHERE task_id = ?4) \
         ORDER BY f.rank, v.id LIMIT ?5",
    )?;
    let query = format!("content : ({})", query.join(" OR "));
    let rows = statement.query_map(params![query, task.project_id, run_id, task_id, CANDIDATES], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
    })?;
    let mut found = Vec::new();
    for row in rows {
        let (version_id, text, name) = row?;
        let said: BTreeSet<_> = tokens(&text).map(|(_, word)| word).chain(telling(&name)).collect();
        let shared = |words: &BTreeSet<String>| words.intersection(&said).count();
        let fit = (shared(&about), shared(&words));
        // Satu kata yang sama belum berarti hal yang sama.
        if fit.0 >= 2 || fit.1 >= 4 {
            found.push((Reverse(fit), Reverse(version_id), text));
        }
    }
    // Yang sama cocoknya: yang terbaru lebih dulu.
    found.sort();
    let mut room = room;
    let mut sources = Vec::new();
    for (_, Reverse(version_id), text) in found.into_iter().take(RECALLED) {
        if room < LEAST_CHARS {
            break;
        }
        let (start, end) = part(&text, &words, room.min(RECALLED_CHARS));
        room -= end - start;
        sources.push(Source { version_id, start, end });
    }
    Ok(sources)
}

/// Kata yang menunjukkan isi sebuah teks.
fn telling(text: &str) -> BTreeSet<String> {
    let is_telling = |word: &String| {
        word.chars().count() >= WORD_CHARS && !COMMON.contains(&word.as_str())
            || word.chars().any(|letter| letter.is_ascii_digit()) && word.chars().count() > 1
    };
    tokens(text).map(|(_, word)| word).filter(is_telling).collect()
}

/// Tiap kata dalam huruf kecil dan nomor karakter awalnya.
fn tokens(text: &str) -> impl Iterator<Item = (usize, String)> {
    let mut letters = text.chars().enumerate().peekable();
    std::iter::from_fn(move || {
        let start = loop {
            let (at, letter) = letters.peek()?;
            if letter.is_alphanumeric() {
                break *at;
            }
            letters.next();
        };
        let mut word = String::new();
        while let Some((_, letter)) = letters.next_if(|(_, letter)| letter.is_alphanumeric()) {
            word.extend(letter.to_lowercase());
        }
        Some((start, word))
    })
}

/// Awal dan akhir bagian yang memuat kata pertama yang cocok, dalam nomor karakter. Mulai dari awal baris bila dekat.
fn part(text: &str, words: &BTreeSet<String>, most: usize) -> (usize, usize) {
    let length = text.chars().count();
    if length <= most {
        return (0, length);
    }
    let first = tokens(text).find(|(_, word)| words.contains(word)).map_or(0, |(at, _)| at);
    let from = first.saturating_sub(LEAD_CHARS).min(length - most);
    let line = text.chars().skip(from).take(first.saturating_sub(from)).position(|letter| letter == '\n');
    let start = if from == 0 { 0 } else { from + line.map_or(0, |at| at + 1) };
    (start, (start + most).min(length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_result_is_quoted_around_what_matches() {
        let words = telling("Harga kopi");
        assert_eq!(part("Harga kopi Rp18.000.", &words, 2_000), (0, 20));
        let long = format!("{}\nHarga kopi susu.\n{}", "a é ".repeat(900), "z ".repeat(3_000));
        let (start, end) = part(&long, &words, 2_000);
        let quoted: String = long.chars().skip(start).take(end - start).collect();
        assert!(quoted.starts_with("Harga kopi susu."), "{}", &quoted[..20]);
        assert_eq!(end - start, 2_000);
        let last = format!("{}\nHarga kopi.", "a é ".repeat(900));
        let (start, end) = part(&last, &words, 2_000);
        assert!(end <= last.chars().count() && start < end);
        assert!(last.chars().skip(start).take(end - start).collect::<String>().contains("Harga kopi."));
    }

    #[test]
    fn ordinary_words_tell_nothing() {
        assert!(telling("Tolong buatkan laporan untuk saya dari semua").is_empty());
        assert_eq!(telling("Stok 40 kg di Malang").into_iter().collect::<Vec<_>>(), ["40", "malang", "stok"]);
    }
}
