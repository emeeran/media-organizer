//! App settings — port of `backend/config.py` (SPEC §10), env-sourced with
//! the same names the Python app used.

use std::path::PathBuf;

#[derive(Clone, Debug)]
#[allow(dead_code)] // thumbnail_cache_dir lands in M5
pub struct AppSettings {
    /// SQLite history file (CQ3, FR-36). Defaults to app-data dir; env
    /// override MEDIA_ORG_DB / legacy ~/.media-organizer/history.db handled
    /// by the migration step at startup.
    pub history_db_path: PathBuf,
    /// Path allowlist (§12/ADR-15): when non-empty, every source_tree and
    /// computed destination must resolve under one of its roots.
    pub allowed_roots: Vec<String>,
    pub thumbnail_size: u32,
    pub thumbnail_cache_dir: PathBuf,
}

fn env_list(name: &str) -> Vec<String> {
    std::env::var(name)
        .ok()
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

impl AppSettings {
    pub fn load(app_data_dir: &std::path::Path) -> Self {
        let db_default = app_data_dir.join("organizer.db");
        let history_db_path = std::env::var("MEDIA_ORG_DB")
            .map(PathBuf::from)
            .unwrap_or(db_default);
        Self {
            history_db_path,
            allowed_roots: env_list("MEDIA_ORG_ALLOWED_ROOTS"),
            thumbnail_size: std::env::var("MEDIA_ORG_THUMB_SIZE")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(240),
            thumbnail_cache_dir: app_data_dir.join("thumbs"),
        }
    }
}

#[derive(serde::Serialize)]
pub struct AppSettingsView {
    pub allowed_roots: Vec<String>,
    pub thumbnail_size: u32,
    pub db_path: String,
    pub engine: &'static str,
}
