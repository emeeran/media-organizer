//! Shared in-memory gateway + store fakes for unit tests (test-only).

#![cfg(test)]

use crate::gateway::{Clock, FilesystemGateway};
use crate::model::{BatchRecord, BatchState, OrganizerError};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// In-memory filesystem: tracks existing paths, records moves, can be told to
/// fail moves whose source is one of the listed paths (for rollback tests).
pub struct MemGateway {
    pub existing: Mutex<HashSet<String>>,
    pub fail_on: Vec<String>,
    pub moves: Mutex<Vec<(String, String)>>,
    pub dirs: Mutex<HashMap<String, Vec<String>>>,
}

impl Default for MemGateway {
    fn default() -> Self {
        Self::new()
    }
}

impl MemGateway {
    pub fn new() -> Self {
        Self {
            existing: Mutex::new(HashSet::new()),
            fail_on: Vec::new(),
            moves: Mutex::new(vec![]),
            dirs: Mutex::new(HashMap::new()),
        }
    }
    /// With a directory listing for sidecar discovery (path → file names).
    pub fn with_dirs(dirs: HashMap<String, Vec<String>>) -> Self {
        let gw = Self::new();
        *gw.dirs.lock().unwrap() = dirs;
        gw
    }
}

impl FilesystemGateway for MemGateway {
    fn mv(&self, s: &str, d: &str) -> Result<(), OrganizerError> {
        if self.fail_on.iter().any(|f| f == s) {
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
    /// A path the fake cannot see reports "unmeasurable" (`None`) rather than a
    /// fabricated 0 or hash — that is the distinction the undo guards depend on.
    fn size(&self, p: &str) -> Option<u64> {
        self.exists(p).then_some(7)
    }
    fn quick_fingerprint(&self, p: &str) -> Option<String> {
        self.exists(p).then(|| format!("fp:{p}"))
    }
    fn list_dir(&self, p: &str) -> Vec<String> {
        self.dirs
            .lock()
            .unwrap()
            .get(p)
            .cloned()
            .unwrap_or_default()
    }
    fn walk(&self, _r: &str) -> Vec<(String, Vec<String>)> {
        vec![]
    }
}

/// Deterministic clock for undo tests.
pub struct FixedClock;

impl Clock for FixedClock {
    fn now_utc_iso(&self) -> String {
        "2026-08-16T00:00:00Z".into()
    }
}

/// In-memory history store for undo tests.
pub struct MemStore {
    pub batches: Mutex<Vec<BatchRecord>>,
}

impl MemStore {
    pub fn with(b: BatchRecord) -> Self {
        Self {
            batches: Mutex::new(vec![b]),
        }
    }
}

impl crate::gateway::HistoryStore for MemStore {
    fn append_batch(&self, _b: &BatchRecord) -> Result<(), OrganizerError> {
        unimplemented!("not needed by undo tests")
    }
    fn latest_executed_batch_id(&self) -> Option<String> {
        self.batches
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|b| b.state == BatchState::Executed)
            .map(|b| b.batch_id.clone())
    }
    fn mark_undone(&self, id: &str, _at: &str) -> Result<(), OrganizerError> {
        for b in self.batches.lock().unwrap().iter_mut() {
            if b.batch_id == id {
                b.state = BatchState::Undone;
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
    fn list(&self, _l: usize, _o: usize, _s: Option<BatchState>) -> Vec<BatchRecord> {
        vec![]
    }
    fn total(&self, _s: Option<BatchState>) -> usize {
        0
    }
}
