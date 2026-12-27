//! Pesan antara `cosmus-mcp` dan COSMUS: satu objek JSON di tiap baris.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Baris pertama dari tiap sambungan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    /// ID sambungan yang ditulis orangnya di konfigurasi agennya.
    pub guest: String,
}

/// Yang bisa diminta. Daftarnya tertutup, dan tidak ada yang menyetujui. Yang tanpa isian tetap ditulis `{}`, karena
/// hanya bentuk itu yang membuat serde menolak isian yang tidak dikenal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case", deny_unknown_fields)]
pub enum Ask {
    ListApps {},
    StartSession {
        app: String,
        goal: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        steps: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        minutes: Option<u8>,
    },
    /// Bentuknya sama dengan jawaban model di Kendali AI, dan dinilai dengan cara yang sama.
    TakeSteps {
        turn: Value,
    },
    SessionStatus {},
    /// Langkah sesinya sesudah nomor itu.
    SessionEvents {
        #[serde(default)]
        after: usize,
    },
    StopSession {},
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub id: u64,
    pub what: Ask,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub id: u64,
    pub text: String,
    #[serde(default)]
    pub is_error: bool,
}

/// Isinya bisa berasal dari aplikasi orangnya, jadi tidak ikut tercetak.
impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Answer({}, {} byte, is_error: {})", self.id, self.text.len(), self.is_error)
    }
}
