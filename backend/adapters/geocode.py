from __future__ import annotations


class BundledGeocoder:
    """Offline reverse geocoder (CQ1, NFR-6/NFR-7). Ships a tiny built-in dataset.

    Returns a sanitized city-level place name or ``None`` when no nearby city is
    known (callers then bucket under ``_unknown_location`` — FR-19 AC2). No network
    call is ever made (NFR-7).
    """

    # Small reference dataset: (lat, lon, place). Distances are coarse haversine.
    _CITIES: list[tuple[float, float, str]] = [
        (40.7128, -74.0060, "New York"),
        (51.5074, -0.1278, "London"),
        (35.6895, 139.6917, "Tokyo"),
        (-33.8688, 151.2093, "Sydney"),
        (37.7749, -122.4194, "San Francisco"),
        (48.8566, 2.3522, "Paris"),
        (52.5200, 13.4050, "Berlin"),
        (1.3521, 103.8198, "Singapore"),
    ]

    def reverse(self, latitude: float, longitude: float) -> str | None:
        from math import asin, cos, radians, sin

        best: tuple[float, str] | None = None
        for lat, lon, name in self._CITIES:
            d_lat = radians(lat - latitude)
            d_lon = radians(lon - longitude)
            a = (
                sin(d_lat / 2) ** 2
                + cos(radians(latitude)) * cos(radians(lat)) * sin(d_lon / 2) ** 2
            )
            d = 2 * asin(min(1.0, (a) ** 0.5)) * 6371.0
            if best is None or d < best[0]:
                best = (d, name)
        if best is None or best[0] > 50.0:  # > 50 km → unknown
            return None
        return best[1]
