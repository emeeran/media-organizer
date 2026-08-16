# ADR 13: rusqlite (bundled) for persistence

- **Status:** Accepted
- **Date:** 2026-08-16
- **Extends:** ADR 04 (SQLite operation history via SQLAlchemy)

## Context

The schema (8 tables + `tr_no_update_operations` append-only trigger) is stable
and real users carry `~/.media-organizer/history.db` undo history that must
survive the migration (FR-53). This is a single-writer, single-process desktop
database; queries are hand-written SQL already.

## Decision

- `rusqlite` with the `bundled` feature (no system-libsqlite drift).
- **sqlx rejected:** its async pool and compile-time query checking add a heavy
  dependency and a build-time `DATABASE_URL` dance for zero benefit on an
  embedded DB; async is provided by calling rusqlite inside `spawn_blocking`.
- Schema ported verbatim (same table/column names, same trigger, WAL +
  foreign_keys pragmas). New tables: `tool_sessions`, `tool_results` (paginated
  result backing store, FR-48).
- DB location: `app_data_dir/organizer.db` (env `MEDIA_ORG_DB` override).
  First-run migration copies a legacy `history.db` forward before any write.
- Concurrency: one `Mutex<Connection>` in Tauri managed state.

## Consequences

- An existing history opens read/write unchanged; undo lineage is preserved.
- No ORM — store methods are typed functions over prepared statements, mirroring
  the Python `SqliteStores` API one-for-one.
