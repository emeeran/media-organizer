//! Organization destination computation — port of
//! `backend/domain/organization.py` (§8.3, FR-17..20).

use crate::gateway::Geocoder;
use crate::item::{date_parts, Item};
use crate::model::{DateGranularity, MediaKind, OrganizationMode};
use std::path::{Path, PathBuf};

/// True iff `child` resolves to `root` or a descendant of it (FR-5, §12).
/// Canonicalizes both sides first so `..` segments and symlinks cannot escape
/// the boundary; falls back to lexical comparison when canonicalization fails
/// (nonexistent path → caller decides, typically reject).
pub fn is_within(child: &Path, root: &Path) -> bool {
    let (c, r) = match (std::fs::canonicalize(child), std::fs::canonicalize(root)) {
        (Ok(c), Ok(r)) => (c, r),
        _ => return is_within_lexical(child, root),
    };
    c.starts_with(&r)
}

/// Lexical containment only — used when a path doesn't exist on disk yet.
fn is_within_lexical(child: &Path, root: &Path) -> bool {
    let c: Vec<_> = child.components().collect();
    let r: Vec<_> = root.components().collect();
    if c == r {
        return true;
    }
    // Reject any `..` in the child: a lexical prefix check can be escaped
    // otherwise (`/root/../etc` reads as inside `/root`).
    if c.iter()
        .any(|comp| comp.as_os_str().to_string_lossy() == "..")
    {
        return false;
    }
    c.len() > r.len() && c[..r.len()] == r[..]
}

fn is_safe_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ')
}

