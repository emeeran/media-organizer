//! EXIF metadata reader — port of `backend/adapters/metadata.py` (FR-7).
//!
//! Reads DateTimeOriginal + GPS from JPEG/TIFF (and HEIF when built with the
//! `heif` feature) via kamadak-exif. All fields nullable — absence is normal.

use chrono::NaiveDateTime;
use mo_domain::model::{GeoLocation, MediaKind, MediaMetadata};

pub struct ExifMetadataReader;

impl Default for ExifMetadataReader {
    fn default() -> Self {
        Self
    }
}

impl mo_domain::gateway::MetadataReader for ExifMetadataReader {
    fn read(&self, path: &str, _media_kind: MediaKind) -> MediaMetadata {
        // One stat feeds both size and mtime — this runs per scanned item.
        let stat = std::fs::metadata(path).ok();
        let mut meta = MediaMetadata {
            size_bytes: stat.as_ref().map(|m| m.len()).unwrap_or(0),
            mtime: stat
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| {
                    chrono::DateTime::from_timestamp(d.as_secs() as i64, 0)
                        .map(|dt| dt.to_rfc3339())
                        .unwrap_or_default()
                }),
            ..MediaMetadata::default()
        };
        if let Ok(file) = std::fs::File::open(path) {
            let mut buf = std::io::BufReader::new(&file);
            let reader = exif::Reader::new();
            if let Ok(exif) = reader.read_from_container(&mut buf) {
                meta.capture_date = exif
                    .get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
                    .and_then(|f| normalize_exif_datetime(&f.display_value().to_string()));
                meta.geo = parse_gps(&exif);
            }
        }
        meta
    }
}

fn parse_gps(exif: &exif::Exif) -> GeoLocation {
    GeoLocation {
        latitude: get_gps_coord(exif, exif::Tag::GPSLatitude, exif::Tag::GPSLatitudeRef),
        longitude: get_gps_coord(exif, exif::Tag::GPSLongitude, exif::Tag::GPSLongitudeRef),
    }
}

/// DMS → decimal degrees, sign-corrected by the hemisphere reference (FR-7).
///
/// The coordinate tags carry magnitude only; `GPSLatitudeRef`/`GPSLongitudeRef`
/// carry the sign. Without them every southern/western photo lands in the
/// northern/eastern hemisphere, which mis-names files via the `{location}`
/// token and the ByLocation organizer. A missing or unrecognised ref keeps the
/// magnitude positive, matching the pre-fix behaviour for southern-hemisphere-
/// free data.
fn get_gps_coord(exif: &exif::Exif, coord_tag: exif::Tag, ref_tag: exif::Tag) -> Option<f64> {
    let field = exif.get_field(coord_tag, exif::In::PRIMARY)?;
    let rationals = match &field.value {
        exif::Value::Rational(v) => v,
        _ => return None,
    };
    if rationals.len() != 3 {
        return None;
    }
    let deg = rationals[0].to_f64();
    let min = rationals[1].to_f64();
    let sec = rationals[2].to_f64();
    Some(dms_to_degrees(
        deg,
        min,
        sec,
        hemisphere_is_south_or_west(exif, ref_tag),
    ))
}

/// DMS magnitude → signed decimal degrees. `south_or_west` carries the sign that
/// the coordinate tags omit.
fn dms_to_degrees(deg: f64, min: f64, sec: f64, south_or_west: bool) -> f64 {
    let magnitude = deg + min / 60.0 + sec / 3600.0;
    if south_or_west {
        -magnitude
    } else {
        magnitude
    }
}

fn hemisphere_is_south_or_west(exif: &exif::Exif, ref_tag: exif::Tag) -> bool {
    exif.get_field(ref_tag, exif::In::PRIMARY)
        .and_then(|f| match &f.value {
            exif::Value::Ascii(v) => v
                .first()
                .map(|b| String::from_utf8_lossy(b).trim().to_ascii_uppercase()),
            _ => None,
        })
        .is_some_and(|r| r.starts_with('S') || r.starts_with('W'))
}

/// EXIF stamps are `YYYY:MM:DD HH:MM:SS` (local civil, no zone). `parse_dt` in
/// mo-domain only accepts ISO separators, so the raw colon form parses as
/// nothing and every capture-date path silently falls back to mtime.
fn normalize_exif_datetime(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    match NaiveDateTime::parse_from_str(raw, "%Y:%m:%d %H:%M:%S") {
        Ok(dt) => Some(dt.and_utc().to_rfc3339()),
        // Already ISO, or an unparseable vendor string: pass through and let the
        // domain layer's own fallbacks decide.
        Err(_) => Some(raw.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mo_domain::item::{date_parts, parse_dt};

    #[test]
    fn dms_sign_follows_the_hemisphere_reference() {
        // Sydney: 33°52'10"S 151°12'49"E — latitude must come out negative.
        let lat = dms_to_degrees(33.0, 52.0, 10.0, true);
        let lon = dms_to_degrees(151.0, 12.0, 49.0, false);
        assert!(lat < 0.0, "southern latitude must be negative, got {lat}");
        assert!(
            (lat + 33.86944).abs() < 1e-4,
            "expected -33.86944, got {lat}"
        );
        assert!(lon > 0.0, "eastern longitude stays positive, got {lon}");
        // New York: 40°42'46"N 74°0'22"W — longitude must come out negative.
        assert!(dms_to_degrees(74.0, 0.0, 22.0, true) < 0.0);
        assert!(dms_to_degrees(40.0, 42.0, 46.0, false) > 0.0);
    }

    #[test]
    fn exif_colon_datetime_becomes_parseable_by_the_domain_layer() {
        let normalized = normalize_exif_datetime("2024:03:01 10:00:00").unwrap();
        let dt = parse_dt(Some(&normalized));
        assert!(
            dt.is_some(),
            "EXIF stamp {normalized:?} must parse via mo_domain::parse_dt"
        );
        let (y, m, d) = date_parts(Some(&normalized)).unwrap();
        assert_eq!((y.as_str(), m.as_str(), d.as_str()), ("2024", "03", "01"));
    }

    #[test]
    fn already_iso_stamps_survive_and_blank_ones_do_not() {
        assert_eq!(
            normalize_exif_datetime("2024-03-01T10:00:00+11:00").as_deref(),
            Some("2024-03-01T10:00:00+11:00")
        );
        assert_eq!(normalize_exif_datetime("   "), None);
        assert_eq!(
            normalize_exif_datetime("not a date").as_deref(),
            Some("not a date")
        );
    }
}
