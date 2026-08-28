//! Undo under LIFO discipline — port of `backend/domain/undo.py`
//! (FR-33/34/35, NFR-3).

use crate::gateway::{Clock, FilesystemGateway, HistoryStore};
use crate::model::{BatchRecord, Operation, OperationKind, OrganizerError};

/// The history surface undo needs. Unlike [`HistoryStore`] this carries no
/// Sync bound: the app calls it while holding its store lock, where the
/// rusqlite connection is only reachable single-threaded.
pub trait UndoStore {
    fn latest_executed_batch_id(&self) -> Option<String>;
    fn get_batch(&self, batch_id: &str) -> Option<BatchRecord>;
    fn mark_undone(&self, batch_id: &str, at: &str) -> Result<(), OrganizerError>;
}

impl<T: HistoryStore> UndoStore for T {
    fn latest_executed_batch_id(&self) -> Option<String> {
        HistoryStore::latest_executed_batch_id(self)
    }
    fn get_batch(&self, batch_id: &str) -> Option<BatchRecord> {
        HistoryStore::get(self, batch_id)
    }
    fn mark_undone(&self, batch_id: &str, at: &str) -> Result<(), OrganizerError> {
        HistoryStore::mark_undone(self, batch_id, at)
    }
}

/// Invert a batch under LIFO discipline (FR-33/34/35, NFR-3).
///
/// `require_latest=true` enforces that `batch_id` is the most-recent
/// non-undone batch (undo-specific, FR-34); `false` is the undoLast path which
/// resolves the latest internally (FR-33).
pub fn undo_batch(
    batch_id: &str,
    stores: &dyn UndoStore,
    gateway: &dyn FilesystemGateway,
    clock: &dyn Clock,
    require_latest: bool,
) -> Result<BatchRecord, OrganizerError> {
    let latest = stores
        .latest_executed_batch_id()
        .ok_or_else(|| OrganizerError::HistoryEmpty {
            message: "no executed batch to undo".into(),
        })?;
    let target_id: String = if require_latest {
        if batch_id != latest {
            return Err(OrganizerError::LifoViolation {
                message: "batch is not the latest non-undone batch".into(),
            });
        }
        batch_id.to_string()
    } else {
        latest
    };

    let Some(batch) = stores.get_batch(&target_id) else {
        return Err(OrganizerError::LifoViolation {
            message: "batch not found".into(),
        });
    };

    // A batch with no recorded operations cannot be undone. Without this guard
    // the loop below applies zero inverses, marks the batch undone and reports
    // success — burning the undo slot and leaving the files exactly where they
    // are, with nothing left to put them back.
    if batch.operations.is_empty() {
        return Err(OrganizerError::ValidationFailed {
            message: format!(
                "batch {target_id} records no operations — refusing to mark it undone"
            ),
            details: serde_json::Value::Null,
        });
    }

    // Apply inverses in reverse seq order with FR-35 safety checks. Atomicity:
    // if any inverse fails mid-batch, the already-applied inverses are rolled
    // forward again (their forward moves) so the batch is left exactly as it
    // was — a failed undo must not strand a half-undone batch, which would
    // brick every retry on "destination no longer exists".
    let mut ordered = batch.operations.clone();
    ordered.sort_by_key(|op| std::cmp::Reverse(op.seq));
    let mut applied: Vec<&Operation> = Vec::new();
    let result: Result<(), OrganizerError> = (|| {
        for op in &ordered {
            if op.kind == OperationKind::Keep {
                continue;
            }
            let Some(destination) = op.destination.as_deref() else {
                continue;
            };
            // FR-35: external-modification check on the current destination.
            if !gateway.exists(destination) {
                return Err(OrganizerError::ExternalModification {
                    message: "destination no longer exists".into(),
                });
            }
            // FR-35: external-modification check on the current destination.
            // A snapshot or a fresh reading that is `None` means "could not be
            // measured", which must not be read as "changed" — treating an I/O
            // error as a modification would refuse undo forever.
            let size_changed = matches!(
                (op.dest_size_at_exec, gateway.size(destination)),
                (Some(recorded), Some(current)) if recorded != current
            );
            let fingerprint_changed = matches!(
                (
                    op.dest_fingerprint_at_exec.as_deref(),
                    gateway.quick_fingerprint(destination).as_deref()
                ),
                (Some(recorded), Some(current)) if recorded != current
            );
            if size_changed || fingerprint_changed {
                return Err(OrganizerError::ExternalModification {
                    message: "destination changed since execute".into(),
                });
            }
            // NFR-3 / §8.6: original source path must still be free.
            if gateway.exists(&op.source) {
                return Err(OrganizerError::SourcePathOccupied {
                    message: "original source path is occupied".into(),
                });
            }
            gateway.mv(destination, &op.source)?;
            applied.push(op);
        }
        Ok(())
    })();
    if let Err(err) = result {
        // Roll back the undo: re-apply the forward moves for inverses already
        // taken, in forward seq order, best-effort (mirrors execute_batch's
        // rollback posture). Sources were vacated moments ago by the inverse,
        // so moving forward again is safe.
        for done in applied.iter().rev() {
            if let Some(d) = done.destination.as_deref() {
                let _ = gateway.mv(&done.source, d);
            }
        }
        return Err(err);
    }

    let at = clock.now_utc_iso();
    if let Err(mark_err) = stores.mark_undone(&target_id, &at) {
        // The inverses are already on disk while history still says `executed`.
        // Retrying would then fail the FR-35 destination check forever, so the
        // batch would be permanently un-undoable. Roll the applied inverses
        // forward again — restoring the state history describes — and surface
        // the store error.
        for done in applied.iter() {
            if let Some(d) = done.destination.as_deref() {
                let _ = gateway.mv(&done.source, d);
            }
        }
        return Err(mark_err);
    }
    stores
        .get_batch(&target_id)
        .ok_or_else(|| OrganizerError::NotFound {
            message: format!("batch {target_id} vanished after undo"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaKind, Operation};
    use crate::test_support::{FixedClock, MemGateway, MemStore};
    use std::sync::Mutex;

    fn executed_batch(id: &str, seq: u64, ops: Vec<Operation>) -> BatchRecord {
        BatchRecord {
            batch_id: id.into(),
            run_id: "r1".into(),
            seq,
            state: crate::model::BatchState::Executed,
            created_at: "2026-08-16T00:00:00Z".into(),
            executed_at: Some("2026-08-16T00:00:00Z".into()),
            undone_at: None,
            operations: ops,
        }
    }

    fn moved_op(seq: u64, source: &str, dest: &str) -> Operation {
        Operation {
            seq,
            kind: OperationKind::Move,
            source: source.into(),
            destination: Some(dest.into()),
            media_kind: MediaKind::Photo,
            group_id: None,
            dupe_label: None,
            is_keeper: false,
            inverse_kind: OperationKind::Move,
            inverse_source: Some(dest.into()),
            inverse_destination: Some(source.into()),
            dest_size_at_exec: Some(7),
            dest_fingerprint_at_exec: Some(format!("fp:{dest}")),
        }
    }

    #[test]
    fn undo_last_restores_sources_in_reverse_seq() {
        let ops = vec![
            moved_op(1, "/s/a.jpg", "/d/a.jpg"),
            moved_op(2, "/s/b.jpg", "/d/b.jpg"),
        ];
        let store = MemStore::with(executed_batch("b1", 1, ops));
        let gw = MemGateway {
            existing: Mutex::new(["/d/a.jpg".into(), "/d/b.jpg".into()].into_iter().collect()),
            ..MemGateway::new()
        };
        let undone = undo_batch("ignored", &store, &gw, &FixedClock, false).unwrap();
        assert_eq!(undone.state, crate::model::BatchState::Undone);
        assert!(gw.existing.lock().unwrap().contains("/s/a.jpg"));
        assert!(gw.existing.lock().unwrap().contains("/s/b.jpg"));
    }

    #[test]
    fn lifo_violation_when_not_latest() {
        let store = MemStore::with(executed_batch(
            "b1",
            1,
            vec![moved_op(1, "/s/a.jpg", "/d/a.jpg")],
        ));
        let gw = MemGateway {
            existing: Mutex::new(["/d/a.jpg".into()].into_iter().collect()),
            ..MemGateway::new()
        };
        let err = undo_batch("b0", &store, &gw, &FixedClock, true).unwrap_err();
        assert_eq!(err.code(), "lifo_violation");
    }

    #[test]
    fn history_empty_when_nothing_executed() {
        let mut b = executed_batch("b1", 1, vec![moved_op(1, "/s/a.jpg", "/d/a.jpg")]);
        b.state = crate::model::BatchState::Undone;
        let store = MemStore::with(b);
        let gw = MemGateway {
            existing: Mutex::new(Default::default()),
            ..MemGateway::new()
        };
        let err = undo_batch("b1", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "history_empty");
    }

    #[test]
    fn mid_batch_undo_failure_rolls_back_the_undo() {
        // Ops 1,2 move cleanly; undo processes them in reverse (2 first, then 1)
        // and must fail on op 1 — which rolls the op-2 inverse back so the
        // batch is exactly as before: retry works instead of bricking.
        let ops = vec![
            moved_op(1, "/s/a.jpg", "/d/a.jpg"),
            moved_op(2, "/s/b.jpg", "/d/b.jpg"),
        ];
        let store = MemStore::with(executed_batch("b1", 1, ops.clone()));
        // op 1's source is occupied → its inverse fails after op 2's applied.
        let gw = MemGateway {
            existing: Mutex::new(
                [
                    "/d/a.jpg".to_string(),
                    "/d/b.jpg".to_string(),
                    "/s/a.jpg".to_string(),
                ]
                .into_iter()
                .collect(),
            ),
            ..MemGateway::new()
        };
        let err = undo_batch("ignored", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "source_path_occupied");
        // Rollback-of-undo: /d/b.jpg is back at its destination, source free.
        assert!(gw.existing.lock().unwrap().contains("/d/b.jpg"));
        assert!(!gw.existing.lock().unwrap().contains("/s/b.jpg"));
        // Batch remains executed → retry is coherent.
        assert_eq!(
            store.get_batch("b1").unwrap().state,
            crate::model::BatchState::Executed
        );
        // And the retry (blocker cleared) succeeds end-to-end.
        gw.existing.lock().unwrap().remove("/s/a.jpg");
        let undone = undo_batch("ignored", &store, &gw, &FixedClock, false).unwrap();
        assert_eq!(undone.state, crate::model::BatchState::Undone);
        assert!(gw.existing.lock().unwrap().contains("/s/a.jpg"));
        assert!(gw.existing.lock().unwrap().contains("/s/b.jpg"));
    }

    #[test]
    fn refuses_when_destination_modified() {
        // Fingerprint at exec differs from the current on-disk fingerprint:
        // simulate by recording a stale value that won't match fp:/d/a.jpg.
        let mut op = moved_op(1, "/s/a.jpg", "/d/a.jpg");
        op.dest_fingerprint_at_exec = Some("fp:STALE".into());
        let store = MemStore::with(executed_batch("b1", 1, vec![op]));
        let gw = MemGateway {
            existing: Mutex::new(["/d/a.jpg".into()].into_iter().collect()),
            ..MemGateway::new()
        };
        let err = undo_batch("b1", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "external_modification");
    }

    #[test]
    fn refuses_when_source_occupied() {
        let op = moved_op(1, "/s/a.jpg", "/d/a.jpg");
        let store = MemStore::with(executed_batch("b1", 1, vec![op]));
        let gw = MemGateway {
            existing: Mutex::new(["/d/a.jpg".into(), "/s/a.jpg".into()].into_iter().collect()),
            ..MemGateway::new()
        };
        let err = undo_batch("b1", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "source_path_occupied");
    }

    #[test]
    fn refuses_a_batch_whose_operations_vanished() {
        // The corrupt/truncated-history shape that `unwrap_or_default` used to
        // turn into a silent, successful no-op undo.
        let store = MemStore::with(executed_batch("b1", 1, vec![]));
        let gw = MemGateway {
            existing: Mutex::new(["/d/a.jpg".into()].into_iter().collect()),
            ..MemGateway::default()
        };
        let err = undo_batch("b1", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "validation_failed");
        assert_eq!(
            store.get_batch("b1").unwrap().state,
            crate::model::BatchState::Executed,
            "the undo slot must not be consumed by a batch it cannot undo"
        );
    }

    #[test]
    fn mark_undone_failure_rolls_the_undo_forward_again() {
        // Inverses applied, then the history write fails. Leaving the files at
        // their sources while history still says `executed` makes every retry
        // fail the destination check — so the undo must be rolled forward.
        let ops = vec![moved_op(1, "/s/a.jpg", "/d/a.jpg")];
        let store = FailingMarkStore(MemStore::with(executed_batch("b1", 1, ops)));
        let gw = MemGateway {
            existing: Mutex::new(["/d/a.jpg".into()].into_iter().collect()),
            ..MemGateway::default()
        };
        let err = undo_batch("b1", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "validation_failed");
        let files = gw.existing.lock().unwrap();
        assert!(
            files.contains("/d/a.jpg"),
            "files must be back at their recorded destinations, got {files:?}"
        );
        assert!(!files.contains("/s/a.jpg"));
    }

    /// Delegates to `MemStore` but fails every `mark_undone`.
    struct FailingMarkStore(MemStore);

    impl crate::gateway::HistoryStore for FailingMarkStore {
        fn append_batch(&self, _b: &BatchRecord) -> Result<(), OrganizerError> {
            unimplemented!()
        }
        fn latest_executed_batch_id(&self) -> Option<String> {
            crate::gateway::HistoryStore::latest_executed_batch_id(&self.0)
        }
        fn mark_undone(&self, _id: &str, _at: &str) -> Result<(), OrganizerError> {
            Err(OrganizerError::ValidationFailed {
                message: "history write failed".into(),
                details: serde_json::Value::Null,
            })
        }
        fn get(&self, id: &str) -> Option<BatchRecord> {
            crate::gateway::HistoryStore::get(&self.0, id)
        }
        fn list(
            &self,
            _l: usize,
            _o: usize,
            _s: Option<crate::model::BatchState>,
        ) -> Vec<BatchRecord> {
            vec![]
        }
        fn total(&self, _s: Option<crate::model::BatchState>) -> usize {
            0
        }
    }
}
