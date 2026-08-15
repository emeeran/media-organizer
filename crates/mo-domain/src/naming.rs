//! Filename split/collision helpers shared by disposition and batch
//! (`_split_name` / `_norm_key` / `_resolve_collision` in Python).

use crate::gateway::FilesystemGateway;
use std::collections::HashSet;
use std::path::Path;

/// Return (stem, ext_raw) where ext preserves original case (§8.4.3).
pub fn split_name(filename: &str) -> (&str, &str) {
    match filename.rfind('.') {
        Some(idx) => (&filename[..idx], &filename[idx + 1..]),
        None => (filename, ""),
    }
}

/// Case-folded comparison key for destination uniqueness.
///
/// SMB/CIFS destinations are case-insensitive: names differing only by case
/// look distinct to a case-sensitive check but collide on disk. Folding the
/// case for *collision bookkeeping only* (final names keep their original
/// case) is safe on case-sensitive filesystems too — worst case an extra
/// " (<c>)" suffix is appended.
pub fn norm_key(path: &str) -> String {
    path.to_lowercase()
}

/// Return a unique filename, appending ` (<c>)` before the extension (FR-26).
///
/// `c` starts at 2 and increments until the name is unique both across the Run
/// (`used`, compared case-insensitively for SMB destinations) and against the
/// live filesystem.
pub fn resolve_collision(
    base_stem: &str,
    ext_raw: &str,
    directory: &Path,
    used: &mut HashSet<String>,
    gateway: &dyn FilesystemGateway,
) -> String {
    let ext = if ext_raw.is_empty() {
        String::new()
    } else {
        format!(".{ext_raw}")
    };
    let mut candidate = format!("{base_stem}{ext}");
    let mut c = 2u64;
    let mut full = directory.join(&candidate).to_string_lossy().to_string();
    while used.contains(&norm_key(&full)) || gateway.exists(&full) {
        candidate = format!("{base_stem} ({c}){ext}");
        full = directory.join(&candidate).to_string_lossy().to_string();
        c += 1;
    }
    used.insert(norm_key(&full));
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OrganizerError;

    struct MemGateway {
        existing: HashSet<String>,
    }
    impl FilesystemGateway for MemGateway {
        fn mv(&self, _s: &str, _d: &str) -> Result<(), OrganizerError> {
            Ok(())
        }
        fn exists(&self, path: &str) -> bool {
            self.existing.contains(path)
        }
        fn size(&self, _p: &str) -> u64 {
            0
        }
        fn quick_fingerprint(&self, _p: &str) -> String {
            String::new()
        }
        fn list_dir(&self, _p: &str) -> Vec<String> {
            vec![]
        }
        fn walk(&self, _r: &str) -> Vec<(String, Vec<String>)> {
            vec![]
        }
    }

    #[test]
    fn split() {
        assert_eq!(split_name("photo.JPG"), ("photo", "JPG"));
        assert_eq!(split_name("archive.tar.gz"), ("archive.tar", "gz"));
        assert_eq!(split_name("noext"), ("noext", ""));
        assert_eq!(split_name(".hidden"), ("", "hidden"));
    }

    #[test]
    fn collision_appends_counter_before_ext() {
        let gw = MemGateway {
            existing: HashSet::new(),
        };
        let mut used = HashSet::new();
        let name = resolve_collision("a", "jpg", Path::new("/q"), &mut used, &gw);
        assert_eq!(name, "a.jpg");
        let name2 = resolve_collision("a", "jpg", Path::new("/q"), &mut used, &gw);
        assert_eq!(name2, "a (2).jpg");
        let name3 = resolve_collision("a", "jpg", Path::new("/q"), &mut used, &gw);
        assert_eq!(name3, "a (3).jpg");
    }

    #[test]
    fn collision_respects_on_disk_existing() {
        let gw = MemGateway {
            existing: HashSet::from(["/q/a.jpg".into()]),
        };
        let mut used = HashSet::new();
        let name = resolve_collision("a", "jpg", Path::new("/q"), &mut used, &gw);
        assert_eq!(name, "a (2).jpg");
    }

    #[test]
    fn collision_case_folded() {
        let gw = MemGateway {
            existing: HashSet::new(),
        };
        let mut used = HashSet::new();
        let name = resolve_collision("A", "jpg", Path::new("/q"), &mut used, &gw);
        assert_eq!(name, "A.jpg");
        // "a.jpg" case-folds onto "/q/A.jpg" → counter fires
        let name2 = resolve_collision("a", "jpg", Path::new("/q"), &mut used, &gw);
        assert_eq!(name2, "a (2).jpg");
    }
}
