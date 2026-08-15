// Media Organizer desktop app — native Rust backend (no sidecar).
// All logic runs in-process via #[tauri::command] + events (ADR-11).
use serde::Serialize;

#[derive(Serialize)]
pub struct HealthInfo {
    status: &'static str,
    version: &'static str,
    engine: &'static str,
}

/// Replaces `GET /health` — frontend liveness/version probe.
#[tauri::command]
fn app_health() -> HealthInfo {
    HealthInfo {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
        engine: "rust-native",
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![app_health])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app_handle, _event| {});
}
