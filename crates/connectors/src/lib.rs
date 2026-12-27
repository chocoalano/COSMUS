//! Bagian connectors yang hanya mengolah teks: pesan Model Context Protocol, isian alat, masuk lewat browser, dan putaran
//! model. Semua yang datang dari server dianggap data. Aturannya di `docs/06-security.md` bagian "Connectors".

mod oauth;
mod schema;
mod turn;
mod wire;

pub use oauth::{
    Challenge, Client, Issuer, OauthError, Resource, Tokens, authorize_url, exchange_form, issuer_documents,
    refresh_form, registration, resource_documents,
};
pub use schema::{ArgumentError, check_arguments, outline};
pub use turn::{
    Item, Kit, Moment, Past, PastEnd, Room, Turn, TurnError, Wanted, briefing, log, situation, turn_schema,
};
pub use wire::{
    Heard, LEGACY, Listed, MODERN, WireError, discovered, heard, initialized, is_modern_refusal, listed,
    result,
};
