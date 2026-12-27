//! Mikrofon dan pembaca suara tiruan. Yang terdengar ditulis tesnya.

use std::sync::{Mutex, MutexGuard};

use cosmus_app_core::Hearing;
use cosmus_voice::{Ends, Heard, Hears, Voice};

pub struct State {
    pub hearing: Hearing,
    /// Keadaannya sesudah disiapkan.
    pub prepared: Hearing,
    pub can_read: bool,
    /// Kata terakhir yang baru keluar sesudah mikrofonnya dimatikan.
    pub last_words: Option<String>,
    /// Pengenalnya tidak pernah menjawab lagi sesudah dihentikan.
    pub hangs: bool,
    /// Berapa kali mikrofonnya terbuka, disiapkan, dan dibacakan apa saja.
    pub listens: usize,
    pub prepares: usize,
    pub read: Vec<String>,
    hears: Option<Hears>,
    ends: Option<Ends>,
}

pub struct FakeVoice(Mutex<State>);

impl Default for FakeVoice {
    fn default() -> Self {
        Self(Mutex::new(State {
            hearing: Hearing::Ready,
            prepared: Hearing::Ready,
            can_read: true,
            last_words: None,
            hangs: false,
            listens: 0,
            prepares: 0,
            read: Vec::new(),
            hears: None,
            ends: None,
        }))
    }
}

impl FakeVoice {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    /// Seluruh yang terdengar sejauh ini. Diam bila mikrofonnya mati.
    pub fn says(&self, whole: &str) {
        self.tells(Heard::Text(whole.into()));
    }

    pub fn breaks(&self) {
        self.tells(Heard::Failed);
        self.stop();
    }

    fn tells(&self, news: Heard) {
        if let Some(hears) = &mut self.state().hears {
            hears(news);
        }
    }

    pub fn is_listening(&self) -> bool {
        self.state().hears.is_some()
    }

    pub fn is_reading(&self) -> bool {
        self.state().ends.is_some()
    }
}

impl Voice for FakeVoice {
    fn hearing(&self) -> Hearing {
        self.state().hearing
    }

    fn prepare(&self) -> Hearing {
        let mut state = self.state();
        state.prepares += 1;
        state.hearing = state.prepared;
        state.hearing
    }

    fn listen(&self, hears: Hears) -> bool {
        let mut state = self.state();
        assert!(state.ends.is_none(), "mikrofonnya terbuka selagi membacakan");
        // Di macOS, membukanya sebelum siap memunculkan dialog izin.
        assert_eq!(state.hearing, Hearing::Ready, "mikrofonnya dibuka sebelum siap");
        if state.hears.is_some() {
            return false;
        }
        state.listens += 1;
        state.hears = Some(hears);
        true
    }

    fn stop(&self) {
        let mut state = self.state();
        if state.hangs {
            return;
        }
        let last = state.last_words.take();
        if let Some(mut hears) = state.hears.take() {
            if let Some(last) = last {
                hears(Heard::Text(last));
            }
            hears(Heard::Ended);
        }
    }

    fn can_read(&self) -> bool {
        self.state().can_read
    }

    fn read(&self, text: &str, ends: Ends) -> bool {
        let mut state = self.state();
        assert!(state.hears.is_none(), "membacakan selagi mikrofonnya terbuka");
        if !state.can_read {
            return false;
        }
        state.read.push(text.into());
        if let Some(before) = state.ends.replace(ends) {
            before();
        }
        true
    }

    fn hush(&self) {
        if let Some(ends) = self.state().ends.take() {
            ends();
        }
    }
}
