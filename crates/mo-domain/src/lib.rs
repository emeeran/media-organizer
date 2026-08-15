//! Pure domain logic ported from `backend/domain/` — no I/O, no czkawka, no Tauri.
//!
//! NFR-13 (domain purity): this crate may only depend on serde/serde_json,
//! thiserror, chrono and uuid. Filesystem access goes through the `gateway`
//! trait, implemented by the app crate.
pub mod gateway;
pub mod model;

pub use model::*;
