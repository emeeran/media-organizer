from __future__ import annotations

from math import asin, cos, radians, sin

import reverse_geocoder as _rg

from domain.model import Place


def _haversine_km(lat1: float, lon1: float, lat2: float, lon2: float) -> float:
    """Great-circle distance in km (coarse; sufficient for the allowlist cap)."""
    d_lat = radians(lat1 - lat2)
    d_lon = radians(lon1 - lon2)
    a = sin(d_lat / 2) ** 2 + cos(radians(lat1)) * cos(radians(lat2)) * sin(d_lon / 2) ** 2
    return 2 * asin(min(1.0, a**0.5)) * 6371.0


class OfflineGeocoder:
    """Offline reverse geocoder (CQ1, NFR-6/NFR-7).

    Backed by the bundled ``reverse_geocoder`` dataset (geonames cities, shipped
    in the package — no download, no network call ever made, NFR-7). Returns a
    ``Place`` (city + region/admin1 + country) or ``None`` when the nearest city
    is farther than ``MAX_DISTANCE_KM`` away, so far-from-anything points resolve
    to the ``_unknown_location`` bucket (FR-19 AC2) rather than a fabricated place.
    """

    MAX_DISTANCE_KM = 50.0

    def __init__(self) -> None:
        # verbose=False suppresses the one-time "Loading formatted geocoded file…" print.
        self._geocoder = _rg.RGeocoder(verbose=False)

    def reverse_place(self, latitude: float, longitude: float) -> Place | None:
        result = self._geocoder.query([(latitude, longitude)])[0]
        if (
            _haversine_km(latitude, longitude, float(result["lat"]), float(result["lon"]))
            > self.MAX_DISTANCE_KM
        ):
            return None
        return Place(
            city=result["name"] or None,
            region=result["admin1"] or None,
            country=result["cc"] or None,
        )

    def reverse(self, latitude: float, longitude: float) -> str | None:
        """City-level place name (back-compat for the ByLocation folder mode)."""
        place = self.reverse_place(latitude, longitude)
        return place.city if place else None
