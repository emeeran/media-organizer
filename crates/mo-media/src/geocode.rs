//! Offline reverse geocoder — port of `backend/adapters/geocode.py` (CQ1).
//!
//! Uses the `reverse_geocoder` crate (pure-Rust port of the same GeoNames
//! cities dataset the Python app used). Lazily initialized: the first query
//! builds the k-d tree (~1s); one instance for the app lifetime.

use mo_domain::model::Place;
use reverse_geocoder::{Locations, ReverseGeocoder};
use std::sync::OnceLock;

struct Geo {
    _locations: &'static Locations,
    geocoder: ReverseGeocoder<'static>,
}

pub struct GeocodeAdapter {
    inner: OnceLock<Geo>,
}

impl Default for GeocodeAdapter {
    fn default() -> Self {
        Self {
            inner: OnceLock::new(),
        }
    }
}

impl GeocodeAdapter {
    fn geo(&self) -> &Geo {
        // Leak intentionally: one instance for the process lifetime, built once.
        self.inner.get_or_init(|| {
            let locations: &'static Locations = Box::leak(Box::new(Locations::from_memory()));
            Geo {
                _locations: locations,
                geocoder: ReverseGeocoder::new(locations),
            }
        })
    }
}

impl mo_domain::gateway::Geocoder for GeocodeAdapter {
    fn reverse(&self, latitude: f64, longitude: f64) -> Option<String> {
        let r = self.geo().geocoder.search((latitude, longitude))?;
        Some(format!("{}, {}", r.record.name, r.record.admin1))
    }

    fn reverse_place(&self, latitude: f64, longitude: f64) -> Option<Place> {
        let r = self.geo().geocoder.search((latitude, longitude))?;
        Some(Place {
            city: Some(r.record.name.clone()),
            region: Some(r.record.admin1.clone()),
            country: Some(r.record.cc.clone()),
        })
    }
}
