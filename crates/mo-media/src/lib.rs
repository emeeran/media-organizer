//! Media adapters ported from `backend/adapters/`: EXIF (kamadak-exif),
//! offline reverse geocoding, thumbnails, PNG→JPG conversion.
pub mod geocode;
pub mod metadata;

pub use geocode::GeocodeAdapter;
pub use metadata::ExifMetadataReader;
