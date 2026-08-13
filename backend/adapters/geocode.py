from __future__ import annotations

import threading
from math import asin, cos, radians, sin
from typing import Any

from domain.model import Place


def _haversine_km(lat1: float, lon1: float, lat2: float, lon2: float) -> float:
    """Great-circle distance in km (coarse; sufficient for the allowlist cap)."""
    d_lat = radians(lat1 - lat2)
    d_lon = radians(lon1 - lon2)
    a = sin(d_lat / 2) ** 2 + cos(radians(lat1)) * cos(radians(lat2)) * sin(d_lon / 2) ** 2
    return 2 * asin(min(1.0, a**0.5)) * 6371.0


class OfflineGeocoder:
    """Offline reverse geocoder (CQ1, NFR-6/NFR-7).

    Backed by the bundled ``reverse_geocoder`` dataset (geonames cities — no
    download, no network call ever made, NFR-7). Returns a ``Place``
    (city + region/admin1 + country) or ``None`` when the nearest city is farther
    than ``MAX_DISTANCE_KM`` (so far-from-anything points resolve to the
    ``_unknown_location`` bucket, FR-19 AC2, rather than a fabricated place).

    The reverse_geocoder import (which pulls scipy) and the ~1s geonames-CSV
    KDTree build are **deferred to first use** — startup pays nothing unless a
    run actually geocodes (ByLocation / rename-by-location). Thread-safe.
    """

    MAX_DISTANCE_KM = 50.0

    def __init__(self) -> None:
        self._geocoder: Any = None
        self._lock = threading.Lock()

    def _resolve(self) -> Any:
        """Import + build the reverse_geocoder KDTree on first use (once)."""
        if self._geocoder is None:
            with self._lock:
                if self._geocoder is None:
                    import reverse_geocoder as _rg  # heavy: pulls scipy + CSV

                    self._geocoder = _rg.RGeocoder(verbose=False)
        return self._geocoder

    def reverse_place(self, latitude: float, longitude: float) -> Place | None:
        result = self._resolve().query([(latitude, longitude)])[0]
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
