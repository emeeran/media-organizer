//! Pure domain logic ported from `backend/domain/` — no I/O, no czkawka, no Tauri.
//!
//! NFR-13 (domain purity): this crate may only depend on serde/serde_json,
//! thiserror, chrono and uuid. Filesystem access goes through the `gateway`
//! traits, implemented by the app crate.
pub mod batch;
pub mod disposition;
pub mod gateway;
pub mod item;
pub mod model;
pub mod naming;
pub mod organize;
pub mod selection;
pub mod test_support;
pub mod undo;
pub mod utilities;

pub use item::{parse_dt, DuplicateGroup, Item};
pub use model::*;

#[cfg(test)]
mod purity_tests {
    /// NFR-13 static isolation gate (port of
    /// `backend/tests/unit/test_nfr13_domain_purity.py`): mo-domain must not
    /// depend on I/O, framework or czkawka crates. We assert on the crate
    /// graph visible to this crate via the manifest contents at build time.
    #[test]
    fn domain_depends_only_on_pure_crates() {
        // The allowed dependency set (see Cargo.toml). If someone adds an
        // impure dependency, this file's allowlist must be updated consciously
        // — mirroring the Python test's import-blocklist approach.
        let manifest = include_str!("../Cargo.toml");
        let mut deps: Vec<&str> = Vec::new();
        let mut in_deps = false;
        for line in manifest.lines() {
            let t = line.trim();
            if t.starts_with("[") {
                in_deps = t == "[dependencies]";
                continue;
            }
            if in_deps && (t.starts_with('#') || t.is_empty()) {
                continue;
            }
            if in_deps {
                if let Some(name) = t.split('=').next() {
                    let name = name.trim().split(' ').next().unwrap_or("");
                    if !name.is_empty() {
                        deps.push(name);
                    }
                }
            }
        }
        let allowed = ["serde", "serde_json", "thiserror", "chrono", "uuid"];
        for dep in deps {
            assert!(
                allowed.contains(&dep),
                "NFR-13 violation: mo-domain depends on '{dep}' (allowed: {allowed:?})"
            );
        }
    }
}
