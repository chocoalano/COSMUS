//! Pembaca Server-Sent Events. Hanya baris `data` yang dipakai, karena jenis peristiwanya juga ada di isinya.

use super::CloudError;

#[derive(Default)]
pub(super) struct Lines {
    /// Baris yang belum lengkap.
    rest: Vec<u8>,
    data: Vec<String>,
}

impl Lines {
    /// Isi peristiwa yang menjadi lengkap oleh potongan ini.
    pub(super) fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>, CloudError> {
        let mut events = Vec::new();
        self.rest.extend_from_slice(chunk);
        let mut start = 0;
        while let Some(length) = self.rest[start..].iter().position(|byte| *byte == b'\n') {
            let line = &self.rest[start..start + length];
            let line = std::str::from_utf8(line.strip_suffix(b"\r").unwrap_or(line))
                .map_err(|_| CloudError::Unexpected)?;
            start += length + 1;
            if line.is_empty() {
                if !self.data.is_empty() {
                    events.push(self.data.join("\n"));
                    self.data.clear();
                }
            } else if let Some(data) = line.strip_prefix("data:") {
                self.data.push(data.strip_prefix(' ').unwrap_or(data).to_owned());
            }
        }
        self.rest.drain(..start);
        Ok(events)
    }
}
