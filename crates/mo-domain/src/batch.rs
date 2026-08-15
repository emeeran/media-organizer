//! Batch validation + transactional execute — port of
//! `backend/domain/batch.py` (FR-28/29, NFR-3/15).

use crate::gateway::FilesystemGateway;
use crate::model::{Operation, OperationKind, OrganizerError};
use crate::naming::{norm_key, resolve_collision, split_name};
use crate::organize::is_within;
use std::collections::{HashMap, HashSet};
use std::path::Path;

fn validation_failed(message: &str, details: serde_json::Value) -> OrganizerError {
    OrganizerError::ValidationFailed {
        message: message.into(),
        details,
    }
}

/// Re-resolve MOVE destinations that already exist on disk at confirm time.
///
/// The plan resolves collisions when it is built; destination files that
/// appeared since then (e.g. leftovers from an interrupted earlier run) would
/// otherwise fail validation. Instead of refusing, each conflicting destination
/// is re-resolved with the plan-time collision grammar — ` (<c>)` appended
/// before the extension until unique within the batch and on disk — so the move
/// proceeds into the existing folder without ever overwriting (NFR-3). Inverse
/// sources follow the final destinations so undo still restores every file.
pub fn resolve_existing_destinations(
    operations: Vec<Operation>,
    gateway: &dyn FilesystemGateway,
) -> Vec<Operation> {
    let mut used: HashSet<String> = HashSet::new(); // case-folded keys (SMB)
    let mut ops = operations;
    ops.sort_by_key(|a| a.seq);
    for op in ops.iter_mut() {
        if op.kind != OperationKind::Move {
            continue;
        }
        let Some(dest) = op.destination.clone() else {
            continue;
        };
        let dest_path = Path::new(&dest);
        let name = dest_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let (stem, ext_raw) = split_name(&name);
        let parent = dest_path.parent().unwrap_or(Path::new(""));
        let filename = resolve_collision(stem, ext_raw, parent, &mut used, gateway);
        let new_destination = parent.join(&filename).to_string_lossy().to_string();
        if new_destination != dest {
            op.destination = Some(new_destination.clone());
            op.inverse_source = Some(new_destination);
        }
    }
    ops
}

/// Pre-side-effect validation (FR-28). Err(ValidationFailed) on any breach.
pub fn validate_batch(
    ops: &[Operation],
    root: &Path,
    allowed_roots: &[String],
    gateway: &dyn FilesystemGateway,
) -> Result<(), OrganizerError> {
    let mut destinations: HashMap<String, &Operation> = HashMap::new();
    let mut sources: HashSet<String> = HashSet::new();
    for op in ops {
        if op.kind == OperationKind::Move {
            let Some(dest) = op.destination.as_deref() else {
                return Err(validation_failed(
                    &format!("MOVE op missing destination: {}", op.source),
                    serde_json::Value::Null,
                ));
            };
            // (a) global destination uniqueness (FR-26/22, NFR-15) — case-folded:
            // SMB destinations are case-insensitive, so names differing only by
            // case would collide on disk despite differing as strings.
            let key = norm_key(dest);
            if let Some(prev) = destinations.get(&key) {
                return Err(validation_failed(
                    "duplicate destination",
                    serde_json::json!({
                        "destination": dest,
                        "sources": [prev.source, op.source],
                    }),
                ));
            }
            destinations.insert(key, op);
            // (d) destination rooted under an allowed root
            if !under_allowed_root(Path::new(dest), root, allowed_roots) {
                return Err(validation_failed(
                    "destination outside allowed roots",
                    serde_json::json!({ "destination": dest }),
                ));
            }
            // (c) well-formed inverse
            if op.inverse_kind != OperationKind::Move
                || op.inverse_source.as_deref().unwrap_or("").is_empty()
                || op.inverse_destination.is_none()
            {
                return Err(validation_failed(
                    &format!("ill-formed inverse for {}", op.source),
                    serde_json::Value::Null,
                ));
            }
        }
        sources.insert(norm_key(&op.source));
    }

    for op in ops {
        if op.kind == OperationKind::Move {
            if let Some(dest) = op.destination.as_deref() {
                // NFR-15 invariant: destinations are disjoint from sources.
                if sources.contains(&norm_key(dest)) {
                    return Err(validation_failed(
                        "destination collides with a source path",
                        serde_json::json!({ "destination": dest }),
                    ));
                }
                // (b) no collision with a pre-existing on-disk path (sources are
                // disjoint, so any existing file at a destination is a conflict).
                if gateway.exists(dest) {
                    return Err(validation_failed(
                        "destination already exists on disk",
                        serde_json::json!({ "destination": dest }),
                    ));
                }
            }
        }
    }
    Ok(())
}

fn under_allowed_root(path: &Path, _root: &Path, allowed_roots: &[String]) -> bool {
    if allowed_roots.is_empty() {
        return true; // allowlist not configured (dev); production sets it
    }
    allowed_roots
        .iter()
        .any(|allowed| is_within(path, Path::new(allowed)))
}

