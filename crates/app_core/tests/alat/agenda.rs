//! Kalender dan Pengingat tiruan. Setiap pembacaan dan permintaan izin tercatat.

use std::{
    ops::Range,
    sync::{Mutex, MutexGuard},
};

use cosmus_platform_bridge::{Agenda, AgendaAccess, AgendaItem, AgendaKind, BridgeError};

pub struct Book {
    pub access: AgendaAccess,
    pub items: Vec<(AgendaKind, AgendaItem)>,
    pub asked: Vec<AgendaKind>,
    pub reads: Vec<(AgendaKind, Range<i64>)>,
    /// Dijalankan sesudah isinya dibaca dan sebelum sampai ke COSMUS.
    pub after_read: Option<Box<dyn FnOnce() + Send>>,
    /// Dijalankan satu kali saat penjaga kunci menanyakan izinnya, sesudah isi ruang kerjanya dibaca.
    pub before_access: Option<Box<dyn FnOnce() + Send>>,
}

pub struct FakeAgenda {
    book: Mutex<Book>,
}

impl Default for FakeAgenda {
    /// Perangkat yang belum pernah ditanya.
    fn default() -> Self {
        let book = Book {
            access: AgendaAccess::NotAsked,
            items: Vec::new(),
            asked: Vec::new(),
            reads: Vec::new(),
            after_read: None,
            before_access: None,
        };
        Self { book: Mutex::new(book) }
    }
}

impl FakeAgenda {
    pub fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap()
    }

    pub fn add(&self, kind: AgendaKind, id: &str, title: &str, at_ms: i64) {
        self.book().items.push((kind, AgendaItem { id: id.into(), title: title.into(), at_ms }));
    }
}

impl Agenda for FakeAgenda {
    fn access(&self, _: AgendaKind) -> AgendaAccess {
        // Hanya penjaga kunci yang ditahan, supaya pekerjaan orangnya tetap berjalan.
        let is_keeper = std::thread::current().name() == Some("cosmus-kunci");
        let hold = if is_keeper { self.book().before_access.take() } else { None };
        if let Some(hold) = hold {
            hold();
        }
        self.book().access
    }

    fn request(&self, kind: AgendaKind) -> Result<(), BridgeError> {
        self.book().asked.push(kind);
        Ok(())
    }

    fn between(&self, kind: AgendaKind, window: Range<i64>) -> Result<Vec<AgendaItem>, BridgeError> {
        let mut book = self.book();
        book.reads.push((kind, window.clone()));
        if book.access != AgendaAccess::Granted {
            return Err(BridgeError::PermissionMissing);
        }
        let is_meant = |(of, item): &&(AgendaKind, AgendaItem)| *of == kind && window.contains(&item.at_ms);
        let items = book.items.iter().filter(is_meant).map(|(_, item)| item.clone()).collect();
        let after = book.after_read.take();
        drop(book);
        if let Some(after) = after {
            after();
        }
        Ok(items)
    }
}
