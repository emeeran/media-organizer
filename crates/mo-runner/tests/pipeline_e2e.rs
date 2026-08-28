//! M3 end-to-end gate: organize run → preview → confirm → undo → history.
//! Exercises the exact code path the Tauri commands drive (scan → plan →
//! persist → confirm_execute → undo_batch), on a scratch tree.

use mo_domain::gateway::Clock;
use mo_domain::model::*;
use mo_runner::pipeline::{self, EventSink, PipelineDeps, RunStateLite, StoreHandle};
use mo_runner::RunSnapshot;
use mo_store::Store;
use std::path::PathBuf;
use std::sync::Mutex;

struct NullSink;
impl EventSink for NullSink {
    fn progress(&self, _event: ProgressEvent) {}
}

struct FixedClock;
impl Clock for FixedClock {
    fn now_utc_iso(&self) -> String {
        "2026-08-16T00:00:00Z".into()
    }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mo-e2e-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/sub")).unwrap();
    dir
}

fn make_jpeg(path: &std::path::Path, marker: &str) {
    // Minimal valid JPEG (SOI + APP0/JFIF + EOI) — enough for the extension
    // filter and metadata reader (no EXIF → dateless, fine for organize).
    let jpeg: Vec<u8> = vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xD9,
    ];
    let mut data = jpeg;
    data.extend_from_slice(marker.as_bytes());
    std::fs::write(path, data).unwrap();
}

