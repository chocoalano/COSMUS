//! Model yang bisa diunduh. Daftarnya ikut rilis aplikasi dan tidak pernah diperbarui dari jaringan, karena belum ada
//! sumber yang ditandatangani. Angkanya diperiksa ulang oleh `cargo run -p cosmus-app-core --example katalog`.

use cosmus_domain::model::Needs;

/// Terakhir dicocokkan dengan Hugging Face.
pub const CHECKED_ON: &str = "26 Desember 2026";

/// Kemampuan yang disebut kartu model resminya. Katalog hanya memuat model dengan paling sedikit satu di antaranya.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skill {
    /// Berpikir bertahap sebelum menjawab.
    Reasoning,
    /// Diuji mengoperasikan tampilan komputer, misalnya di OSWorld dan ScreenSpot Pro.
    ComputerUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// Tidak berubah antar rilis.
    pub id: &'static str,
    pub title: &'static str,
    pub quantization: &'static str,
    pub license: &'static str,
    pub architecture: &'static str,
    pub repo: &'static str,
    /// Commit, bukan nama cabang, sehingga isinya tidak bisa berganti.
    pub revision: &'static str,
    pub file: &'static str,
    pub sha256: &'static str,
    pub needs: Needs,
    pub skills: &'static [Skill],
}

/// Dari yang paling ringan.
pub const ENTRIES: &[Entry] = &[
    Entry {
        id: "qwen3-0.6b",
        title: "Qwen3 0.6B",
        quantization: "Q8_0",
        license: "Apache-2.0",
        architecture: "qwen3",
        repo: "Qwen/Qwen3-0.6B-GGUF",
        revision: "23749fefcc72300e3a2ad315e1317431b06b590a",
        file: "Qwen3-0.6B-Q8_0.gguf",
        sha256: "9465e63a22add5354d9bb4b99e90117043c7124007664907259bd16d043bb031",
        needs: Needs { weights: 639_446_688, kv_per_token: 114_688, max_context: 40_960 },
        skills: &[Skill::Reasoning],
    },
    Entry {
        id: "qwen3-1.7b",
        title: "Qwen3 1.7B",
        quantization: "Q8_0",
        license: "Apache-2.0",
        architecture: "qwen3",
        repo: "Qwen/Qwen3-1.7B-GGUF",
        revision: "90862c4b9d2787eaed51d12237eafdfe7c5f6077",
        file: "Qwen3-1.7B-Q8_0.gguf",
        sha256: "061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a",
        needs: Needs { weights: 1_834_426_016, kv_per_token: 114_688, max_context: 40_960 },
        skills: &[Skill::Reasoning],
    },
    Entry {
        id: "granite-4.2-3b",
        title: "Granite 4.2 3B",
        quantization: "Q4_K_M",
        license: "Apache-2.0",
        architecture: "granite",
        repo: "ibm-granite/granite-4.2-3b-GGUF",
        revision: "c40945d71cd90f249a56985e8155551a9188dc30",
        file: "granite-4.2-3b-Q4_K_M.gguf",
        sha256: "e0406663965846ae22a403456eb826ccce5f450840491f71952f18a7cb78e7d5",
        needs: Needs { weights: 2_244_011_552, kv_per_token: 81_920, max_context: 131_072 },
        skills: &[Skill::Reasoning],
    },
    Entry {
        id: "qwen3.5-4b",
        title: "Qwen3.5 4B",
        quantization: "Q4_K_M",
        license: "Apache-2.0",
        architecture: "qwen35",
        repo: "ggml-org/Qwen3.5-4B-GGUF",
        revision: "8d43d974efc48399cb58957ad49c8b26bf5a109c",
        file: "Qwen3.5-4B-Q4_K_M.gguf",
        sha256: "217002fa8008ef4fc6d548353a3aebef055a96e6ff8e0e2c0953ef8254a89c14",
        needs: Needs { weights: 3_032_091_584, kv_per_token: 131_072, max_context: 262_144 },
        skills: &[Skill::Reasoning, Skill::ComputerUse],
    },
    Entry {
        id: "gemma-4-e2b",
        title: "Gemma 4 E2B",
        quantization: "Q4_0",
        license: "Apache-2.0",
        architecture: "gemma4",
        repo: "google/gemma-4-E2B-it-qat-q4_0-gguf",
        revision: "675cff42a74c774d6cb76f76d8eacb49b48c9b93",
        file: "gemma-4-E2B_q4_0-it.gguf",
        sha256: "fa401b55b07ee70a54c6dae3903c783a6e65064312529ea57175cb5f8dec6634",
        needs: Needs { weights: 3_349_516_256, kv_per_token: 43_008, max_context: 131_072 },
        skills: &[Skill::Reasoning],
    },
    Entry {
        id: "gemma-4-e4b",
        title: "Gemma 4 E4B",
        quantization: "Q4_0",
        license: "Apache-2.0",
        architecture: "gemma4",
        repo: "google/gemma-4-E4B-it-qat-q4_0-gguf",
        revision: "4b4a2c1d584be7264f87aac328a1bc739ce81b6c",
        file: "gemma-4-E4B_q4_0-it.gguf",
        sha256: "676c35070db6dbe52f93e9c864ee0fba4eddea94b9c875d9cb10daff453fbaee",
        needs: Needs { weights: 5_154_941_280, kv_per_token: 100_352, max_context: 131_072 },
        skills: &[Skill::Reasoning],
    },
    Entry {
        id: "gemma-4-12b",
        title: "Gemma 4 12B",
        quantization: "Q4_0",
        license: "Apache-2.0",
        architecture: "gemma4",
        repo: "google/gemma-4-12B-it-qat-q4_0-gguf",
        revision: "29d097773436b69ff9feafd636ab4cf873786537",
        file: "gemma-4-12b-it-qat-q4_0.gguf",
        sha256: "93567e57a8fe10b23569b9d9ec38cd005deedf71e29477c421a4b83f418a538b",
        needs: Needs { weights: 6_975_879_296, kv_per_token: 344_064, max_context: 262_144 },
        skills: &[Skill::Reasoning],
    },
];

pub fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| entry.id == id)
}

/// Entri yang isinya persis sama, supaya model impor yang dikenal tidak diberi label belum diverifikasi.
pub fn entry_with(sha256: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| entry.sha256 == sha256)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_model_reasons_or_operates_a_computer() {
        for entry in ENTRIES {
            assert!(!entry.skills.is_empty(), "{}", entry.id);
        }
    }
}
