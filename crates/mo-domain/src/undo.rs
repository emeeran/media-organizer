//! Undo under LIFO discipline — port of `backend/domain/undo.py`
//! (FR-33/34/35, NFR-3).

use crate::gateway::{Clock, FilesystemGateway, HistoryStore};
use crate::model::{BatchRecord, OperationKind, OrganizerError};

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

    // Apply inverses in reverse seq order with FR-35 safety checks.
    let mut ordered = batch.operations.clone();
    ordered.sort_by_key(|op| std::cmp::Reverse(op.seq));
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
        let current_fp = gateway.quick_fingerprint(destination);
        let current_size = gateway.size(destination);
        if op
            .dest_size_at_exec
            .map(|s| s != current_size)
            .unwrap_or(false)
            || op
                .dest_fingerprint_at_exec
                .as_deref()
                .map(|f| f != current_fp)
                .unwrap_or(false)
        {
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
    }

    let at = clock.now_utc_iso();
    stores.mark_undone(&target_id, &at)?;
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
    use std::sync::Mutex;

    struct MemStore {
        batches: Mutex<Vec<BatchRecord>>,
    }
    impl MemStore {
        fn with(b: BatchRecord) -> Self {
            Self {
                batches: Mutex::new(vec![b]),
            }
        }
    }
    impl HistoryStore for MemStore {
        fn append_batch(&self, _b: &BatchRecord) -> Result<(), OrganizerError> {
            unimplemented!()
        }
        fn latest_executed_batch_id(&self) -> Option<String> {
            self.batches
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|b| b.state == crate::model::BatchState::Executed)
                .map(|b| b.batch_id.clone())
        }
        fn mark_undone(&self, id: &str, _at: &str) -> Result<(), OrganizerError> {
            for b in self.batches.lock().unwrap().iter_mut() {
                if b.batch_id == id {
                    b.state = crate::model::BatchState::Undone;
                }
            }
            Ok(())
        }
        fn get(&self, id: &str) -> Option<BatchRecord> {
            self.batches
                .lock()
                .unwrap()
                .iter()
                .find(|b| b.batch_id == id)
                .cloned()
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

    struct MemGateway {
        files: Mutex<std::collections::HashSet<String>>,
    }
    impl FilesystemGateway for MemGateway {
        fn mv(&self, s: &str, d: &str) -> Result<(), OrganizerError> {
            self.files.lock().unwrap().remove(s);
            self.files.lock().unwrap().insert(d.to_string());
            Ok(())
        }
        fn exists(&self, p: &str) -> bool {
            self.files.lock().unwrap().contains(p)
        }
        fn size(&self, _p: &str) -> u64 {
            1
        }
        fn quick_fingerprint(&self, p: &str) -> String {
            format!("fp:{p}")
        }
        fn list_dir(&self, _p: &str) -> Vec<String> {
            vec![]
        }
        fn walk(&self, _r: &str) -> Vec<(String, Vec<String>)> {
            vec![]
        }
    }

    struct FixedClock;
    impl Clock for FixedClock {
        fn now_utc_iso(&self) -> String {
            "2026-08-16T00:00:00Z".into()
        }
    }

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
            dest_size_at_exec: Some(1),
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
            files: Mutex::new(["/d/a.jpg".into(), "/d/b.jpg".into()].into_iter().collect()),
        };
        let undone = undo_batch("ignored", &store, &gw, &FixedClock, false).unwrap();
        assert_eq!(undone.state, crate::model::BatchState::Undone);
        assert!(gw.files.lock().unwrap().contains("/s/a.jpg"));
        assert!(gw.files.lock().unwrap().contains("/s/b.jpg"));
    }

    #[test]
    fn lifo_violation_when_not_latest() {
        let store = MemStore::with(executed_batch(
            "b1",
            1,
            vec![moved_op(1, "/s/a.jpg", "/d/a.jpg")],
        ));
        let gw = MemGateway {
            files: Mutex::new(["/d/a.jpg".into()].into_iter().collect()),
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
            files: Mutex::new(Default::default()),
        };
        let err = undo_batch("b1", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "history_empty");
    }

    #[test]
    fn refuses_when_destination_modified() {
        // Fingerprint at exec differs from the current on-disk fingerprint:
        // simulate by recording a stale value that won't match fp:/d/a.jpg.
        let mut op = moved_op(1, "/s/a.jpg", "/d/a.jpg");
        op.dest_fingerprint_at_exec = Some("fp:STALE".into());
        let store = MemStore::with(executed_batch("b1", 1, vec![op]));
        let gw = MemGateway {
            files: Mutex::new(["/d/a.jpg".into()].into_iter().collect()),
        };
        let err = undo_batch("b1", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "external_modification");
    }

    #[test]
    fn refuses_when_source_occupied() {
        let op = moved_op(1, "/s/a.jpg", "/d/a.jpg");
        let store = MemStore::with(executed_batch("b1", 1, vec![op]));
        let gw = MemGateway {
            files: Mutex::new(["/d/a.jpg".into(), "/s/a.jpg".into()].into_iter().collect()),
        };
        let err = undo_batch("b1", &store, &gw, &FixedClock, false).unwrap_err();
        assert_eq!(err.code(), "source_path_occupied");
    }
}
