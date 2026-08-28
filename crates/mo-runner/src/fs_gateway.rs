//! Real FilesystemGateway (BC-8 sole side-effect site) — std::fs backed.
//! Moves refuse to overwrite (NFR-3): DestinationOccupied when target exists.

use mo_domain::gateway::FilesystemGateway;
use mo_domain::model::OrganizerError;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::Path;

/// Linux `errno` for "devices are different", which `rename` cannot bridge.
const EXDEV: i32 = 18;

fn move_failed(source: &str, destination: &str, e: impl std::fmt::Display) -> OrganizerError {
    OrganizerError::ValidationFailed {
        message: format!("move failed {source} -> {destination}: {e}"),
        details: serde_json::Value::Null,
    }
}

/// Claim `dest` by creating an empty file with O_EXCL; false if it is taken.
///
/// `std::fs::rename` replaces an existing destination atomically, so an
/// `exists()` check beforehand only narrows the window — anything created in
/// the gap is still destroyed. Renaming onto a placeholder *we* exclusively
/// created cannot clobber anyone else's file.
fn reserve_placeholder(dest: &Path) -> Result<bool, OrganizerError> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
    {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(OrganizerError::ValidationFailed {
            message: format!("cannot reserve destination {}: {e}", dest.display()),
            details: serde_json::Value::Null,
        }),
    }
}

/// Cross-device move: copy, flush to stable storage, carry permissions and
/// timestamps, then unlink the source. Timestamps matter here — `mtime` is the
/// capture-date fallback throughout the organizer, so a copy that dropped them
/// would silently re-date files. Times go on the still-open handle BEFORE the
/// source's permissions are copied: a read-only mode (0444 — SD-card/CD-rip
/// media) made the write-mode reopen fail with EACCES and silently skip
/// `set_times`.
fn copy_then_remove(src: &Path, dest: &Path) -> std::io::Result<()> {
    let meta = std::fs::metadata(src)?;
    let mut infile = std::fs::File::open(src)?;
    let mut outfile = std::fs::File::create(dest)?;
    std::io::copy(&mut infile, &mut outfile)?;
    let mut times = std::fs::FileTimes::new();
    if let Ok(atime) = meta.accessed() {
        times = times.set_accessed(atime);
    }
    if let Ok(mtime) = meta.modified() {
        times = times.set_modified(mtime);
    }
    outfile.set_times(times)?;
    outfile.sync_all()?;
    drop(outfile);
    drop(infile);
    std::fs::set_permissions(dest, meta.permissions())?;
    std::fs::remove_file(src)
}

#[derive(Default)]
pub struct FsGateway;

impl FsGateway {
    pub fn new() -> Self {
        Self
    }
}

impl FilesystemGateway for FsGateway {
    fn mv(&self, source: &str, destination: &str) -> Result<(), OrganizerError> {
        let src = Path::new(source);
        let dest = Path::new(destination);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| OrganizerError::ValidationFailed {
                message: format!("cannot create destination dir: {e}"),
                details: serde_json::Value::Null,
            })?;
        }
        if !reserve_placeholder(dest)? {
            return Err(OrganizerError::DestinationOccupied {
                message: format!("destination exists: {destination}"),
            });
        }
        match std::fs::rename(src, dest) {
            Ok(()) => Ok(()),
            Err(e) => {
                let cross_device = e.raw_os_error() == Some(EXDEV);
                let outcome = if cross_device {
                    copy_then_remove(src, dest)
                } else {
                    Err(e)
                };
                if let Err(err) = outcome {
                    // Only ever removes our own empty placeholder.
                    let _ = std::fs::remove_file(dest);
                    return Err(move_failed(source, destination, err));
                }
                Ok(())
            }
        }
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn size(&self, path: &str) -> Option<u64> {
        std::fs::metadata(path).map(|m| m.len()).ok()
    }

    /// Size + 64KiB head hash — the FR-35 undo-safety fingerprint. Matches the
    /// Python gateway's quick_fingerprint semantics (partial content check).
    /// `None` when the file cannot be read: a hash of "nothing readable" would
    /// be recorded as truth and then never match again, refusing undo forever.
    fn quick_fingerprint(&self, path: &str) -> Option<String> {
        let size = std::fs::metadata(path).map(|m| m.len()).ok()?;
        let mut file = std::fs::File::open(path).ok()?;
        let mut hasher = DefaultHasher::new();
        size.hash(&mut hasher);
        let mut buf = vec![0u8; 64 * 1024];
        if let Ok(n) = file.read(&mut buf) {
            buf[..n].hash(&mut hasher);
        }
        Some(format!("{size:016x}-{:016x}", hasher.finish()))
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn cross_device_copy_keeps_mtime_of_readonly_sources() {
        // 0444 sources used to lose their mtime: permissions were copied
        // before the write-mode reopen, which then failed with EACCES and
        // silently skipped set_times — re-dating files for ByDate.
        let dir = std::env::temp_dir().join(format!("mo-fsgw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("ro.jpg");
        std::fs::write(&src, b"payload").unwrap();
        let src_mtime = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::open(&src)
            .unwrap()
            .set_modified(src_mtime)
            .unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o444)).unwrap();

        let dest = dir.join("out.jpg");
        copy_then_remove(&src, &dest)
            .expect("cross-device move must succeed for read-only sources");

        let dm = std::fs::metadata(&dest).unwrap();
        assert_eq!(
            dm.modified().unwrap(),
            src_mtime,
            "mtime must survive the copy"
        );
        assert_eq!(dm.permissions().mode() & 0o777, 0o444, "mode copied");
        assert!(!src.exists(), "source unlinked after copy");

        // Reset modes so the temp dir can be removed.
        let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o644));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