/// Make a place/name OS-safe for a single path segment (NFR-11).
pub fn sanitize_segment(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if is_safe_char(c) { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    // Collapse runs of whitespace; trim length to a safe bound.
    let mut collapsed = String::new();
    let mut in_ws = false;
    for c in cleaned.chars() {
        if c.is_whitespace() {
            if !in_ws {
                collapsed.push(' ');
                in_ws = true;
            }
        } else {
            collapsed.push(c);
            in_ws = false;
        }
    }
    let result = collapsed.trim();
    if result.is_empty() {
        "unknown".to_string()
    } else {
        result.chars().take(120).collect()
    }
}

/// Compute the retained-file destination directory (§8.3). InPlace keeps path.
pub fn organize_destination(
    item: &Item,
    root: &Path,
    mode: OrganizationMode,
    granularity: DateGranularity,
    geocoder: &dyn Geocoder,
    raw_formats: &[String],
) -> PathBuf {
    if mode == OrganizationMode::InPlace {
        return Path::new(&item.path)
            .parent()
            .unwrap_or(Path::new(""))
            .to_path_buf(); // FR-20
    }

    if mode == OrganizationMode::ByExtension {
        // item 9.3: Photos/ Videos/ RAW/ Other
        let ext = Path::new(&item.path)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let raw_exts: Vec<String> = raw_formats.iter().map(|e| e.to_lowercase()).collect();
        return match item.media_kind {
            MediaKind::Video => root.join("Videos"),
            MediaKind::Photo if raw_exts.contains(&ext) => root.join("RAW"),
            MediaKind::Photo => root.join("Photos"),
        };
    }

    if mode == OrganizationMode::ByDate {
        // FR-18, A7: local civil date as recorded.
        let parts =
            date_parts(item.capture_date.as_deref()).or_else(|| date_parts(item.mtime.as_deref()));
        let Some((year, month, day)) = parts else {
            return root.join("_unknown_date");
        };
        return match granularity {
            DateGranularity::Year => root.join(&year),
            DateGranularity::Day => root
                .join(&year)
                .join(format!("{year}-{month}"))
                .join(format!("{year}-{month}-{day}")),
            DateGranularity::MonthDefault => root.join(&year).join(format!("{year}-{month}")),
        };
    }

    // ByLocation (FR-19, A8)
    if let (Some(lat), Some(lon)) = (item.latitude, item.longitude) {
        if let Some(place) = geocoder.reverse(lat, lon) {
            return root.join(sanitize_segment(&place));
        }
    }
    root.join("_unknown_location")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NullGeocoder;
    impl Geocoder for NullGeocoder {
        fn reverse(&self, _lat: f64, _lon: f64) -> Option<String> {
            None
        }
        fn reverse_place(&self, _lat: f64, _lon: f64) -> Option<crate::model::Place> {
            None
        }
    }

    #[test]
    fn is_within_basic() {
        assert!(is_within(Path::new("/a/b/c"), Path::new("/a")));
        assert!(is_within(Path::new("/a"), Path::new("/a")));
        assert!(!is_within(Path::new("/ab"), Path::new("/a")));
        assert!(!is_within(Path::new("/x"), Path::new("/a")));
    }

    #[test]
    fn traversal_rejected() {
        // Canonicalization on missing paths falls back to lexical — which must
        // refuse `..` rather than prefix-match it away.
        assert!(!is_within(
            Path::new("/root/../etc/passwd"),
            Path::new("/root")
        ));
        assert!(!is_within(
            Path::new("/root/sub/../../etc"),
            Path::new("/root")
        ));
    }

    #[test]
    fn sanitize_replaces_unsafe_and_collapses() {
        assert_eq!(sanitize_segment("New York: City!"), "New York_ City_");
        assert_eq!(sanitize_segment("   "), "unknown");
        assert_eq!(sanitize_segment("Zürich"), "Z_rich");
    }

    #[test]
    fn by_date_month_default() {
        let item = Item {
            path: "/x/a.jpg".into(),
            media_kind: MediaKind::Photo,
            capture_date: Some("2026-08-16T10:00:00".into()),
            ..Item::default()
        };
        let dest = organize_destination(
            &item,
            Path::new("/dest"),
            OrganizationMode::ByDate,
            DateGranularity::MonthDefault,
            &NullGeocoder,
            &[],
        );
        assert_eq!(dest, Path::new("/dest/2026/2026-08"));
    }

    #[test]
    fn by_date_unknown_bucket() {
        let item = Item {
            path: "/x/a.jpg".into(),
            ..Item::default()
        };
        let dest = organize_destination(
            &item,
            Path::new("/dest"),
            OrganizationMode::ByDate,
            DateGranularity::MonthDefault,
            &NullGeocoder,
            &[],
        );
        assert_eq!(dest, Path::new("/dest/_unknown_date"));
    }

    #[test]
    fn by_extension_buckets() {
        let photo = Item {
            path: "/x/a.jpg".into(),
            media_kind: MediaKind::Photo,
            ..Item::default()
        };
        let video = Item {
            path: "/x/a.mp4".into(),
            media_kind: MediaKind::Video,
            ..Item::default()
        };
        let raw = Item {
            path: "/x/a.CR2".into(),
            media_kind: MediaKind::Photo,
            ..Item::default()
        };
        let raws = vec!["cr2".to_string()];
        assert_eq!(
            organize_destination(
                &photo,
                Path::new("/d"),
                OrganizationMode::ByExtension,
                DateGranularity::MonthDefault,
                &NullGeocoder,
                &raws
            ),
            Path::new("/d/Photos")
        );
        assert_eq!(
            organize_destination(
                &video,
                Path::new("/d"),
                OrganizationMode::ByExtension,
                DateGranularity::MonthDefault,
                &NullGeocoder,
                &raws
            ),
            Path::new("/d/Videos")
        );
        assert_eq!(
            organize_destination(
                &raw,
                Path::new("/d"),
                OrganizationMode::ByExtension,
                DateGranularity::MonthDefault,
                &NullGeocoder,
                &raws
            ),
            Path::new("/d/RAW")
        );
    }

    #[test]
    fn in_place_keeps_parent() {
        let item = Item {
            path: "/x/y/a.jpg".into(),
            ..Item::default()
        };
        assert_eq!(
            organize_destination(
                &item,
                Path::new("/d"),
                OrganizationMode::InPlace,
                DateGranularity::MonthDefault,
                &NullGeocoder,
                &[]
            ),
            Path::new("/x/y")
        );
    }
}
