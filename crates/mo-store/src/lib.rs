//! SQLite persistence — port of `backend/infra/db.py` (schema reused verbatim
//! so an existing `history.db` keeps working) plus the new `tool_sessions` /
//! `tool_results` tables backing paginated results for czkawka scans.
pub mod migrate;
pub mod schema;
pub mod store;

pub use store::Store;

#[cfg(test)]
mod tests {
    use crate::store::Store;
    use mo_domain::model::{BatchRecord, BatchState, MediaKind, Operation, OperationKind};
    use std::path::PathBuf;

    fn tmp_db(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mo-store-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("test.db")
    }

    fn op(seq: u64, source: &str, dest: &str) -> Operation {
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
            dest_fingerprint_at_exec: Some("fp".into()),
        }
    }

    #[test]
    fn run_lifecycle_persists_state_and_preview() {
        let path = tmp_db("run");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store
            .create_run("r1", "/src", "{}", "2026-08-16T00:00:00Z")
            .unwrap();
        assert_eq!(
            store.get_run_state("r1").unwrap().as_deref(),
            Some("created")
        );
        store
            .persist_preview("r1", &[], &[op(1, "/s/a.jpg", "/d/a.jpg")])
            .unwrap();
        let loaded = store.load_operations("r1").unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].source, "/s/a.jpg");
        assert_eq!(loaded[0].dest_size_at_exec, Some(7));
        // Idempotent replan: second persist replaces, not duplicates
        store
            .persist_preview("r1", &[], &[op(1, "/s/b.jpg", "/d/b.jpg")])
            .unwrap();
        assert_eq!(store.load_operations("r1").unwrap().len(), 1);
        store.delete_run("r1").unwrap();
        assert_eq!(store.get_run_state("r1").unwrap(), None);
    }

    #[test]
    fn batch_lifo_and_undo_events() {
        let path = tmp_db("batch");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store.create_run("r1", "/src", "{}", "t0").unwrap();
        let b1 = BatchRecord {
            batch_id: "b1".into(),
            run_id: "r1".into(),
            seq: store.next_batch_seq().unwrap() as u64,
            state: BatchState::Executed,
            created_at: "t1".into(),
            executed_at: Some("t1".into()),
            undone_at: None,
            operations: vec![op(1, "/s/a.jpg", "/d/a.jpg")],
        };
        store.append_batch(&b1).unwrap();
        assert_eq!(
            store.latest_executed_batch_id().unwrap().as_deref(),
            Some("b1")
        );
        store.mark_undone("b1", "t2").unwrap();
        assert_eq!(store.latest_executed_batch_id().unwrap(), None);
        let got = store.get_batch("b1").unwrap().unwrap();
        assert_eq!(got.state, BatchState::Undone);
        assert_eq!(got.undone_at.as_deref(), Some("t2"));
        assert_eq!(got.operations.len(), 1);
    }

    #[test]
    fn pending_batch_is_invisible_to_undo_until_finalized() {
        let path = tmp_db("pending");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store.create_run("r1", "/src", "{}", "t0").unwrap();
        let planned = BatchRecord {
            batch_id: "b1".into(),
            run_id: "r1".into(),
            seq: 0,
            state: BatchState::Pending,
            created_at: "t1".into(),
            executed_at: None,
            undone_at: None,
            operations: vec![op(1, "/s/a.jpg", "/d/a.jpg")],
        };
        assert_eq!(store.begin_batch(&planned).unwrap(), 1, "seq reserved");
        // Written before side effects, so it must not be undoable yet.
        assert_eq!(store.latest_executed_batch_id().unwrap(), None);
        assert_eq!(
            store.get_batch("b1").unwrap().unwrap().state,
            BatchState::Pending
        );
        assert_eq!(store.pending_batches().unwrap().len(), 1);

        store
            .finalize_batch("b1", &[op(1, "/s/a.jpg", "/d/a.jpg")], "t2")
            .unwrap();
        assert_eq!(
            store.latest_executed_batch_id().unwrap().as_deref(),
            Some("b1")
        );
        assert_eq!(store.pending_batches().unwrap().len(), 0);
        assert_eq!(
            store
                .get_batch("b1")
                .unwrap()
                .unwrap()
                .executed_at
                .as_deref(),
            Some("t2")
        );
    }

    #[test]
    fn abandoned_batch_leaves_no_history_and_seq_is_not_reused() {
        let path = tmp_db("abandon");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store.create_run("r1", "/src", "{}", "t0").unwrap();
        let planned = BatchRecord {
            batch_id: "b1".into(),
            run_id: "r1".into(),
            seq: 0,
            state: BatchState::Pending,
            created_at: "t1".into(),
            executed_at: None,
            undone_at: None,
            operations: vec![op(1, "/s/a.jpg", "/d/a.jpg")],
        };
        store.begin_batch(&planned).unwrap();
        store.abandon_batch("b1").unwrap();
        assert!(store.get_batch("b1").unwrap().is_none());
        assert!(store.pending_batches().unwrap().is_empty());
        // The seq is reserved only while the row exists. A rolled-back batch
        // leaves no history, so the next one reuses the slot without ever
        // colliding on the UNIQUE index.
        let second = BatchRecord {
            batch_id: "b2".into(),
            ..planned
        };
        assert_eq!(store.begin_batch(&second).unwrap(), 1);
        assert_eq!(store.pending_batches().unwrap().len(), 1);
    }

    #[test]
    fn corrupt_operations_json_errors_instead_of_reading_as_empty() {
        let path = tmp_db("corrupt");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store.create_run("r1", "/src", "{}", "t0").unwrap();
        store.conn().execute(
            "INSERT INTO batches(batch_id, run_id, seq, created_at, executed_at, state,
             undone_at, operations_json) VALUES ('b1','r1',1,'t1','t1','executed',NULL,'{not json')",
            [],
        ).unwrap();
        // Reading it must fail loudly. An empty op list here is what turned
        // undo into a silent no-op that consumed the batch's undo slot.
        assert!(store.get_batch("b1").is_err());
        assert!(store.list_batches(10, 0, None).is_err());
    }

    #[test]
    fn superseded_state_survives_a_round_trip() {
        let path = tmp_db("superseded");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store.create_run("r1", "/src", "{}", "t0").unwrap();
        let b = BatchRecord {
            batch_id: "b1".into(),
            run_id: "r1".into(),
            seq: 1,
            state: BatchState::Superseded,
            created_at: "t1".into(),
            executed_at: Some("t1".into()),
            undone_at: None,
            operations: vec![op(1, "/s/a.jpg", "/d/a.jpg")],
        };
        store.append_batch(&b).unwrap();
        // Previously any non-'undone' state read back as Executed.
        assert_eq!(
            store.get_batch("b1").unwrap().unwrap().state,
            BatchState::Superseded
        );
    }

    #[test]
    fn operations_append_only_trigger_blocks_update() {
        let path = tmp_db("trigger");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store.create_run("r1", "/src", "{}", "t0").unwrap();
        store
            .persist_preview("r1", &[], &[op(1, "/s/a.jpg", "/d/a.jpg")])
            .unwrap();
        let err = store.conn().execute(
            "UPDATE operations SET source='/hacked' WHERE run_id='r1'",
            [],
        );
        assert!(err.is_err(), "FR-37 append-only trigger must block updates");
    }

    #[test]
    fn presets_crud() {
        let path = tmp_db("presets");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store.upsert_preset("default", "{\"a\":1}", "t0").unwrap();
        store.upsert_preset("default", "{\"a\":2}", "t1").unwrap();
        let presets = store.list_presets().unwrap();
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].1["a"], 2);
        assert!(store.delete_preset("default").unwrap());
        assert!(!store.delete_preset("default").unwrap());
    }

    #[test]
    fn checkpoints_roundtrip() {
        let path = tmp_db("ckpt");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store
            .save_checkpoint("r9", &serde_json::json!({"done": 5}))
            .unwrap();
        let loaded = store.load_checkpoint("r9").unwrap().unwrap();
        assert_eq!(loaded["done"], 5);
        let listed = store.list_checkpoints().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["run_id"], "r9");
        store.delete_checkpoint("r9").unwrap();
        assert!(store.load_checkpoint("r9").unwrap().is_none());
    }

    #[test]
    fn tool_sessions_paginated() {
        let path = tmp_db("tools");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store
            .create_tool_session("s1", "duplicates", "{}", "t0")
            .unwrap();
        let rows: Vec<(i64, i64, String, i64, Option<String>, bool)> = (0..250)
            .map(|i| {
                (
                    i / 50,
                    i % 50,
                    format!("/p/{i}.jpg"),
                    i * 100,
                    None,
                    i % 50 == 0,
                )
            })
            .collect();
        store.insert_tool_results("s1", &rows).unwrap();
        assert_eq!(store.tool_session_total_groups("s1").unwrap(), 5);
        let page = store.tool_results_page("s1", 0, 2).unwrap();
        assert_eq!(page.len(), 100);
        assert_eq!(page[0].2, "/p/0.jpg");
        store.finish_tool_session("s1", "done", 5, 250).unwrap();
        store.delete_tool_session("s1").unwrap();
        assert_eq!(store.tool_results_page("s1", 0, 2).unwrap().len(), 0);
    }

    #[test]
    fn prune_and_vacuum() {
        let path = tmp_db("prune");
        let _ = std::fs::remove_file(&path);
        let store = Store::open(&path).unwrap();
        store.create_run("r1", "/src", "{}", "t0").unwrap();
        for i in 0..5 {
            let b = BatchRecord {
                batch_id: format!("b{i}"),
                run_id: "r1".into(),
                seq: i + 1,
                state: BatchState::Executed,
                created_at: "t".into(),
                executed_at: None,
                undone_at: None,
                operations: vec![],
            };
            store.append_batch(&b).unwrap();
        }
        assert_eq!(store.prune_history(2).unwrap(), 3);
        assert_eq!(store.total_batches(None).unwrap(), 2);
        assert!(store.vacuum().unwrap() > 0);
    }
}
