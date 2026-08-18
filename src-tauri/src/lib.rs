//! Media Organizer desktop app — native Rust backend (no sidecar).
//! All logic runs in-process via #[tauri::command] + events (ADR-11).
mod commands;
mod progress_bridge;

/// Validation units re-exported for the command-layer integration tests.
pub mod commands_test {
    pub use crate::commands::{api_err, ensure_allowed, under_allowed_root, validate_source_trees};
    pub use mo_domain::model::{OrganizerError, RunConfig};
    pub use std::path::Path;
}
mod settings;
mod thumbnail;
mod tool_sessions;
mod utilities;
mod renamer;
mod mp3;

use std::sync::Arc;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn state_settings_warning(s: &settings::AppSettings) -> bool {
    s.allowed_roots.is_empty()
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            let app_data = app.path().app_data_dir()?;
            let settings = settings::AppSettings::load(&app_data);
            // First-run migration of the legacy Python-era DB (FR-53).
            mo_store::migrate::migrate_legacy(&settings.history_db_path);
            let store = mo_store::Store::open(&settings.history_db_path).map_err(|e| {
                Box::<dyn std::error::Error>::from(format!("store open failed: {e}"))
            })?;
            if state_settings_warning(&settings) {
                log::warn!(
                    "MEDIA_ORG_ALLOWED_ROOTS is empty — all filesystem paths are permitted (dev default)"
                );
            }
            let app_cache = app.path().app_cache_dir()?;
            mo_tools::init_czkawka_paths(app_cache.clone(), app_cache);
            let thumbs = thumbnail::ThumbnailService::new(
                settings.thumbnail_cache_dir.clone(),
                settings.thumbnail_size,
            );
            let inner = Arc::new(commands::AppStateInner {
                settings,
                thumbnails: thumbs,
                store: std::sync::Mutex::new(store),
                gateway: mo_runner::FsGateway::new(),
                geocoder: mo_media::GeocodeAdapter::default(),
                metadata: mo_media::ExifMetadataReader,
                clock: commands::ClockImpl,
                runs: mo_runner::RunManager::new(),
                tools: tool_sessions::ToolRegistry::new(),
                ops: progress_bridge::OpRegistry::new(),
            });
            app.manage(inner);
            // Wire the runner's spawn hook to the Tauri async runtime (M3).
            mo_runner::manager::set_spawn_hook(|fut| {
                tauri::async_runtime::spawn(fut);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_health,
            commands::get_settings,
            commands::create_run,
            commands::get_run,
            commands::cancel_run,
            commands::confirm_run,
            commands::override_keepers,
            commands::discard_run,
            commands::list_resumable,
            commands::discard_checkpoint,
            commands::run_report,
            commands::resume_run,
            commands::undo_last,
            commands::undo_batch,
            commands::list_history,
            commands::get_history_entry,
            commands::list_presets,
            commands::save_preset,
            commands::delete_preset,
            commands::run_maintenance,
            commands::get_thumbnail,
            commands::health_check,
            commands::empty_dirs_preview,
            tool_sessions::tool_scan,
            tool_sessions::tool_stop,
            tool_sessions::tool_pause,
            tool_sessions::tool_results,
            tool_sessions::tool_selection_apply,
            tool_sessions::tool_toggle_select,
            tool_sessions::tool_act_quarantine,
            tool_sessions::tool_discard,
            utilities::convert_preview,
            utilities::convert_run,
            utilities::convert_generic_preview,
            utilities::convert_generic_run,
            utilities::sanitize_preview,
            utilities::sanitize_run,
            utilities::empty_dirs_run,
            utilities::exif_remove,
            utilities::get_schedule,
            utilities::put_schedule,
            utilities::op_cancel,
            utilities::op_pause,
            renamer::rename_preview,
            renamer::rename_run,
            mp3::mp3_list,
            mp3::mp3_set_tags,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app_handle, _event| {});
}