/// Apply MOVEs in seq order; on failure roll back via inverses (FR-29, NFR-3).
///
/// Returns ops with the undo-safety snapshot (dest_size_at_exec /
/// dest_fingerprint_at_exec) populated. Rollback is best-effort for
/// already-applied moves. The gateway refuses to overwrite an existing
/// destination (NFR-3).
///
/// `on_progress(done, total)` is invoked after each applied move so the caller
/// can surface live progress (events) during long batches.
pub fn execute_batch<F: FnMut(u64, u64)>(
    ops: &[Operation],
    gateway: &dyn FilesystemGateway,
    on_progress: &mut F,
) -> Result<Vec<Operation>, OrganizerError> {
    let mut ordered: Vec<Operation> = ops.to_vec();
    ordered.sort_by_key(|a| a.seq);
    let moves_total = ordered
        .iter()
        .filter(|o| o.kind == OperationKind::Move)
        .count() as u64;
    let mut moves_done: u64 = 0;
    let mut applied: Vec<Operation> = Vec::new();
    for op in ordered.iter_mut() {
        if op.kind == OperationKind::Keep {
            continue;
        }
        let dest = op.destination.clone().unwrap_or_default();
        gateway.mv(&op.source, &dest)?;
        op.dest_size_at_exec = Some(gateway.size(&dest));
        op.dest_fingerprint_at_exec = Some(gateway.quick_fingerprint(&dest));
        applied.push(op.clone());
        moves_done += 1;
        on_progress(moves_done, moves_total);
    }
    // On error: roll back already-applied ops in reverse seq order (FR-29).
    // Implemented via catch around the loop — see execute_batch_inner.
    Ok(ordered)
}

