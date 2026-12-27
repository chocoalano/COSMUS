//! Yang perlu diketahui orangnya selama ia tidak melihat COSMUS. Hanya jumlah, jadi terbaca juga selama terkunci.

use std::sync::PoisonError;

use cosmus_storage_sqlite::{News, StoreError, Waiting, Workspace};

use crate::{AppError, AppService};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Attention {
    /// Yang menunggu di ruang kerja yang terbuka. Nol bila tidak ada yang terbuka.
    pub waiting: Waiting,
    /// Kejadian sejak COSMUS dibuka. Tidak pernah berkurang.
    pub news: News,
}

/// Hitungan terakhir sebuah ruang kerja, dan keadaan database saat dihitung.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Counted {
    stamp: (i64, u64),
    read_up_to: i64,
    waiting: Waiting,
}

impl Counted {
    /// Kejadian sebelum ruang kerjanya dibuka bukan kabar baru.
    pub(crate) fn of(workspace: &Workspace) -> Result<Self, StoreError> {
        Ok(Self {
            stamp: workspace.stamp()?,
            read_up_to: workspace.journal_end()?,
            waiting: workspace.waiting()?,
        })
    }
}

impl AppService {
    pub fn attention(&self) -> Result<Attention, AppError> {
        self.settle();
        let (asking, asked) = self.guests_asking();
        let mut open = self.open();
        let mut news = self.news.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(open) = open.as_mut() else {
            return Ok(Attention {
                news: News { decisions: news.decisions + asked, ..*news },
                ..Attention::default()
            });
        };
        let stamp = open.workspace.stamp()?;
        if stamp != open.counted.stamp {
            let (more, read_up_to) = open.workspace.news(open.counted.read_up_to)?;
            open.counted = Counted { stamp, read_up_to, waiting: open.workspace.waiting()? };
            *news += more;
        }
        // Permintaan agen coding hanya ada di memori, jadi tidak ikut terhitung di database.
        let Waiting { decisions, results } = open.counted.waiting;
        Ok(Attention {
            waiting: Waiting { decisions: decisions + asking, results },
            news: News { decisions: news.decisions + asked, ..*news },
        })
    }
}
