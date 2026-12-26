//! Model tiruan yang menyusun rencana untuk aplikasi dengan tulisan `Judul`, sesuatu, lalu `Kirim`.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use cosmus_ai_gateway::{Answer, Counted, InferenceGateway, Model, Reply, Request, Simulator};

const PLAN: &str = r#"{"langkah":[{"aksi":"isi","nomor":1,"letak":"kanan","teks":"Laporan akhir"},{"aksi":"tekan","nomor":3,"tanda":"Terkirim"}]}"#;

/// Model yang menjawab rencana yang sama, sampai disuruh menjawab yang lain.
pub struct Planner {
    inner: Simulator,
    calls: Mutex<usize>,
    answer: Mutex<String>,
}

impl Planner {
    pub fn new() -> Arc<Self> {
        let answer = Mutex::new(PLAN.into());
        Arc::new(Self { inner: Simulator::new(Duration::ZERO), calls: Mutex::new(0), answer })
    }

    pub fn says(&self, answer: Option<&str>) {
        *self.answer.lock().unwrap() = answer.unwrap_or(PLAN).into();
    }

    pub fn calls(&self) -> usize {
        *self.calls.lock().unwrap()
    }
}

impl InferenceGateway for Planner {
    fn models(&self) -> Vec<Model> {
        self.inner.models()
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.inner.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, _: &'a str, _: &'a Request) -> Reply<'a> {
        *self.calls.lock().unwrap() += 1;
        let text = self.answer.lock().unwrap().clone();
        Box::pin(async move { Answer { text: Ok(text), partial: None, usage: None } })
    }
}
