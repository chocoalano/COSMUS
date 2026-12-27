//! Satu-satunya tempat izin efek dibuat.
//!
//! Efek pada aplikasi lain hanya menerima [`ApprovedStep`]. Tipe itu tidak bisa dibuat di luar crate ini,
//! tidak bisa disalin atau diubah, dan habis saat dipakai. Pengiriman ke provider cloud memakai [`EgressPermit`],
//! pesan Telegram memakai [`RelayPermit`], dan panggilan ke connector memakai [`CallPermit`], semuanya dengan sifat yang
//! sama. Alasan tiap gerbang ada di `docs/06-security.md`.

mod apps;
mod canonical;
mod connector;
mod control;
mod egress;
mod gates;
mod plan;
mod relay;
mod risk;
mod vigil;

pub use apps::{Standing, standing};
pub use canonical::{Digest, canonical};
pub use connector::{
    Barred, CallCase, CallLive, CallPermit, CallScope, Door, Mission, MissionError, Tool, ToolGrant,
    authorize_call, call_digest, same_call, weigh_call,
};
pub use control::{
    Consent, ControlCase, Mandate, MandateError, Manner, Weight, authorize_control, control_digest, weigh,
};
pub use egress::{EgressGates, EgressPermit, EgressScope, authorize_egress};
pub use gates::{
    Approval, ApprovedStep, Case, Decided, Denied, Grant, Live, Lock, Proof, SeenApp, SeenElement, Session,
    Spot, StartedStep, StepScope, Stop, authorize, judge,
};
pub use plan::{
    Action, App, Control, ControlKind, Document, Expect, Mark, Pane, Part, Place, Plan, PlanError, Shortcut,
    Signer, Step, Stroke, Taken, Target, Way, is_same_page, is_same_site, origin_of, page_of,
};
pub use relay::{RelayGates, RelayPermit, RelayScope, authorize_relay};
pub use risk::{
    Around, Frame, is_no_place, is_prohibited, is_prohibited_menu, judge_enter, judge_press, judge_row,
    looks_same, needs_window, plain, reaches_others,
};
pub use vigil::{Until, Vigil, VigilCase, VigilError, authorize_vigil};
