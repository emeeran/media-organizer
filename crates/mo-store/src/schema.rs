//! Schema + connection + forward migrations — port of `backend/infra/db.py`
//! (SQL preserved verbatim; JSON-shaped columns stay TEXT and are
//! (de)serialized in this crate so the `operations_json` round-trip that
//! `undo_batch` depends on is byte-stable).

use rusqlite::Connection;
use std::path::Path;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS runs (
    run_id TEXT PRIMARY KEY,
    source_tree TEXT NOT NULL,
    config_json TEXT NOT NULL,
    state TEXT NOT NULL,
    created_at TEXT NOT NULL,
    executed_at TEXT,
    summary_json TEXT,
    preview_json TEXT,
    error_json TEXT
);
CREATE INDEX IF NOT EXISTS ix_runs_created ON runs(created_at);
CREATE TABLE IF NOT EXISTS media_items (
    item_id INTEGER PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    media_kind TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    mtime TEXT,
    capture_date TEXT,
    latitude REAL,
    longitude REAL,
    signature TEXT,
    readable INTEGER NOT NULL DEFAULT 1,
    skip_reason TEXT,
    CONSTRAINT uq_run_path UNIQUE (run_id, path)
);
CREATE TABLE IF NOT EXISTS duplicate_groups (
    group_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
    signature TEXT NOT NULL,
    keeper_path TEXT NOT NULL,
    member_paths TEXT NOT NULL,
    dupe_paths TEXT NOT NULL,
    members_json TEXT
);
CREATE TABLE IF NOT EXISTS operations (
    operation_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
    batch_id TEXT REFERENCES batches(batch_id),
    seq INTEGER NOT NULL,
    group_id TEXT,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    destination TEXT,
    media_kind TEXT NOT NULL,
    dupe_label TEXT,
    is_keeper INTEGER NOT NULL,
    inverse_kind TEXT NOT NULL,
    inverse_source TEXT,
    inverse_destination TEXT,
    dest_size_at_exec INTEGER,
    dest_fingerprint_at_exec TEXT
);
CREATE INDEX IF NOT EXISTS ix_ops_run ON operations(run_id);
CREATE INDEX IF NOT EXISTS ix_ops_batch ON operations(batch_id);
CREATE TABLE IF NOT EXISTS batches (
    batch_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(run_id) ON DELETE RESTRICT,
    seq INTEGER NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    executed_at TEXT,
    state TEXT NOT NULL DEFAULT 'executed',
    undone_at TEXT,
    operations_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_batches_state ON batches(state);
CREATE TABLE IF NOT EXISTS undo_events (
    event_id INTEGER PRIMARY KEY AUTOINCREMENT,
    batch_id TEXT NOT NULL REFERENCES batches(batch_id) ON DELETE RESTRICT,
    undone_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_undo_batch ON undo_events(batch_id);
CREATE TABLE IF NOT EXISTS presets (
    name TEXT PRIMARY KEY,
    config_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS app_state (
    key TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);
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
    session_id TEXT NOT NULL REFERENCES tool_sessions(session_id) ON DELETE CASCADE,
    group_idx INTEGER NOT NULL,
    row_idx INTEGER NOT NULL,
    path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL,
    mtime TEXT,
    is_reference INTEGER NOT NULL DEFAULT 0,
    extra_json TEXT,
    PRIMARY KEY (session_id, group_idx, row_idx)
);
CREATE TRIGGER IF NOT EXISTS tr_no_update_operations
BEFORE UPDATE ON operations
BEGIN
    SELECT RAISE(ABORT, 'operations are append-only (FR-37)');
END;
"#;

fn ensure_column(conn: &Connection, table: &str, column: &str, decl: &str) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut existing: Vec<String> = Vec::new();
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        existing.push(row.get::<_, String>(1)?);
    }
    if !existing.contains(&column.to_string()) {
        conn.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"),
            [],
        )?;
    }
    Ok(())
}

/// Open (or create) the organizer database with WAL/foreign_keys pragmas,
/// schema, append-only trigger, and forward migrations applied.
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(30))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.execute_batch(SCHEMA_SQL)?;
    ensure_column(&conn, "duplicate_groups", "members_json", "TEXT")?;
    Ok(conn)
}
