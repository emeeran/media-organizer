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
        // A source must appear in exactly one MOVE op: two moves for one file
        // means the first vacates it and the second fails mid-batch.
        if !sources.insert(norm_key(&op.source)) {
            return Err(validation_failed(
                "duplicate source in batch",
                serde_json::json!({ "source": op.source }),
            ));
        }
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

/// A batch that failed (or was cancelled) mid-execute, after the best-effort
/// rollback of already-applied moves (FR-29).
///
/// The `rolled_back` / `unrolled` split is what lets the caller decide what the
/// pending batch row still means: any `unrolled` seq means the unwind itself
/// failed, files remain at their destinations, and the pending row is the only
/// record of where they live — it must NOT be abandoned.
#[derive(Debug)]
pub struct BatchFailure {
    /// The original error that aborted the batch.
    pub err: OrganizerError,
    /// seqs of applied ops successfully moved back to their sources.
    pub rolled_back: Vec<u64>,
    /// seqs of applied ops whose inverse move failed — the files are still at
    /// their destinations and only the pending batch row describes them.
    pub unrolled: Vec<u64>,
}

impl BatchFailure {
    /// True when every applied move made it back to its source.
    pub fn rollback_clean(&self) -> bool {
        self.unrolled.is_empty()
    }
}

impl From<OrganizerError> for BatchFailure {
    fn from(err: OrganizerError) -> Self {
        Self {
            err,
            rolled_back: Vec::new(),
            unrolled: Vec::new(),
        }
    }
}

