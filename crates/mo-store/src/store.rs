//! The `SqliteStores` API ported to rusqlite — signature-identical to the
//! Python implementation (run-plan persistence §9 + history §8.6).

use crate::schema::open;
use mo_domain::model::{
    BatchRecord, BatchState, DuplicateGroupPreview, GroupMember, Operation, OperationKind,
    RunPreview, RunState,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;
use std::path::{Path, PathBuf};

pub struct Store {
    conn: Connection,
    db_path: PathBuf,
}

/// One tool-result row: (group_idx, row_idx, path, size_bytes, mtime, is_reference).
pub type ToolResultRow = (i64, i64, String, i64, Option<String>, bool);

fn organizer_error(e: rusqlite::Error) -> mo_domain::model::OrganizerError {
    mo_domain::model::OrganizerError::ValidationFailed {
        message: format!("store error: {e}"),
        details: serde_json::Value::Null,
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, mo_domain::model::OrganizerError> {
        let conn = open(path).map_err(organizer_error)?;
        Ok(Self {
            conn,
            db_path: path.to_path_buf(),
        })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    // ---- Run plan persistence (§9) -------------------------------------- #

    pub fn create_run(
        &self,
        run_id: &str,
        source_tree: &str,
        config_json: &str,
        created_at: &str,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute(
                "INSERT INTO runs(run_id, source_tree, config_json, state, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![run_id, source_tree, config_json, "created", created_at],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    pub fn set_run_state(
        &self,
        run_id: &str,
        state: RunState,
        summary_json: Option<&str>,
        error_json: Option<&str>,
        executed_at: Option<&str>,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute(
                "UPDATE runs SET state=?1, summary_json=?2, error_json=?3, executed_at=?4
                 WHERE run_id=?5",
                params![
                    run_state_str(state),
                    summary_json,
                    error_json,
                    executed_at,
                    run_id
                ],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    pub fn get_run_state(
        &self,
        run_id: &str,
    ) -> Result<Option<String>, mo_domain::model::OrganizerError> {
        self.conn
            .query_row(
                "SELECT state FROM runs WHERE run_id=?1",
                params![run_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(organizer_error)
    }

    /// Idempotent: clear this run's prior preview rows so a keeper-override
    /// replan (UI #8) replaces rather than duplicates.
    pub fn persist_preview(
        &self,
        run_id: &str,
        groups: &[DuplicateGroupPreview],
        operations: &[Operation],
    ) -> Result<(), mo_domain::model::OrganizerError> {
        let tx = self.conn.unchecked_transaction().map_err(organizer_error)?;
        tx.execute(
            "DELETE FROM duplicate_groups WHERE run_id=?1",
            params![run_id],
        )
        .map_err(organizer_error)?;
        tx.execute(
            "DELETE FROM operations WHERE run_id=?1 AND batch_id IS NULL",
            params![run_id],
        )
        .map_err(organizer_error)?;
        {
            // Prepare once, execute per row — re-preparing per row cost
            // measurably on large previews (thousands of groups).
            let mut stmt = tx
                .prepare(
                    "INSERT INTO duplicate_groups(group_id, run_id, signature, keeper_path,
                     member_paths, dupe_paths, members_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )
                .map_err(organizer_error)?;
            for g in groups {
                stmt.execute(params![
                    g.group_id,
                    run_id,
                    g.fingerprint,
                    g.keeper_path,
                    serde_json::to_string(&g.member_paths).unwrap(),
                    serde_json::to_string(&g.dupes).unwrap(),
                    serde_json::to_string(&g.members).unwrap(),
                ])
                .map_err(organizer_error)?;
            }
        }
        for (i, op) in operations.iter().enumerate() {
            let op_id = format!("{run_id}-op-{i:05}");
            insert_operation(&tx, &op_id, run_id, None, op)?;
        }
        tx.commit().map_err(organizer_error)?;
        Ok(())
    }

    /// Persist the full preview blob (restart-safe retrieval, FR-30/36).
    pub fn set_preview(
        &self,
        run_id: &str,
        preview: &RunPreview,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        let blob = serde_json::to_string(preview).unwrap();
        self.conn
            .execute(
                "UPDATE runs SET preview_json=?1 WHERE run_id=?2",
                params![blob, run_id],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    pub fn get_preview(
        &self,
        run_id: &str,
    ) -> Result<Option<RunPreview>, mo_domain::model::OrganizerError> {
        let row: Option<String> = self
            .conn
            .query_row(
                "SELECT preview_json FROM runs WHERE run_id=?1",
                params![run_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(organizer_error)?;
        match row {
            None => Ok(None),
            Some(blob) => Ok(serde_json::from_str(&blob).ok()),
        }
    }

    pub fn load_operations(
        &self,
        run_id: &str,
    ) -> Result<Vec<Operation>, mo_domain::model::OrganizerError> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM operations WHERE run_id=?1 ORDER BY seq")
            .map_err(organizer_error)?;
        let rows = stmt
            .query_map(params![run_id], row_to_operation)
            .map_err(organizer_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(organizer_error)?;
        Ok(rows)
    }

    pub fn load_groups(
        &self,
        run_id: &str,
    ) -> Result<Vec<DuplicateGroupPreview>, mo_domain::model::OrganizerError> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM duplicate_groups WHERE run_id=?1")
            .map_err(organizer_error)?;
        let rows = stmt
            .query_map(params![run_id], |r| {
                let group_id: String = r.get("group_id")?;
                let signature: String = r.get("signature")?;
                let keeper_path: String = r.get("keeper_path")?;
                let member_paths: String = r.get("member_paths")?;
                let dupe_paths: String = r.get("dupe_paths")?;
                let members_json: Option<String> = r.get("members_json")?;
                Ok((
                    group_id,
                    signature,
                    keeper_path,
                    member_paths,
                    dupe_paths,
                    members_json,
                ))
            })
            .map_err(organizer_error)?;
        let mut groups = Vec::new();
        for row in rows {
            let (group_id, signature, keeper_path, member_paths, dupe_paths, members_json) =
                row.map_err(organizer_error)?;
            let members: Vec<GroupMember> = members_json
                .and_then(|mj| serde_json::from_str(&mj).ok())
                .unwrap_or_default();
            groups.push(DuplicateGroupPreview {
                group_id,
                fingerprint: signature,
                member_paths: serde_json::from_str(&member_paths).unwrap_or_default(),
                keeper_path,
                dupes: serde_json::from_str(&dupe_paths).unwrap_or_default(),
                members,
            });
        }
        Ok(groups)
    }

    pub fn delete_run(&self, run_id: &str) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute("DELETE FROM runs WHERE run_id=?1", params![run_id])
            .map_err(organizer_error)?;
        Ok(())
    }

    // ---- History (§8.6, FR-32..37) -------------------------------------- #

    /// Append one executed batch atomically (FR-29/32). Returns batch_id.
    pub fn append_batch(
        &self,
        batch: &BatchRecord,
    ) -> Result<String, mo_domain::model::OrganizerError> {
        let ops_json = serde_json::to_string(&batch.operations).unwrap();
        self.conn
            .execute(
                "INSERT INTO batches(batch_id, run_id, seq, created_at, executed_at, state,
                 undone_at, operations_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    batch.batch_id,
                    batch.run_id,
                    batch.seq,
                    batch.created_at,
                    batch.executed_at,
                    batch_state_str(batch.state),
                    batch.undone_at,
                    ops_json,
                ],
            )
            .map_err(organizer_error)?;
        Ok(batch.batch_id.clone())
    }

    /// Next globally-monotonic LIFO sequence number (FR-33/34).
    ///
    /// Only for callers that are not executing a batch (migration markers). A
    /// real execute must use [`Store::begin_batch`], which reserves the seq
    /// inside the insert's own transaction.
    pub fn next_batch_seq(&self) -> Result<i64, mo_domain::model::OrganizerError> {
        let m: i64 = self
            .conn
            .query_row("SELECT COALESCE(MAX(seq), 0) AS m FROM batches", [], |r| {
                r.get(0)
            })
            .map_err(organizer_error)?;
        Ok(m + 1)
    }

    /// Reserve the next LIFO seq and write the batch as `pending` in a single
    /// transaction, before any file is touched. Returns the reserved seq.
    ///
    /// Closes two defects in the old `next_batch_seq()` + `append_batch()`
    /// pair: they were separate statements, so two concurrent confirms could
    /// compute the same seq and collide on the UNIQUE index *after* their files
    /// had already moved; and the row was written only once every move had
    /// succeeded, so a crash in that gap left files relocated with no history
    /// record to put them back.
    pub fn begin_batch(
        &self,
        batch: &BatchRecord,
    ) -> Result<u64, mo_domain::model::OrganizerError> {
        let ops_json = serde_json::to_string(&batch.operations).map_err(|e| {
            mo_domain::model::OrganizerError::ValidationFailed {
                message: format!("cannot serialize batch operations: {e}"),
                details: serde_json::Value::Null,
            }
        })?;
        let tx = self.conn.unchecked_transaction().map_err(organizer_error)?;
        let seq: i64 = tx
            .query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM batches", [], |r| {
                r.get(0)
            })
            .map_err(organizer_error)?;
        tx.execute(
            "INSERT INTO batches(batch_id, run_id, seq, created_at, executed_at, state,
             undone_at, operations_json) VALUES (?1, ?2, ?3, ?4, NULL, 'pending', NULL, ?5)",
            params![
                batch.batch_id,
                batch.run_id,
                seq,
                batch.created_at,
                ops_json
            ],
        )
        .map_err(organizer_error)?;
        tx.commit().map_err(organizer_error)?;
        Ok(seq as u64)
    }

    /// Promote a pending batch to `executed`, storing the post-move undo
    /// snapshots. Errors if the row is gone — history must not silently lose
    /// the record of work that already happened on disk.
    pub fn finalize_batch(
        &self,
        batch_id: &str,
        operations: &[Operation],
        at: &str,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        let ops_json = serde_json::to_string(operations).map_err(|e| {
            mo_domain::model::OrganizerError::ValidationFailed {
                message: format!("cannot serialize batch operations: {e}"),
                details: serde_json::Value::Null,
            }
        })?;
        let changed = self
            .conn
            .execute(
                "UPDATE batches SET state='executed', executed_at=?2, operations_json=?3
                 WHERE batch_id=?1",
                params![batch_id, at, ops_json],
            )
            .map_err(organizer_error)?;
        if changed == 0 {
            return Err(mo_domain::model::OrganizerError::NotFound {
                message: format!("batch {batch_id} vanished before it could be recorded"),
            });
        }
        Ok(())
    }

    /// Remove a pending batch whose execute failed and was rolled back: nothing
    /// changed on disk, so history should not claim otherwise.
    pub fn abandon_batch(&self, batch_id: &str) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute(
                "DELETE FROM batches WHERE batch_id=?1 AND state='pending'",
                params![batch_id],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    /// Batches left `pending` by a crash mid-execute: files may have moved with
    /// the run never completing, so these need surfacing, not silent omission.
    pub fn pending_batches(&self) -> Result<Vec<BatchRecord>, mo_domain::model::OrganizerError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT batch_id, run_id, seq, state, created_at, executed_at, undone_at,
                 operations_json FROM batches WHERE state='pending' ORDER BY seq DESC",
            )
            .map_err(organizer_error)?;
        let rows = stmt.query_map([], row_to_batch).map_err(organizer_error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(organizer_error)
    }

    pub fn latest_executed_batch_id(
        &self,
    ) -> Result<Option<String>, mo_domain::model::OrganizerError> {
        self.conn
            .query_row(
                "SELECT b.batch_id FROM batches b WHERE b.state='executed'
                 AND NOT EXISTS (SELECT 1 FROM undo_events u WHERE u.batch_id=b.batch_id)
                 ORDER BY b.seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(organizer_error)
    }

    pub fn mark_undone(
        &self,
        batch_id: &str,
        at: &str,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        let tx = self.conn.unchecked_transaction().map_err(organizer_error)?;
        tx.execute(
            "INSERT INTO undo_events(batch_id, undone_at) VALUES (?1, ?2)",
            params![batch_id, at],
        )
        .map_err(organizer_error)?;
        tx.execute(
            "UPDATE batches SET state='undone', undone_at=?1 WHERE batch_id=?2",
            params![at, batch_id],
        )
        .map_err(organizer_error)?;
        tx.commit().map_err(organizer_error)?;
        Ok(())
    }

    pub fn get_batch(
        &self,
        batch_id: &str,
    ) -> Result<Option<BatchRecord>, mo_domain::model::OrganizerError> {
        self.conn
            .query_row(
                "SELECT batch_id, run_id, seq, state, created_at, executed_at, undone_at,
                 operations_json FROM batches WHERE batch_id=?1",
                params![batch_id],
                row_to_batch,
            )
            .optional()
            .map_err(organizer_error)
    }

    pub fn list_batches(
        &self,
        limit: i64,
        offset: i64,
        only_state: Option<BatchState>,
    ) -> Result<Vec<BatchRecord>, mo_domain::model::OrganizerError> {
        let sql = match only_state {
            Some(_) => {
                "SELECT batch_id, run_id, seq, state, created_at, executed_at, undone_at,
                 operations_json FROM batches WHERE state=?1 ORDER BY seq DESC LIMIT ?2 OFFSET ?3"
            }
            None => {
                "SELECT batch_id, run_id, seq, state, created_at, executed_at, undone_at,
                 operations_json FROM batches ORDER BY seq DESC LIMIT ?2 OFFSET ?3"
            }
        };
        let state_str = only_state.map(batch_state_str);
        let mut stmt = self.conn.prepare(sql).map_err(organizer_error)?;
        let rows = stmt
            .query_map(params![state_str, limit, offset], row_to_batch)
            .map_err(organizer_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(organizer_error)?;
        Ok(rows)
    }

    pub fn total_batches(
        &self,
        only_state: Option<BatchState>,
    ) -> Result<i64, mo_domain::model::OrganizerError> {
        match only_state {
            Some(s) => self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM batches WHERE state=?1",
                    params![batch_state_str(s)],
                    |r| r.get(0),
                )
                .map_err(organizer_error),
            None => self
                .conn
                .query_row("SELECT COUNT(*) FROM batches", [], |r| r.get(0))
                .map_err(organizer_error),
        }
    }

    // ---- Maintenance (#6) ------------------------------------------------ #

    /// VACUUM (must run outside a transaction). Returns db size in bytes.
    pub fn vacuum(&self) -> Result<u64, mo_domain::model::OrganizerError> {
        self.conn.execute_batch("VACUUM").map_err(organizer_error)?;
        Ok(std::fs::metadata(&self.db_path)
            .map(|m| m.len())
            .unwrap_or(0))
    }

    /// Delete all but the newest `keep` batches (and their undo events).
    pub fn prune_history(&self, keep: i64) -> Result<i64, mo_domain::model::OrganizerError> {
        let tx = self.conn.unchecked_transaction().map_err(organizer_error)?;
        let total: i64 = tx
            .query_row("SELECT COUNT(*) FROM batches", [], |r| r.get(0))
            .map_err(organizer_error)?;
        let doomed = total - keep;
        if doomed <= 0 {
            return Ok(0);
        }
        tx.execute(
            "DELETE FROM undo_events WHERE batch_id IN
             (SELECT batch_id FROM batches ORDER BY seq ASC LIMIT ?1)",
            params![doomed],
        )
        .map_err(organizer_error)?;
        tx.execute(
            "DELETE FROM batches WHERE batch_id IN
             (SELECT batch_id FROM batches ORDER BY seq ASC LIMIT ?1)",
            params![doomed],
        )
        .map_err(organizer_error)?;
        tx.commit().map_err(organizer_error)?;
        Ok(doomed)
    }

    // ---- Presets (#5) + app state (#12) ---------------------------------- #

    pub fn list_presets(
        &self,
    ) -> Result<Vec<(String, serde_json::Value)>, mo_domain::model::OrganizerError> {
        let mut stmt = self
            .conn
            .prepare("SELECT name, config_json, created_at FROM presets ORDER BY name")
            .map_err(organizer_error)?;
        let rows = stmt
            .query_map([], |r| {
                let name: String = r.get(0)?;
                let cfg: String = r.get(1)?;
                Ok((name, cfg))
            })
            .map_err(organizer_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(organizer_error)?;
        Ok(rows
            .into_iter()
            .map(|(name, cfg)| (name, serde_json::from_str(&cfg).unwrap_or(json!({}))))
            .collect())
    }

    pub fn upsert_preset(
        &self,
        name: &str,
        config_json: &str,
        created_at: &str,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute(
                "INSERT INTO presets(name, config_json, created_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(name) DO UPDATE SET config_json=?2",
                params![name, config_json, created_at],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    pub fn delete_preset(&self, name: &str) -> Result<bool, mo_domain::model::OrganizerError> {
        let n = self
            .conn
            .execute("DELETE FROM presets WHERE name=?1", params![name])
            .map_err(organizer_error)?;
        Ok(n > 0)
    }

    pub fn get_app_state(
        &self,
        key: &str,
    ) -> Result<Option<serde_json::Value>, mo_domain::model::OrganizerError> {
        let row: Option<String> = self
            .conn
            .query_row(
                "SELECT value_json FROM app_state WHERE key=?1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .map_err(organizer_error)?;
        Ok(row.and_then(|v| serde_json::from_str(&v).ok()))
    }

    pub fn set_app_state(
        &self,
        key: &str,
        value: &serde_json::Value,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        let v = serde_json::to_string(value).unwrap();
        self.conn
            .execute(
                "INSERT INTO app_state(key, value_json) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value_json=?2",
                params![key, v],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    // ---- Run checkpoints (#9 resume) ------------------------------------- #

    /// Persist a fingerprint-phase checkpoint so a crashed scan can resume.
    pub fn save_checkpoint(
        &self,
        run_id: &str,
        payload: &serde_json::Value,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        self.set_app_state(&format!("checkpoint:{run_id}"), payload)
    }

    pub fn load_checkpoint(
        &self,
        run_id: &str,
    ) -> Result<Option<serde_json::Value>, mo_domain::model::OrganizerError> {
        Ok(self
            .get_app_state(&format!("checkpoint:{run_id}"))?
            .filter(|v| v.is_object()))
    }

    pub fn list_checkpoints(
        &self,
    ) -> Result<Vec<serde_json::Value>, mo_domain::model::OrganizerError> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, value_json FROM app_state WHERE key LIKE 'checkpoint:%'")
            .map_err(organizer_error)?;
        let rows = stmt
            .query_map([], |r| {
                let key: String = r.get(0)?;
                let val: String = r.get(1)?;
                Ok((key, val))
            })
            .map_err(organizer_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(organizer_error)?;
        let mut out = Vec::new();
        for (key, val) in rows {
            let Ok(mut payload) = serde_json::from_str::<serde_json::Value>(&val) else {
                continue;
            };
            let run_id = key.split(':').nth(1).unwrap_or_default().to_string();
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("run_id".into(), json!(run_id));
            }
            out.push(payload);
        }
        Ok(out)
    }

    pub fn delete_checkpoint(&self, run_id: &str) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute(
                "DELETE FROM app_state WHERE key=?1",
                params![format!("checkpoint:{run_id}")],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    // ---- Tool sessions (FR-47/48) ---------------------------------------- #

    pub fn create_tool_session(
        &self,
        session_id: &str,
        tool: &str,
        params_json: &str,
        created_at: &str,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute(
                "INSERT INTO tool_sessions(session_id, tool, params_json, created_at, state)
                 VALUES (?1, ?2, ?3, ?4, 'running')",
                params![session_id, tool, params_json, created_at],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    pub fn insert_tool_results(
        &self,
        session_id: &str,
        rows: &[ToolResultRow],
    ) -> Result<(), mo_domain::model::OrganizerError> {
        let tx = self.conn.unchecked_transaction().map_err(organizer_error)?;
        // Prepare once — big scans write tens of thousands of rows here and
        // per-row prepare dominated the import.
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR REPLACE INTO tool_results(session_id, group_idx, row_idx, path,
                 size_bytes, mtime, is_reference) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )
                .map_err(organizer_error)?;
            for (group_idx, row_idx, path, size, mtime, is_reference) in rows {
                stmt.execute(params![
                    session_id,
                    group_idx,
                    row_idx,
                    path,
                    size,
                    mtime,
                    *is_reference as i64
                ])
                .map_err(organizer_error)?;
            }
        }
        tx.commit().map_err(organizer_error)?;
        Ok(())
    }

    pub fn finish_tool_session(
        &self,
        session_id: &str,
        state: &str,
        total_groups: i64,
        total_entries: i64,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute(
                "UPDATE tool_sessions SET state=?1, total_groups=?2, total_entries=?3
                 WHERE session_id=?4",
                params![state, total_groups, total_entries, session_id],
            )
            .map_err(organizer_error)?;
        Ok(())
    }

    /// One page of grouped results (FR-48). Returns rows in (group, row) order.
    pub fn tool_results_page(
        &self,
        session_id: &str,
        group_from: i64,
        group_to: i64,
    ) -> Result<Vec<ToolResultRow>, mo_domain::model::OrganizerError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT group_idx, row_idx, path, size_bytes, mtime, is_reference
                 FROM tool_results WHERE session_id=?1 AND group_idx>=?2 AND group_idx<?3
                 ORDER BY group_idx, row_idx",
            )
            .map_err(organizer_error)?;
        let rows = stmt
            .query_map(params![session_id, group_from, group_to], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get::<_, i64>(5)? != 0,
                ))
            })
            .map_err(organizer_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(organizer_error)?;
        Ok(rows)
    }

    pub fn tool_session_total_groups(
        &self,
        session_id: &str,
    ) -> Result<i64, mo_domain::model::OrganizerError> {
        self.conn
            .query_row(
                "SELECT COALESCE(MAX(group_idx), -1) + 1 FROM tool_results WHERE session_id=?1",
                params![session_id],
                |r| r.get(0),
            )
            .map_err(organizer_error)
    }

    pub fn delete_tool_session(
        &self,
        session_id: &str,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        self.conn
            .execute(
                "DELETE FROM tool_sessions WHERE session_id=?1",
                params![session_id],
            )
            .map_err(organizer_error)?;
        Ok(())
    }
}

fn insert_operation(
    conn: &Connection,
    op_id: &str,
    run_id: &str,
    batch_id: Option<&str>,
    op: &Operation,
) -> Result<(), mo_domain::model::OrganizerError> {
    conn.execute(
        "INSERT INTO operations(operation_id, run_id, batch_id, seq, group_id, kind, source,
         destination, media_kind, dupe_label, is_keeper, inverse_kind, inverse_source,
         inverse_destination, dest_size_at_exec, dest_fingerprint_at_exec)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            op_id,
            run_id,
            batch_id,
            op.seq as i64,
            op.group_id,
            op_kind_str(op.kind),
            op.source,
            op.destination,
            media_kind_str(op.media_kind),
            op.dupe_label,
            op.is_keeper as i64,
            op_kind_str(op.inverse_kind),
            op.inverse_source,
            op.inverse_destination,
            op.dest_size_at_exec.map(|v| v as i64),
            op.dest_fingerprint_at_exec,
        ],
    )
    .map_err(organizer_error)?;
    Ok(())
}

fn row_to_operation(r: &rusqlite::Row<'_>) -> rusqlite::Result<Operation> {
    Ok(Operation {
        seq: r.get::<_, i64>("seq")? as u64,
        kind: parse_op_kind(&r.get::<_, String>("kind")?),
        source: r.get("source")?,
        destination: r.get("destination")?,
        media_kind: parse_media_kind(&r.get::<_, String>("media_kind")?),
        group_id: r.get("group_id")?,
        dupe_label: r.get("dupe_label")?,
        is_keeper: r.get::<_, i64>("is_keeper")? != 0,
        inverse_kind: parse_op_kind(&r.get::<_, String>("inverse_kind")?),
        inverse_source: r.get("inverse_source")?,
        inverse_destination: r.get("inverse_destination")?,
        dest_size_at_exec: r
            .get::<_, Option<i64>>("dest_size_at_exec")?
            .map(|v| v as u64),
        dest_fingerprint_at_exec: r.get("dest_fingerprint_at_exec")?,
    })
}

fn row_to_batch(r: &rusqlite::Row<'_>) -> rusqlite::Result<BatchRecord> {
    let ops_json: String = r.get("operations_json")?;
    let state: String = r.get("state")?;
    Ok(BatchRecord {
        batch_id: r.get("batch_id")?,
        run_id: r.get("run_id")?,
        seq: r.get::<_, i64>("seq")? as u64,
        state: match state.as_str() {
            "undone" => BatchState::Undone,
            "pending" => BatchState::Pending,
            "superseded" => BatchState::Superseded,
            _ => BatchState::Executed,
        },
        created_at: r.get("created_at")?,
        executed_at: r.get("executed_at")?,
        undone_at: r.get("undone_at")?,
        operations: parse_operations_json(&ops_json)?,
    })
}

/// `operations_json` is the 8th column of every batch SELECT in this file.
const OPERATIONS_JSON_COLUMN: usize = 7;

/// A corrupt `operations_json` blob must surface, never degrade to an empty op
/// list. `unwrap_or_default` made undo apply zero inverses, report success and
/// mark the batch `undone` — destroying the only record that could have put
/// those files back, with no error anywhere.
fn parse_operations_json(ops_json: &str) -> Result<Vec<Operation>, rusqlite::Error> {
    serde_json::from_str(ops_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            OPERATIONS_JSON_COLUMN,
            rusqlite::types::Type::Text,
            Box::new(e),
        )
    })
}

fn op_kind_str(k: OperationKind) -> &'static str {
    match k {
        OperationKind::Keep => "keep",
        OperationKind::Move => "move",
    }
}
fn parse_op_kind(s: &str) -> OperationKind {
    if s == "keep" {
        OperationKind::Keep
    } else {
        OperationKind::Move
    }
}
fn media_kind_str(k: mo_domain::model::MediaKind) -> &'static str {
    match k {
        mo_domain::model::MediaKind::Photo => "photo",
        mo_domain::model::MediaKind::Video => "video",
    }
}
fn parse_media_kind(s: &str) -> mo_domain::model::MediaKind {
    if s == "video" {
        mo_domain::model::MediaKind::Video
    } else {
        mo_domain::model::MediaKind::Photo
    }
}
fn run_state_str(s: RunState) -> &'static str {
    match s {
        RunState::Created => "created",
        RunState::Scanning => "scanning",
        RunState::Detecting => "detecting",
        RunState::Planning => "planning",
        RunState::Previewed => "previewed",
        RunState::Confirming => "confirming",
        RunState::Executing => "executing",
        RunState::Executed => "executed",
        RunState::Failed => "failed",
        RunState::Discarded => "discarded",
    }
}
fn batch_state_str(s: BatchState) -> &'static str {
    match s {
        BatchState::Pending => "pending",
        BatchState::Executed => "executed",
        BatchState::Undone => "undone",
        BatchState::Superseded => "superseded",
    }
}

// ---- HistoryStore trait bridge (BC-6) ------------------------------------ #

// `rusqlite::Connection` is Send but not Sync; the HistoryStore port needs
// Sync. Wrap the raw store in a Mutex for trait-object use — the app layer
// keeps owning the plain `Store` for direct call sites.

pub struct SharedStore(std::sync::Mutex<Store>);

impl SharedStore {
    pub fn new(store: Store) -> Self {
        Self(std::sync::Mutex::new(store))
    }
    /// Run a closure with the inner store (blocks other trait callers).
    /// Poison recovery, same posture as the app's store handle: a panic in
    /// one caller must not brick every later history/preset/undo access.
    pub fn with<R>(&self, f: impl FnOnce(&Store) -> R) -> R {
        f(&self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()))
    }
}

