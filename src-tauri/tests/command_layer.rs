//! Command-layer tests — the layer where the quarantine deadlock, the empty
//! source_trees panic, and the allowlist bypass all lived (AUDIT.md). These
//! exercise validation logic without a Tauri app instance.

// The commands module lives in the app lib; pull the units under test.
use app_lib::commands_test::*;

#[test]
fn under_allowed_root_empty_means_allow_all() {
    // Documented dev default: empty allowlist permits everything (with a
    // startup warning). Enforced-when-set behavior is covered below.
    assert!(under_allowed_root(Path::new("/anywhere"), &[]));
}

#[test]
fn under_allowed_root_respects_boundary() {
    let roots = vec!["/data/photos".to_string()];
    assert!(under_allowed_root(Path::new("/data/photos/a.jpg"), &roots));
    assert!(under_allowed_root(Path::new("/data/photos"), &roots));
    assert!(!under_allowed_root(Path::new("/data/other"), &roots));
    assert!(!under_allowed_root(Path::new("/etc/passwd"), &roots));
}

#[test]
fn under_allowed_root_rejects_traversal() {
    let roots = vec!["/data/photos".to_string()];
    assert!(
        !under_allowed_root(Path::new("/data/photos/../../etc/passwd"), &roots),
        "lexical .. must not escape the root"
    );
}

#[test]
fn ensure_allowed_rejects_any_outside_path() {
    let roots = vec!["/data/photos".to_string()];
    assert!(ensure_allowed(&["/data/photos/a".into()], &roots).is_ok());
    let err = ensure_allowed(&["/data/photos/a".into(), "/etc/shadow".into()], &roots).unwrap_err();
    assert_eq!(err.code(), "path_not_allowed");
}

#[test]
fn validate_source_trees_rejects_empty() {
    // Regression: the empty list used to sail through validation (loop over
    // zero items) and panic at source_trees[0].
    let cfg = RunConfig {
        source_trees: vec![],
        ..RunConfig::default()
    };
    let err = validate_source_trees(&cfg, &[]).unwrap_err();
    assert_eq!(err.code(), "invalid_source_tree");
}

#[test]
fn validate_source_trees_rejects_relative_and_missing() {
    let cfg = RunConfig {
        source_trees: vec!["relative/path".into()],
        ..RunConfig::default()
    };
    assert_eq!(
        validate_source_trees(&cfg, &[]).unwrap_err().code(),
        "invalid_source_tree"
    );

    let cfg = RunConfig {
        source_trees: vec!["/definitely/not/here".into()],
        ..RunConfig::default()
    };
    assert_eq!(
        validate_source_trees(&cfg, &[]).unwrap_err().code(),
        "invalid_source_tree"
    );
}

#[test]
fn api_err_shape_keeps_code_contract() {
    let e = OrganizerError::PathNotAllowed {
        message: "nope".into(),
    };
    let v = api_err(&e);
    assert_eq!(v["code"], "path_not_allowed");
    assert!(v["message"].is_string());
}

#[test]
fn quarantine_never_reenters_store_lock() {
    // Structural regression guard for the deadlock: the quarantine command
    // body must not hold the store Mutex while calling with_store (std Mutex
    // is not reentrant). Source-level check, since driving the full Tauri
    // command in a test needs an app instance.
    let src = include_str!("../src/tool_sessions.rs");
    let start = src
        .find("pub fn tool_act_quarantine")
        .expect("command exists");
    let end = src
        .find("fn pipeline_like_execute")
        .expect("execute helper follows");
    let body = &src[start..end];
    assert!(
        !body.contains("store.lock()"),
        "tool_act_quarantine must not lock the store directly (deadlock regression)"
    );
}
