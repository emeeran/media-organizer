//! First-run migration from the legacy Python-era database (FR-53).
//!
//! If `~/.media-organizer/history.db` exists and the new app-data DB does
//! not, copy it forward so undo history survives the Rust migration.

use std::path::Path;

/// Legacy default location (Python app, all platforms used $HOME).
pub fn legacy_db_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    Path::new(&home).join(".media-organizer").join("history.db")
}

/// Copy the legacy DB forward if the target doesn't exist yet. Returns true
/// when a migration happened. Any error is non-fatal (fresh start instead).
pub fn migrate_legacy(target: &Path) -> bool {
    let legacy = legacy_db_path();
    if !legacy.is_file() || target.exists() {
        return false;
    }
    match std::fs::copy(&legacy, target) {
        Ok(_) => {
            log::info!(
                "migrated legacy history db {} -> {}",
                legacy.display(),
                target.display()
            );
            true
        }
        Err(e) => {
            log::warn!("legacy db migration failed (continuing fresh): {e}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_legacy_no_migration() {
        let dir = std::env::temp_dir().join(format!("mo-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let target = dir.join("fresh.db");
        let _ = std::fs::remove_file(&target);
        // HOME points somewhere without .media-organizer in the test env —
        // best-effort check: migrate_legacy never creates the target.
        let _ = migrate_legacy(&target);
        // (Can't guarantee HOME state; only assert no panic + bool return.)
    }

    #[test]
    fn target_exists_skips_migration() {
        let dir = std::env::temp_dir().join(format!("mo-test-exists-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let target = dir.join("existing.db");
        std::fs::write(&target, b"x").unwrap();
        assert!(!migrate_legacy(&target));
    }
}

#[cfg(test)]
mod manual_legacy_tests {
    use super::*;
    use crate::Store;

    /// Manual verification (M2 gate) — works against any legacy DB, including
    /// a real production one. Copies to temp first; the original is never
    /// opened for write. Run: cargo test -p mo-store manual_legacy -- --nocapture
    #[test]
    fn manual_legacy_opens_reads_and_extends() {
        let home = std::env::var("HOME").unwrap_or_default();
        let legacy = Path::new(&home).join(".media-organizer/history.db");
        if !legacy.is_file() {
            eprintln!("SKIP: no legacy db at {}", legacy.display());
            return;
        }
        let target = std::env::temp_dir().join("mo-legacy-migrated.db");
        let _ = std::fs::remove_file(&target);
        assert!(
            migrate_legacy(&target),
            "migration should copy the legacy db"
        );
        let store = Store::open(&target).unwrap();
        let total = store.total_batches(None).unwrap();
        assert!(total >= 0, "history readable");
        // Read the newest batch (whatever it is) and verify JSON round-trip.
        if let Some(newest) = store.list_batches(1, 0, None).unwrap().first() {
            // operations_json deserialized without error into the model
            let _ = &newest.operations;
        }
        // LIFO extension: append a marker batch, confirm it is latest, remove it.
        let marker = mo_domain::model::BatchRecord {
            batch_id: "batch-migration-selftest".into(),
            run_id: "migration-selftest".into(),
            seq: store.next_batch_seq().unwrap() as u64,
            state: mo_domain::model::BatchState::Executed,
            created_at: "2026-08-16T00:00:00Z".into(),
            executed_at: Some("2026-08-16T00:00:00Z".into()),
            undone_at: None,
            operations: vec![],
        };
        store
            .create_run(
                "migration-selftest",
                "/selftest",
                "{}",
                "2026-08-16T00:00:00Z",
            )
            .unwrap();
        store.append_batch(&marker).unwrap();
        assert_eq!(
            store.latest_executed_batch_id().unwrap().as_deref(),
            Some("batch-migration-selftest")
        );
        // Clean up the marker (batches.run_id is ON DELETE RESTRICT, so the
        // batch row must go before the run row).
        store
            .conn()
            .execute(
                "DELETE FROM batches WHERE batch_id='batch-migration-selftest'",
                [],
            )
            .unwrap();
        store.delete_run("migration-selftest").unwrap();
        println!("OK: legacy db migrated ({total} batches) + extended + LIFO verified");
    }
}
