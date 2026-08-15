//! SQLite persistence — port of `backend/infra/db.py` (schema reused verbatim
//! so an existing `history.db` keeps working) plus the new `tool_sessions` /
//! `tool_results` tables backing paginated results for czkawka scans.
pub mod schema;

pub use schema::Store;