/// Apply MOVEs in seq order; on failure roll back via inverses (FR-29, NFR-3).
///
/// Returns ops with the undo-safety snapshot (dest_size_at_exec /
/// dest_fingerprint_at_exec) populated. Rollback is best-effort for
/// already-applied moves: applied ops are moved back to their sources in
/// reverse seq order, and [`BatchFailure`] reports which seqs made it back and
/// which did not. The gateway refuses to overwrite an existing destination
/// (NFR-3).
///
/// `on_progress(done, total)` is invoked after each applied move so the caller
/// can surface live progress (events) during long batches.
///
/// `cancel()` is polled before each move. Without it, STOP was honoured only
/// during scanning, so a confirmed batch kept relocating tens of thousands of
/// files after the user had asked the run to stop — the one phase where the
/// damage is real. A cancelled batch rolls back exactly like a failed one.
pub fn execute_batch_atomic<F: FnMut(u64, u64)>(
    ops: &[Operation],
    gateway: &dyn FilesystemGateway,
    on_progress: &mut F,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Operation>, BatchFailure> {
    let mut ordered: Vec<Operation> = ops.to_vec();
    ordered.sort_by_key(|a| a.seq);
    let moves_total = ordered
        .iter()
        .filter(|o| o.kind == OperationKind::Move)
        .count() as u64;
    let mut moves_done: u64 = 0;
    let mut applied_idx: Vec<usize> = Vec::new();
    let result: Result<(), BatchFailure> = (|| -> Result<(), BatchFailure> {
        for (idx, op) in ordered.iter_mut().enumerate() {
            if op.kind == OperationKind::Keep {
                continue;
            }
            if cancel() {
                return Err(OrganizerError::ValidationFailed {
                    message: "cancelled".into(),
                    details: serde_json::Value::Null,
                }
                .into());
            }
            let dest = op.destination.clone().unwrap_or_default();
            gateway.mv(&op.source, &dest)?;
            op.dest_size_at_exec = gateway.size(&dest);
            op.dest_fingerprint_at_exec = gateway.quick_fingerprint(&dest);
            applied_idx.push(idx);
            moves_done += 1;
            on_progress(moves_done, moves_total);
        }
        Ok(())
    })();
    if let Err(mut failure) = result {
        // Roll back already-applied ops in reverse seq order (FR-29).
        for idx in applied_idx.iter().rev() {
            let done = &ordered[*idx];
            // done.destination -> done.source (the inverse). Source was vacated
            // moments ago by the forward move, so moving back is safe here.
            // Best-effort — but a failed inverse is reported, never swallowed:
            // that seq's file is still at its destination and the pending
            // batch row is the only record of it.
            let mut rolled = false;
            if let Some(d) = done.destination.as_deref() {
                if gateway.mv(d, &done.source).is_ok() {
                    rolled = true;
                }
            }
            if rolled {
                failure.rolled_back.push(done.seq);
            } else {
                failure.unrolled.push(done.seq);
            }
        }
        return Err(failure);
    }
    Ok(ordered)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MediaKind;
    use crate::test_support::MemGateway;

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

    #[test]
    fn validate_rejects_duplicate_sources() {
        let gw = MemGateway::new();
        // Two ops both moving /s/a.jpg → distinct destinations.
        let ops = vec![
            move_op(1, "/s/a.jpg", "/d/x.jpg"),
            move_op(2, "/s/a.jpg", "/d/y.jpg"),
        ];
        let err = validate_batch(&ops, Path::new("/"), &[], &gw).unwrap_err();
        assert_eq!(err.code(), "validation_failed");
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
        let out =
            execute_batch_atomic(&ops, &gw, &mut |_d, _t| progress_calls += 1, &|| false).unwrap();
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
        let gw = MemGateway {
            fail_on: vec!["/s/b.jpg".into()],
            ..MemGateway::new()
        };
        gw.existing.lock().unwrap().insert("/s/a.jpg".to_string());
        gw.existing.lock().unwrap().insert("/s/b.jpg".to_string());
        let ops = vec![
            move_op(1, "/s/a.jpg", "/d/a.jpg"),
            move_op(2, "/s/b.jpg", "/d/b.jpg"),
        ];
        let failure = execute_batch_atomic(&ops, &gw, &mut |_, _| {}, &|| false).unwrap_err();
        assert_eq!(failure.err.code(), "destination_occupied");
        assert!(failure.rollback_clean());
        assert_eq!(failure.rolled_back, vec![1]);
        // a.jpg was moved then rolled back to its source
        assert!(gw.existing.lock().unwrap().contains("/s/a.jpg"));
        assert!(!gw.existing.lock().unwrap().contains("/d/a.jpg"));
    }

    #[test]
    fn rollback_failure_reports_dirty_unwind() {
        // op 3's forward move fails; op 1's INVERSE move then also fails. The
        // caller must learn that a.jpg is still stranded at its destination —
        // a plain error would invite abandoning the only record of it.
        let gw = MemGateway {
            fail_on: vec!["/s/c.jpg".into(), "/d/a.jpg".into()],
            ..MemGateway::new()
        };
        gw.existing.lock().unwrap().insert("/s/a.jpg".to_string());
        gw.existing.lock().unwrap().insert("/s/b.jpg".to_string());
        gw.existing.lock().unwrap().insert("/s/c.jpg".to_string());
        let ops = vec![
            move_op(1, "/s/a.jpg", "/d/a.jpg"),
            move_op(2, "/s/b.jpg", "/d/b.jpg"),
            move_op(3, "/s/c.jpg", "/d/c.jpg"),
        ];
        let failure = execute_batch_atomic(&ops, &gw, &mut |_, _| {}, &|| false).unwrap_err();
        assert_eq!(failure.err.code(), "destination_occupied");
        assert!(!failure.rollback_clean(), "op 1's inverse failed");
        assert_eq!(failure.unrolled, vec![1]);
        assert_eq!(failure.rolled_back, vec![2]);
        let files = gw.existing.lock().unwrap();
        assert!(files.contains("/d/a.jpg"), "stranded at destination");
        assert!(!files.contains("/s/a.jpg"));
        assert!(files.contains("/s/b.jpg"), "op 2 rolled back cleanly");
        assert!(!files.contains("/d/b.jpg"));
    }

    #[test]
    fn cancel_between_moves_rolls_back_and_reports_cancelled() {
        // STOP pressed after the first move: the batch must unwind rather than
        // keep relocating files the user asked it to leave alone.
        let gw = MemGateway::new();
        gw.existing.lock().unwrap().insert("/s/a.jpg".to_string());
        gw.existing.lock().unwrap().insert("/s/b.jpg".to_string());
        let ops = vec![
            move_op(1, "/s/a.jpg", "/d/a.jpg"),
            move_op(2, "/s/b.jpg", "/d/b.jpg"),
        ];
        // Cell, not a captured `mut`: the cancel probe is `&dyn Fn`, which may
        // not mutate its captures.
        let seen = std::cell::Cell::new(0usize);
        let failure = execute_batch_atomic(&ops, &gw, &mut |_, _| {}, &|| {
            seen.set(seen.get() + 1);
            seen.get() > 1
        })
        .unwrap_err();
        assert_eq!(failure.err.code(), "validation_failed");
        assert_eq!(failure.err.to_string(), "cancelled");
        assert!(failure.rollback_clean());
        assert_eq!(failure.rolled_back, vec![1]);
        let files = gw.existing.lock().unwrap();
        assert!(files.contains("/s/a.jpg"), "first move must be rolled back");
        assert!(!files.contains("/d/a.jpg"));
        assert!(files.contains("/s/b.jpg"), "second move must never happen");
        assert!(!files.contains("/d/b.jpg"));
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