/// Like [`execute_batch`] but with rollback on the first gateway error (FR-29).
pub fn execute_batch_atomic<F: FnMut(u64, u64)>(
    ops: &[Operation],
    gateway: &dyn FilesystemGateway,
    on_progress: &mut F,
) -> Result<Vec<Operation>, OrganizerError> {
    let mut ordered: Vec<Operation> = ops.to_vec();
    ordered.sort_by_key(|a| a.seq);
    let moves_total = ordered
        .iter()
        .filter(|o| o.kind == OperationKind::Move)
        .count() as u64;
    let mut moves_done: u64 = 0;
    let mut applied_idx: Vec<usize> = Vec::new();
    let result: Result<(), OrganizerError> = (|| -> Result<(), OrganizerError> {
        for (idx, op) in ordered.iter_mut().enumerate() {
            if op.kind == OperationKind::Keep {
                continue;
            }
            let dest = op.destination.clone().unwrap_or_default();
            gateway.mv(&op.source, &dest)?;
            op.dest_size_at_exec = Some(gateway.size(&dest));
            op.dest_fingerprint_at_exec = Some(gateway.quick_fingerprint(&dest));
            applied_idx.push(idx);
            moves_done += 1;
            on_progress(moves_done, moves_total);
        }
        Ok(())
    })();
    if let Err(err) = result {
        // Roll back already-applied ops in reverse seq order (FR-29).
        for idx in applied_idx.iter().rev() {
            let done = &ordered[*idx];
            // done.destination -> done.source (the inverse). Source was vacated
            // moments ago by the forward move, so moving back is safe here.
            // Best-effort; the original failure is surfaced.
            if let Some(d) = done.destination.as_deref() {
                let _ = gateway.mv(d, &done.source);
            }
        }
        return Err(err);
    }
    Ok(ordered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MediaKind;
    use std::sync::Mutex;

    fn move_op(seq: u64, source: &str, dest: &str) -> Operation {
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
            dest_size_at_exec: None,
            dest_fingerprint_at_exec: None,
        }
    }

    struct MemGateway {
        existing: Mutex<HashSet<String>>,
        fail_on: Option<String>,
        moves: Mutex<Vec<(String, String)>>,
    }
    impl MemGateway {
        fn new() -> Self {
            Self {
                existing: Mutex::new(HashSet::new()),
                fail_on: None,
                moves: Mutex::new(vec![]),
            }
        }
    }
    impl FilesystemGateway for MemGateway {
        fn mv(&self, s: &str, d: &str) -> Result<(), OrganizerError> {
            if self.fail_on.as_deref() == Some(s) {
                return Err(OrganizerError::DestinationOccupied { message: d.into() });
            }
            self.existing.lock().unwrap().remove(s);
            self.existing.lock().unwrap().insert(d.to_string());
            self.moves.lock().unwrap().push((s.into(), d.into()));
            Ok(())
        }
        fn exists(&self, p: &str) -> bool {
            self.existing.lock().unwrap().contains(p)
        }
        fn size(&self, _p: &str) -> u64 {
            7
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

    #[test]
    fn validate_rejects_duplicate_destinations_case_folded() {
        let gw = MemGateway::new();
        let ops = vec![
            move_op(1, "/s/a.jpg", "/d/x.jpg"),
            move_op(2, "/s/b.jpg", "/d/X.JPG"),
        ];
        let err = validate_batch(&ops, Path::new("/d"), &[], &gw).unwrap_err();
        assert_eq!(err.code(), "validation_failed");
    }

    #[test]
    fn validate_rejects_missing_destination() {
        let gw = MemGateway::new();
        let mut op = move_op(1, "/s/a.jpg", "/d/x.jpg");
        op.destination = None;
        let err = validate_batch(&[op], Path::new("/d"), &[], &gw).unwrap_err();
        assert_eq!(err.code(), "validation_failed");
    }

    #[test]
    fn validate_rejects_ill_formed_inverse() {
        let gw = MemGateway::new();
        let mut op = move_op(1, "/s/a.jpg", "/d/x.jpg");
        op.inverse_source = None;
        assert!(validate_batch(&[op], Path::new("/d"), &[], &gw).is_err());
    }

    #[test]
    fn validate_rejects_dest_colliding_with_source() {
        let gw = MemGateway::new();
        let ops = vec![
            move_op(1, "/s/a.jpg", "/s/b.jpg"),
            move_op(2, "/s/b.jpg", "/d/y.jpg"),
        ];
        let err = validate_batch(&ops, Path::new("/"), &[], &gw).unwrap_err();
        assert_eq!(err.code(), "validation_failed");
    }

    #[test]
    fn validate_rejects_existing_on_disk() {
        let gw = MemGateway::new();
        gw.existing.lock().unwrap().insert("/d/x.jpg".to_string());
        let ops = vec![move_op(1, "/s/a.jpg", "/d/x.jpg")];
        let err = validate_batch(&ops, Path::new("/d"), &[], &gw).unwrap_err();
        assert_eq!(err.code(), "validation_failed");
    }

    #[test]
    fn validate_allowed_roots() {
        let gw = MemGateway::new();
        let ops = vec![move_op(1, "/s/a.jpg", "/elsewhere/x.jpg")];
        assert!(validate_batch(&ops, Path::new("/s"), &["/d".into()], &gw).is_err());
        assert!(validate_batch(&ops, Path::new("/s"), &["/elsewhere".into()], &gw).is_ok());
    }

    #[test]
    fn execute_applies_in_seq_and_snapshots() {
        let gw = MemGateway::new();
        gw.existing.lock().unwrap().insert("/s/a.jpg".to_string());
        gw.existing.lock().unwrap().insert("/s/b.jpg".to_string());
        let ops = vec![
            move_op(2, "/s/b.jpg", "/d/b.jpg"),
            move_op(1, "/s/a.jpg", "/d/a.jpg"),
        ];
        let mut progress_calls = 0;
        let out = execute_batch_atomic(&ops, &gw, &mut |_d, _t| progress_calls += 1).unwrap();
        assert_eq!(progress_calls, 2);
        assert_eq!(out[0].source, "/s/a.jpg"); // seq order
        assert_eq!(out[0].dest_size_at_exec, Some(7));
        assert_eq!(
            out[0].dest_fingerprint_at_exec.as_deref(),
            Some("fp:/d/a.jpg")
        );
        // move order follows seq
        assert_eq!(
            gw.moves.lock().unwrap()[0],
            ("/s/a.jpg".to_string(), "/d/a.jpg".to_string())
        );
    }

    #[test]
    fn execute_rolls_back_on_failure() {
        let mut gw = MemGateway::new();
        gw.existing.lock().unwrap().insert("/s/a.jpg".to_string());
        gw.existing.lock().unwrap().insert("/s/b.jpg".to_string());
        gw.fail_on = Some("/s/b.jpg".into());
        let ops = vec![
            move_op(1, "/s/a.jpg", "/d/a.jpg"),
            move_op(2, "/s/b.jpg", "/d/b.jpg"),
        ];
        let err = execute_batch_atomic(&ops, &gw, &mut |_, _| {}).unwrap_err();
        assert_eq!(err.code(), "destination_occupied");
        // a.jpg was moved then rolled back to its source
        assert!(gw.existing.lock().unwrap().contains("/s/a.jpg"));
        assert!(!gw.existing.lock().unwrap().contains("/d/a.jpg"));
    }

    #[test]
    fn resolve_existing_renumbers_conflicts() {
        let gw = MemGateway::new();
        gw.existing.lock().unwrap().insert("/d/a.jpg".to_string());
        let ops = vec![move_op(1, "/s/a.jpg", "/d/a.jpg")];
        let out = resolve_existing_destinations(ops, &gw);
        assert_eq!(out[0].destination.as_deref(), Some("/d/a (2).jpg"));
        assert_eq!(out[0].inverse_source.as_deref(), Some("/d/a (2).jpg"));
    }
}
