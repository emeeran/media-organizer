//! Keeper election — port of `backend/domain/selection.py` (FR-12..16, §8.2).

use crate::item::{parse_dt, DuplicateGroup, Item};
use crate::model::RetentionStrategy;
use chrono::{DateTime, Utc};

/// Comparable scalar for a datetime (smaller = earlier); None → +inf.
fn dt_ordinal(dt: Option<DateTime<Utc>>) -> f64 {
    dt.map(|d| d.timestamp() as f64).unwrap_or(f64::INFINITY)
}

fn effective_date(m: &Item) -> Option<DateTime<Utc>> {
    parse_dt(m.capture_date.as_deref()).or_else(|| parse_dt(m.mtime.as_deref()))
}

/// Return exactly one Keeper per group (FR-12) using the strategy (§8.2).
///
/// `Original`  → earliest capture date (mtime fallback), then min path.
/// `MostRecent`→ latest capture date (mtime fallback), then min path.
/// `Largest`   → greatest size; tie → earliest capture (mtime fallback), then min path.
///
/// If `forced_keeper_path` is given and matches a group member, that member is
/// returned directly — the user's manual keeper override (UI #8).
pub fn elect_keeper(
    group: &DuplicateGroup,
    strategy: RetentionStrategy,
    forced_keeper_path: Option<&str>,
) -> Item {
    if let Some(forced) = forced_keeper_path {
        for m in &group.members {
            if m.path == forced {
                return m.clone();
            }
        }
    }
    let mut members: Vec<&Item> = group.members.iter().collect();
    members.sort_by(|a, b| a.path.cmp(&b.path));

    match strategy {
        RetentionStrategy::Largest => {
            let best = members.into_iter().min_by(|a, b| {
                b.size_bytes
                    .cmp(&a.size_bytes)
                    .then_with(|| {
                        dt_ordinal(effective_date(a))
                            .partial_cmp(&dt_ordinal(effective_date(b)))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| a.path.cmp(&b.path))
            });
            best.expect("group has at least one member").clone()
        }
        RetentionStrategy::MostRecent => {
            let best = members.into_iter().min_by(|a, b| {
                effective_date(a)
                    .is_none()
                    .cmp(&effective_date(b).is_none())
                    .then_with(|| {
                        dt_ordinal(effective_date(b))
                            .partial_cmp(&dt_ordinal(effective_date(a)))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| a.path.cmp(&b.path))
            });
            best.expect("group has at least one member").clone()
        }
        RetentionStrategy::Original => {
            let best = members.into_iter().min_by(|a, b| {
                effective_date(a)
                    .is_none()
                    .cmp(&effective_date(b).is_none())
                    .then_with(|| {
                        dt_ordinal(effective_date(a))
                            .partial_cmp(&dt_ordinal(effective_date(b)))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| a.path.cmp(&b.path))
            });
            best.expect("group has at least one member").clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MediaKind;

    fn item(path: &str, size: u64, capture: Option<&str>) -> Item {
        Item {
            path: path.into(),
            media_kind: MediaKind::Photo,
            size_bytes: size,
            capture_date: capture.map(String::from),
            ..Item::default()
        }
    }

    fn group(members: Vec<Item>) -> DuplicateGroup {
        DuplicateGroup {
            group_id: "g1".into(),
            signature: "sig".into(),
            media_kind: MediaKind::Photo,
            members,
        }
    }

    #[test]
    fn original_picks_earliest_capture() {
        let g = group(vec![
            item("/a/b.jpg", 10, Some("2026-06-01T00:00:00")),
            item("/a/a.jpg", 10, Some("2026-01-01T00:00:00")),
        ]);
        assert_eq!(
            elect_keeper(&g, RetentionStrategy::Original, None).path,
            "/a/a.jpg"
        );
    }

    #[test]
    fn most_recent_picks_latest() {
        let g = group(vec![
            item("/a/a.jpg", 10, Some("2026-01-01T00:00:00")),
            item("/a/b.jpg", 10, Some("2026-06-01T00:00:00")),
        ]);
        assert_eq!(
            elect_keeper(&g, RetentionStrategy::MostRecent, None).path,
            "/a/b.jpg"
        );
    }

    #[test]
    fn largest_picks_biggest_then_earliest() {
        let g = group(vec![
            item("/a/a.jpg", 100, Some("2026-06-01T00:00:00")),
            item("/a/b.jpg", 100, Some("2026-01-01T00:00:00")),
            item("/a/c.jpg", 50, Some("2020-01-01T00:00:00")),
        ]);
        assert_eq!(
            elect_keeper(&g, RetentionStrategy::Largest, None).path,
            "/a/b.jpg"
        );
    }

    #[test]
    fn no_date_falls_last_then_min_path() {
        let g = group(vec![
            item("/a/b.jpg", 10, None),
            item("/a/a.jpg", 10, Some("2020-01-01T00:00:00")),
        ]);
        assert_eq!(
            elect_keeper(&g, RetentionStrategy::Original, None).path,
            "/a/a.jpg"
        );
        // both dateless → min path
        let g2 = group(vec![item("/a/b.jpg", 10, None), item("/a/a.jpg", 10, None)]);
        assert_eq!(
            elect_keeper(&g2, RetentionStrategy::Original, None).path,
            "/a/a.jpg"
        );
    }

    #[test]
    fn forced_keeper_overrides_strategy() {
        let g = group(vec![
            item("/a/big.jpg", 9999, None),
            item("/a/small.jpg", 1, None),
        ]);
        let forced = elect_keeper(&g, RetentionStrategy::Largest, Some("/a/small.jpg"));
        assert_eq!(forced.path, "/a/small.jpg");
    }

    #[test]
    fn forced_keeper_unknown_member_falls_back() {
        let g = group(vec![item("/a/x.jpg", 1, None)]);
        assert_eq!(
            elect_keeper(&g, RetentionStrategy::Largest, Some("/not/a/member.jpg")).path,
            "/a/x.jpg"
        );
    }
}
