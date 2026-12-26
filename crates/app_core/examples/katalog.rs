//! Mencocokkan katalog dengan Hugging Face: ukuran dan SHA-256 yang dipatok, serta header GGUF-nya. Hanya awal file
//! yang diunduh. Jalankan sebelum rilis dan setiap kali katalog berubah.

use std::process::ExitCode;

use cosmus_egress::{HubEgress, HubFile};
use cosmus_local_runtime::{
    catalog::{CHECKED_ON, ENTRIES, Entry},
    gguf::{GgufError, Header, read_header},
};

/// Header dibaca ulang setiap kali data yang terkumpul menjadi dua kali lipat.
const FIRST: usize = 1 << 20;

async fn header(hub: &HubEgress, entry: &Entry) -> Result<(Header, usize), String> {
    let size = entry.needs.weights;
    let file = HubFile::new(entry.repo, entry.revision, entry.file, entry.sha256, size)
        .map_err(|error| error.to_string())?;
    let mut download = hub.open(&file, 0).await.map_err(|error| error.to_string())?;
    let (mut start, mut next) = (Vec::new(), FIRST);
    loop {
        let chunk = download.chunk().await.map_err(|error| error.to_string())?;
        let is_last = chunk.is_none();
        start.extend(chunk.unwrap_or_default());
        if start.len() < next && !is_last {
            continue;
        }
        match read_header(&start[..], size) {
            Ok(header) => return Ok((header, start.len())),
            // Belum sampai ke akhir header.
            Err(GgufError::Truncated | GgufError::Unreadable) if !is_last => next *= 2,
            Err(error) => return Err(error.to_string()),
        }
    }
}

fn differences(entry: &Entry, header: &Header) -> Vec<String> {
    let mut found = Vec::new();
    if header.architecture != entry.architecture {
        found.push(format!("arsitektur {} di file, {} di katalog", header.architecture, entry.architecture));
    }
    if header.quantization != Some(entry.quantization) {
        found
            .push(format!("kuantisasi {:?} di file, {} di katalog", header.quantization, entry.quantization));
    }
    if header.needs != Some(entry.needs) {
        found.push(format!("kebutuhan {:?} di file, {:?} di katalog", header.needs, entry.needs));
    }
    found
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let hub = HubEgress::new(false).expect("klien unduhan");
    let mut is_same = true;
    for entry in ENTRIES {
        let result = match header(&hub, entry).await {
            Ok((header, read)) => match differences(entry, &header) {
                found if found.is_empty() => Ok(read),
                found => Err(found.join("; ")),
            },
            Err(error) => Err(error),
        };
        match result {
            Ok(read) => println!("cocok  {:<18} {:>5.1} MB dibaca", entry.id, read as f64 / 1e6),
            Err(reason) => {
                is_same = false;
                println!("BEDA   {:<18} {reason}", entry.id);
            }
        }
    }
    println!("Katalog terakhir dicocokkan pada {CHECKED_ON}.");
    if is_same { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
