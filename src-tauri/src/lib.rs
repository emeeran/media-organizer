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
mod mp3;
mod renamer;
mod settings;
mod thumbnail;
mod tool_sessions;
mod utilities;

use std::sync::Arc;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn state_settings_warning(s: &settings::AppSettings) -> bool {
    s.allowed_roots.is_empty()
}

pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            // Registered in release too: the allowlist diagnostics below are the
            // operator's only signal that the app is misconfigured, and a
            // debug-only logger meant those warnings never reached a shipped
            // build.
            app.handle().plugin(
                tauri_plugin_log::Builder::default()
                    .level(if cfg!(debug_assertions) {
                        log::LevelFilter::Info
                    } else {
                        log::LevelFilter::Warn
                    })
                    .build(),
            )?;
            let app_data = app.path().app_data_dir()?;
            let settings = settings::AppSettings::load(&app_data);
            // First-run migration of the legacy Python-era DB (FR-53).
            mo_store::migrate::migrate_legacy(&settings.history_db_path);
            let store = mo_store::Store::open(&settings.history_db_path).map_err(|e| {
                Box::<dyn std::error::Error>::from(format!("store open failed: {e}"))
            })?;
            // A `pending` row means a previous execute never reached its
            // finalize: the app crashed (or was killed) mid-batch, and files may
            // have moved with no undo entry. The row is kept — it is the only
            // evidence of what was in flight — but only if someone can see it.
            match store.pending_batches() {
                Ok(pending) if !pending.is_empty() => {
                    let ids: Vec<&str> =
                        pending.iter().map(|b| b.batch_id.as_str()).collect();
                    log::warn!(
                        "{} batch(es) from an interrupted execute never completed: {}. \
                         Files may have been moved without an undo record.",
                        pending.len(),
                        ids.join(", ")
                    );
                }
                Ok(_) => {}
                Err(e) => log::warn!("cannot check for interrupted batches: {e}"),
            }
            if state_settings_warning(&settings) {
                if cfg!(debug_assertions) {
                    log::warn!(
                        "MEDIA_ORG_ALLOWED_ROOTS is empty — all filesystem paths are permitted (dev default)"
                    );
                } else {
                    // Release fails secure: `under_allowed_root` denies every
                    // path when no roots are configured, so say so loudly rather
                    // than let the user debug silent PathNotAllowed errors.
                    log::error!(
                        "MEDIA_ORG_ALLOWED_ROOTS is not set — this build refuses ALL paths. \
                         Set it to the comma-separated folders the organizer may touch."
                    );
                }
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
                store: std::sync::Arc::new(std::sync::Mutex::new(store)),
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
        .run(|app_handle, event| {
            // Quitting mid-scan used to OS-kill the process, orphaning worker
            // threads that held store guards and czkawka tickets. Signal every
            // live op/session to stop and give it a bounded window to unwind
            // (checkpoints flush on the way out) before the process exits.
            if !matches!(event, tauri::RunEvent::ExitRequested { .. }) {
                return;
            }
            let Some(state) = app_handle.try_state::<Arc<commands::AppStateInner>>() else {
                return;
            };
            let signalled =
                state.ops.cancel_all() + state.tools.cancel_all() + state.runs.cancel_all();
            if signalled == 0 {
                return;
            }
            log::warn!("shutdown: asking {signalled} operation(s) to stop");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while std::time::Instant::now() < deadline
                && (state.ops.live_count()
                    + state.tools.live_count()
                    + state.runs.live_count())
                    > 0
            {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        });
}
