//! Satu-satunya tempat izin efek dibuat.
//!
//! Efek pada aplikasi lain hanya menerima [`ApprovedStep`]. Tipe itu tidak bisa dibuat di luar crate ini,
//! tidak bisa disalin atau diubah, dan habis saat dipakai. Pengiriman ke provider cloud memakai [`EgressPermit`],
//! dan pesan Telegram memakai [`RelayPermit`], keduanya dengan sifat yang sama. Alasan tiap gerbang ada di `docs/06-security.md`.

mod apps;
mod canonical;
mod egress;
mod gates;
mod plan;
mod relay;
mod risk;

pub use apps::{Standing, standing};
pub use canonical::{Digest, canonical};
pub use egress::{EgressGates, EgressPermit, EgressScope, authorize_egress};
pub use gates::{
    Approval, ApprovedStep, Case, Decided, Denied, Grant, Live, Lock, Proof, SeenApp, SeenElement, Session,
    Spot, StartedStep, StepScope, Stop, authorize,
};
pub use plan::{
    Action, App, Control, ControlKind, Expect, Mark, Pane, Part, Place, Plan, PlanError, Signer, Step, Taken,
    Target, Way,
};
pub use relay::{RelayGates, RelayPermit, RelayScope, authorize_relay};
pub use risk::{Around, Frame, is_prohibited, judge_press, judge_row, looks_same, needs_window, plain};
