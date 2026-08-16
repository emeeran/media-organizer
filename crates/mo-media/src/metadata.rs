//! EXIF metadata reader — port of `backend/adapters/metadata.py` (FR-7).
//!
//! Reads DateTimeOriginal + GPS from JPEG/TIFF (and HEIF when built with the
//! `heif` feature) via kamadak-exif. All fields nullable — absence is normal.

use mo_domain::model::{GeoLocation, MediaKind, MediaMetadata};

pub struct ExifMetadataReader;

impl Default for ExifMetadataReader {
    fn default() -> Self {
        Self
    }
}

impl mo_domain::gateway::MetadataReader for ExifMetadataReader {
    fn read(&self, path: &str, _media_kind: MediaKind) -> MediaMetadata {
        let mut meta = MediaMetadata {
            size_bytes: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
            mtime: std::fs::metadata(path)
                .ok()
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
                    .map(|f| f.display_value().to_string());
                meta.geo = parse_gps(&exif);
            }
        }
        meta
    }
}

fn parse_gps(exif: &exif::Exif) -> GeoLocation {
    let lat = get_gps_coord(exif, exif::Tag::GPSLatitude);
    let lon = get_gps_coord(exif, exif::Tag::GPSLongitude);
    GeoLocation {
        latitude: lat,
        longitude: lon,
    }
}

fn get_gps_coord(exif: &exif::Exif, tag: exif::Tag) -> Option<f64> {
    let field = exif.get_field(tag, exif::In::PRIMARY)?;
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
    Some(deg + min / 60.0 + sec / 3600.0)
}
