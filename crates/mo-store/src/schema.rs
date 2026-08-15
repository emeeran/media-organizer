//! Schema + connection management. Full store methods land in M2.

use rusqlite::Connection;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS runs (
    run_id TEXT PRIMARY KEY,
    config_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS batches (
    batch_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    state TEXT NOT NULL,
    created_at TEXT NOT NULL,
    executed_at TEXT,
    undone_at TEXT
);
CREATE TABLE IF NOT EXISTS operations (
    seq_in_batch INTEGER NOT NULL,
    batch_id TEXT NOT NULL REFERENCES batches(batch_id),
    op_json TEXT NOT NULL,
    PRIMARY KEY (batch_id, seq_in_batch)
);
CREATE TRIGGER IF NOT EXISTS tr_no_update_operations
BEFORE UPDATE ON operations BEGIN
    SELECT RAISE(ABORT, 'operations is append-only');
END;
CREATE TABLE IF NOT EXISTS tool_sessions (
    session_id TEXT PRIMARY KEY,
    tool TEXT NOT NULL,
    params_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    state TEXT NOT NULL,
    total_groups INTEGER NOT NULL DEFAULT 0,
    total_entries INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS tool_results (
    session_id TEXT NOT NULL REFERENCES tool_sessions(session_id),
    group_idx INTEGER NOT NULL,
    row_idx INTEGER NOT NULL,
    path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    mtime TEXT,
    is_reference INTEGER NOT NULL DEFAULT 0,
    extra_json TEXT,
    PRIMARY KEY (session_id, group_idx, row_idx)
);
"#;

/// Open (or create) the organizer database with WAL pragmas applied.
pub fn open(path: &std::path::Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.execute_batch(SCHEMA_SQL)?;
    Ok(conn)
}

/// Placeholder store handle — full HistoryStore impl lands in M2.
pub struct Store {
    pub conn: Connection,
}

impl Store {
    pub fn open(path: &std::path::Path) -> rusqlite::Result<Self> {
        Ok(Self { conn: open(path)? })
    }
}
