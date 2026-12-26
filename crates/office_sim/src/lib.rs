//! Kehidupan kantor di denah. Semuanya dihitung dari waktu dan benih acak, sehingga tidak ada panggilan model,
//! token, atau XP, dan hasil yang sama selalu bisa diulang.

mod layout;
mod office;

pub use layout::{Facing, Layout, LayoutError, Room, Spot};
pub use office::{Activity, AgentView, Arrival, Motion, Office, OfficeError};
