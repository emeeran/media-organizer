//! Real FilesystemGateway (BC-8 sole side-effect site) — std::fs backed.
//! Moves refuse to overwrite (NFR-3): DestinationOccupied when target exists.

use mo_domain::gateway::FilesystemGateway;
use mo_domain::model::OrganizerError;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::Path;

#[derive(Default)]
pub struct FsGateway;

impl FsGateway {
    pub fn new() -> Self {
        Self
    }
}

impl FilesystemGateway for FsGateway {
    fn mv(&self, source: &str, destination: &str) -> Result<(), OrganizerError> {
        if Path::new(destination).exists() {
            return Err(OrganizerError::DestinationOccupied {
                message: format!("destination exists: {destination}"),
            });
        }
        if let Some(parent) = Path::new(destination).parent() {
            std::fs::create_dir_all(parent).map_err(|e| OrganizerError::ValidationFailed {
                message: format!("cannot create destination dir: {e}"),
                details: serde_json::Value::Null,
            })?;
        }
        std::fs::rename(source, destination).map_err(|e| OrganizerError::ValidationFailed {
            message: format!("move failed {source} -> {destination}: {e}"),
            details: serde_json::Value::Null,
        })
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn size(&self, path: &str) -> u64 {
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    }

    /// Size + 64KiB head hash — the FR-35 undo-safety fingerprint. Matches the
    /// Python gateway's quick_fingerprint semantics (partial content check).
    fn quick_fingerprint(&self, path: &str) -> String {
        let mut hasher = DefaultHasher::new();
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        size.hash(&mut hasher);
        if let Ok(mut f) = std::fs::File::open(path) {
            let mut buf = vec![0u8; 64 * 1024];
            if let Ok(n) = f.read(&mut buf) {
                buf[..n].hash(&mut hasher);
            }
        }
        format!("{size:016x}-{:016x}", hasher.finish())
    }

    fn list_dir(&self, path: &str) -> Vec<String> {
        std::fs::read_dir(path)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn walk(&self, root: &str) -> Vec<(String, Vec<String>)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_string()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut names = Vec::new();
            for entry in rd.filter_map(|e| e.ok()) {
                let name = entry.file_name().to_string_lossy().to_string();
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    stack.push(entry.path().to_string_lossy().to_string());
                } else {
                    names.push(name);
                }
            }
            out.push((dir, names));
        }
        out
    }
}
