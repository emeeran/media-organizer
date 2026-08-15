//! Internal planning view types (`_Item` / `DuplicateGroup` in the Python code)
//! plus datetime helpers with identical semantics.

use crate::model::{ContentFingerprint, MediaKind};
use chrono::{DateTime, NaiveDateTime, Utc};

/// Internal planning view of one admitted media item.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub path: String,
    pub media_kind: MediaKind,
    pub size_bytes: u64,
    pub capture_date: Option<String>,
    pub mtime: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub signature: String,
    pub fingerprint: ContentFingerprint,
}

/// A detected duplicate group; members sorted by path ascending (FR-11/16).
#[derive(Clone, Debug)]
pub struct DuplicateGroup {
    pub group_id: String,
    pub signature: String,
    pub media_kind: MediaKind,
    pub members: Vec<Item>,
}

/// Parse an ISO-8601 (naive or aware) string; None if unparseable.
pub fn parse_dt(value: Option<&str>) -> Option<DateTime<Utc>> {
    let value = value?;
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    // Aware (RFC3339 / from_rfc3339) first, then naive (treated as UTC).
    DateTime::parse_from_rfc3339(value)
        .map(|dt| dt.with_timezone(&Utc))
        .or_else(|_| {
            NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f")
                .map(|n| n.and_utc())
                .or_else(|_| {
                    NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f")
                        .map(|n| n.and_utc())
                })
        })
        .ok()
}

/// Local-civil date parts from the earliest parseable of capture/mtime.
/// Returns (year, month, day) as formatted strings (§8.3, A7: local date as recorded).
pub fn date_parts(date_str: Option<&str>) -> Option<(String, String, String)> {
    let dt = parse_dt(date_str)?;
    use chrono::Datelike;
    Some((
        format!("{:04}", dt.year()),
        format!("{:02}", dt.month()),
        format!("{:02}", dt.day()),
    ))
}

/// English month abbreviation for a 1-12 month number ("%b" in Python).
pub fn month_abbrev(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_naive_and_aware() {
        assert!(parse_dt(Some("2026-08-16T10:00:00")).is_some());
        assert!(parse_dt(Some("2026-08-16T10:00:00Z")).is_some());
        assert!(parse_dt(Some("2026-08-16T10:00:00+02:00")).is_some());
        assert_eq!(parse_dt(Some("")), None);
        assert_eq!(parse_dt(None), None);
        assert_eq!(parse_dt(Some("garbage")), None);
    }

    #[test]
    fn aware_offsets_keep_utc_instant() {
        let a = parse_dt(Some("2026-08-16T10:00:00Z")).unwrap();
        let b = parse_dt(Some("2026-08-16T12:00:00+02:00")).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn date_parts_formats() {
        let (y, m, d) = date_parts(Some("2026-08-16T10:00:00")).unwrap();
        assert_eq!((y.as_str(), m.as_str(), d.as_str()), ("2026", "08", "16"));
    }
}