#[test]
fn organize_run_preview_confirm_undo_roundtrip() {
    let dir = scratch("roundtrip");
    let src = dir.join("src");
    make_jpeg(&src.join("a.jpg"), "alpha");
    make_jpeg(&src.join("sub/b.jpg"), "beta");
    make_jpeg(&src.join("c.png"), "gamma");
    std::fs::write(src.join("ignore.txt"), "not media").unwrap();

    let db = dir.join("history.db");
    let store = std::sync::Arc::new(std::sync::Mutex::new(Store::open(&db).unwrap()));
    let gateway = mo_runner::FsGateway::new();
    let geocoder = mo_media::GeocodeAdapter::default();
    let metadata = mo_media::ExifMetadataReader;
    let clock = FixedClock;

    let config = RunConfig {
        source_trees: vec![src.to_string_lossy().to_string()],
        organization_mode: OrganizationMode::ByExtension,
        run_mode: RunMode::Organize,
        ..RunConfig::default()
    };
    let run_id = "e2e-run-1";
    let config_json = serde_json::to_string(&config).unwrap();
    store
        .lock()
        .unwrap()
        .create_run(run_id, &config.source_trees[0], &config_json, "t0")
        .unwrap();

    // Drive: scan → plan (organize-only) → preview.
    let snap = RunSnapshot::new(run_id, &config.source_trees[0]);
    *snap.state.lock().unwrap() = RunStateLite::Scanning;
    let deps = PipelineDeps {
        store: StoreHandle(store.clone()),
        gateway: &gateway,
        geocoder: &geocoder,
        metadata: &metadata,
        clock: &clock,
        allowed_roots: vec![],
    };
    let items = pipeline::scan(&snap, &config, &deps, &NullSink).unwrap();
    assert_eq!(items.len(), 3, "jpg+jpg+png admitted; .txt ignored");
    // .txt must not be in the inventory
    assert!(items.iter().all(|i| !i.path.ends_with("ignore.txt")));

    *snap.state.lock().unwrap() = RunStateLite::Planning;
    let (operations, summary, group_previews) =
        pipeline::plan(&snap, &config, items, vec![], &deps).unwrap();
    store
        .lock()
        .unwrap()
        .persist_preview(run_id, &group_previews, &operations)
        .unwrap();
    assert_eq!(group_previews.len(), 0);
    assert_eq!(summary.moves_planned, 3, "all three files move to Photos/");
    assert!(operations.iter().all(|op| op
        .destination
        .as_deref()
        .unwrap_or("")
        .contains("/Photos/")));

    let preview = RunPreview {
        run_id: run_id.into(),
        state: RunState::Previewed,
        source_tree: config.source_trees[0].clone(),
        source_trees: config.source_trees.clone(),
        inventory_count: 3,
        skipped: vec![],
        groups: group_previews,
        operations: operations.clone(),
        summary,
    };
    store.lock().unwrap().set_preview(run_id, &preview).unwrap();
    store
        .lock()
        .unwrap()
        .set_run_state(run_id, RunState::Previewed, None, None, None)
        .unwrap();
    *snap.preview.lock().unwrap() = Some(preview);
    *snap.state.lock().unwrap() = RunStateLite::Previewed;

    // Nothing moved yet (NFR-5): sources intact.
    assert!(src.join("a.jpg").exists());

    // Confirm: execute + history append.
    *snap.state.lock().unwrap() = RunStateLite::Executing;
    store
        .lock()
        .unwrap()
        .set_run_state(run_id, RunState::Executing, None, None, None)
        .unwrap();
    let loaded_ops = store.lock().unwrap().load_operations(run_id).unwrap();
    let batch =
        pipeline::confirm_execute(run_id, loaded_ops, &config, &deps, &NullSink, Some(&snap))
            .unwrap();
    assert_eq!(batch.operations.len(), 3);
    assert!(batch
        .operations
        .iter()
        .all(|o| o.dest_size_at_exec.is_some()));
    // Files moved to Photos/
    assert!(!src.join("a.jpg").exists());
    assert!(src.join("Photos/a.jpg").exists());
    assert!(src.join("Photos/b.jpg").exists());
    assert!(src.join("Photos/c.png").exists());
    store
        .lock()
        .unwrap()
        .set_run_state(run_id, RunState::Executed, None, None, Some("t1"))
        .unwrap();

    // Undo: restores every source path (FR-33).
    let undone =
        mo_domain::undo::undo_batch("", &*store.lock().unwrap(), &gateway, &clock, false).unwrap();
    assert_eq!(undone.state, BatchState::Undone);
    assert_eq!(undone.batch_id, batch.batch_id);
    assert!(src.join("a.jpg").exists(), "undo restores a.jpg");
    assert!(src.join("sub/b.jpg").exists(), "undo restores sub/b.jpg");
    assert!(
        !src.join("Photos/a.jpg").exists(),
        "undo vacates destination"
    );

    // History intact after undo (FR-37): batch retained, marked undone.
    let still_there = store
        .lock()
        .unwrap()
        .get_batch(&batch.batch_id)
        .unwrap()
        .unwrap();
    assert_eq!(still_there.state, BatchState::Undone);
    assert_eq!(store.lock().unwrap().total_batches(None).unwrap(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dupes_found_folder_excluded_from_scan_fr4() {
    let dir = scratch("fr4");
    let src = dir.join("src");
    std::fs::create_dir_all(src.join("dupes-found")).unwrap();
    make_jpeg(&src.join("keep.jpg"), "k");
    make_jpeg(&src.join("dupes-found/old dupe-1.jpg"), "d");

    let db = dir.join("history.db");
    let store = std::sync::Arc::new(std::sync::Mutex::new(Store::open(&db).unwrap()));
    let gateway = mo_runner::FsGateway::new();
    let deps = PipelineDeps {
        store: StoreHandle(store.clone()),
        gateway: &gateway,
        geocoder: &mo_media::GeocodeAdapter::default(),
        metadata: &mo_media::ExifMetadataReader,
        clock: &FixedClock,
        allowed_roots: vec![],
    };
    let config = RunConfig {
        source_trees: vec![src.to_string_lossy().to_string()],
        ..RunConfig::default()
    };
    let snap = RunSnapshot::new("r", &config.source_trees[0]);
    let items = pipeline::scan(&snap, &config, &deps, &NullSink).unwrap();
    assert_eq!(items.len(), 1, "dupes-found/ excluded (FR-4/A14)");
    assert_eq!(
        items[0].path,
        src.join("keep.jpg").to_string_lossy().to_string()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Silence unused import warning for Mutex (used by RunSnapshot internally).
#[allow(dead_code)]
fn _t(_m: &Mutex<()>) {}
