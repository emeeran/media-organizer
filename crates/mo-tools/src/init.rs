//! czkawka_core host initialization — cache/config dirs must be set before
//! the first scan (the crate panics otherwise). Called once at app startup.
//!
//! czkawka's public API resolves dirs from ProjectDirs, overridden by the
//! `CZKAWKA_CACHE_PATH` / `CZKAWKA_CONFIG_PATH` env vars — we set both to our
//! app cache dir before the one-time init call.

use std::path::PathBuf;
use std::sync::Once;

static INIT: Once = Once::new();

/// Point czkawka's cache/config at our app dirs. Idempotent.
pub fn init_czkawka_paths(cache_dir: PathBuf, config_dir: PathBuf) {
    INIT.call_once(|| {
        let _ = std::fs::create_dir_all(&cache_dir);
        let _ = std::fs::create_dir_all(&config_dir);
        // Env overrides must be set before the resolve call.
        std::env::set_var("CZKAWKA_CACHE_PATH", &cache_dir);
        std::env::set_var("CZKAWKA_CONFIG_PATH", &config_dir);
        let result = czkawka_core::common::config_cache_path::set_config_cache_path(
            "media-organizer",
            "media-organizer",
        );
        for w in result.warnings {
            log::warn!("czkawka init: {w}");
        }
        log::info!(
            "czkawka cache/config initialized under {}",
            cache_dir.display()
        );
    });
}