impl mo_domain::gateway::HistoryStore for SharedStore {
    fn append_batch(&self, batch: &BatchRecord) -> Result<(), mo_domain::model::OrganizerError> {
        self.with(|s| Store::append_batch(s, batch)).map(|_| ())
    }
    fn latest_executed_batch_id(&self) -> Option<String> {
        self.with(|s| Store::latest_executed_batch_id(s).ok().flatten())
    }
    fn mark_undone(
        &self,
        batch_id: &str,
        at: &str,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        self.with(|s| Store::mark_undone(s, batch_id, at))
    }
    fn get(&self, batch_id: &str) -> Option<BatchRecord> {
        self.with(|s| Store::get_batch(s, batch_id).ok().flatten())
    }
    fn list(
        &self,
        limit: usize,
        offset: usize,
        only_state: Option<BatchState>,
    ) -> Vec<BatchRecord> {
        self.with(|s| Store::list_batches(s, limit as i64, offset as i64, only_state))
            .unwrap_or_default()
    }
    fn total(&self, only_state: Option<BatchState>) -> usize {
        self.with(|s| Store::total_batches(s, only_state))
            .unwrap_or(0) as usize
    }
}

impl mo_domain::undo::UndoStore for Store {
    fn latest_executed_batch_id(&self) -> Option<String> {
        match Store::latest_executed_batch_id(self) {
            Ok(v) => v,
            // A storage fault here would surface downstream as "nothing to
            // undo" — log it loudly. The UndoStore trait's Option signature
            // cannot carry the error (Result-carrying refactor deferred).
            Err(e) => {
                log::error!("undo lookup failed (latest executed batch): {e}");
                None
            }
        }
    }
    fn get_batch(&self, batch_id: &str) -> Option<BatchRecord> {
        match Store::get_batch(self, batch_id) {
            Ok(v) => v,
            Err(e) => {
                log::error!("undo lookup failed (batch {batch_id}): {e}");
                None
            }
        }
    }
    fn mark_undone(
        &self,
        batch_id: &str,
        at: &str,
    ) -> Result<(), mo_domain::model::OrganizerError> {
        Store::mark_undone(self, batch_id, at)
    }
}
