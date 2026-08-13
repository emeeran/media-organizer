"""Organization path-scheme tests — FR-17, FR-18, FR-19, FR-20, FR-21.

SPEC §8.3: ``organize_destination`` computes the retained-file destination
directory. ByDate buckets on the local civil date (A7); ByLocation uses the
bundled offline geocoder (A8, NFR-6); InPlace leaves files where they are.
Also covers path-segment sanitization (NFR-11) and the rooting invariant (FR-5).
"""

from __future__ import annotations

from pathlib import Path

from adapters.geocode import OfflineGeocoder
from domain.model import DateGranularity, OrganizationMode
from domain.organization import is_within, organize_destination, sanitize_segment

ROOT = Path("/library")
GEO = OfflineGeocoder()


def _dest(item, mode, granularity=DateGranularity.MONTH):
    return organize_destination(item, ROOT, mode, granularity, GEO)


# --- FR-20 / FR-21: InPlace ------------------------------------------------ #


def test_inplace_keeps_parent_directory_fr20(make_item):
    """FR-20 AC: InPlace leaves a retained file exactly where it is."""
    item = make_item("/library/sub/a.jpg", key="k")
    dest = _dest(item, OrganizationMode.IN_PLACE)
    assert dest == Path("/library/sub")


# --- FR-18 / A7: ByDate ---------------------------------------------------- #


def test_bydate_month_default_fr18(make_item):
    """FR-18 AC: capture 2026-03-15, month granularity → 2026/2026-03."""
    item = make_item("/library/a.jpg", key="k", capture="2026-03-15T10:00:00")
    dest = _dest(item, OrganizationMode.BY_DATE)
    assert dest == ROOT / "2026" / "2026-03"


def test_bydate_year_granularity_fr18(make_item):
    """FR-18: year granularity → <root>/<YYYY>/."""
    item = make_item("/library/a.jpg", key="k", capture="2026-03-15T10:00:00")
    dest = _dest(item, OrganizationMode.BY_DATE, DateGranularity.YEAR)
    assert dest == ROOT / "2026"


def test_bydate_day_granularity_fr18(make_item):
    """FR-18: day granularity → <root>/<YYYY>/<YYYY>-<MM>/<YYYY>-<MM>-<DD>/."""
    item = make_item("/library/a.jpg", key="k", capture="2026-03-15T10:00:00")
    dest = _dest(item, OrganizationMode.BY_DATE, DateGranularity.DAY)
    assert dest == ROOT / "2026" / "2026-03" / "2026-03-15"


def test_bydate_uses_mtime_when_capture_absent_fr18(make_item):
    """FR-18 / A2/A3: capture absent → mtime fallback for the civil date."""
    item = make_item("/library/a.jpg", key="k", capture=None, mtime="2025-12-05T09:00:00")
    dest = _dest(item, OrganizationMode.BY_DATE)
    assert dest == ROOT / "2025" / "2025-12"


def test_bydate_unknown_when_no_date_fr18(make_item):
    """FR-18: missing metadata is never fabricated → _unknown_date bucket."""
    item = make_item("/library/a.jpg", key="k", capture=None, mtime=None)
    dest = _dest(item, OrganizationMode.BY_DATE)
    assert dest == ROOT / "_unknown_date"


# --- FR-19 / A8 / NFR-6: ByLocation --------------------------------------- #


def test_bylocation_known_city_fr19_ac1(make_item):
    """FR-19 AC1: GPS near a known city → <root>/<sanitized place>/."""
    item = make_item("/library/a.jpg", key="k", lat=40.7128, lon=-74.0060)  # NYC
    dest = _dest(item, OrganizationMode.BY_LOCATION)
    assert dest == ROOT / "New York City"


def test_bylocation_no_gps_unknown_bucket_fr19_ac2(make_item):
    """FR-19 AC2: no GPS → <root>/_unknown_location/."""
    item = make_item("/library/a.jpg", key="k", lat=None, lon=None)
    dest = _dest(item, OrganizationMode.BY_LOCATION)
    assert dest == ROOT / "_unknown_location"


def test_bylocation_far_from_any_city_is_unknown_fr19(make_item):
    """FR-19: GPS > 50 km from every bundled city → _unknown_location."""
    item = make_item("/library/a.jpg", key="k", lat=0.0, lon=0.0)  # mid-ocean
    dest = _dest(item, OrganizationMode.BY_LOCATION)
    assert dest == ROOT / "_unknown_location"


def test_geocoder_is_offline_nfr6_nfr7():
    """NFR-6/NFR-7: the bundled geocoder resolves with no network call."""
    assert GEO.reverse(51.5074, -0.1278) == "London"
    assert GEO.reverse(35.6895, 139.6917) == "Tokyo"
    # A point far from all cities resolves to None (no fabricated place).
    assert GEO.reverse(-80.0, -170.0) is None


# --- NFR-11: path-segment sanitization ------------------------------------ #


def test_sanitize_segment_strips_unsafe_chars_nfr11():
    """NFR-11: place names are made OS-safe path segments."""
    assert sanitize_segment("New York") == "New York"
    # Path separators / colons / control chars become underscores.
    assert "/" not in sanitize_segment("a/b:c")
    assert sanitize_segment("   ") == "unknown"  # never an empty segment


# --- FR-5 / §12: rooting invariant ---------------------------------------- #


def test_is_within_descendant_and_outside_fr5(tmp_path):
    """FR-5: a child resolves under root; an outside path does not."""
    root = tmp_path / "tree"
    root.mkdir()
    inside = root / "sub" / "a.jpg"
    inside.parent.mkdir(parents=True)
    inside.write_text("x")
    outside = tmp_path / "elsewhere"
    outside.mkdir()
    assert is_within(inside, root) is True
    assert is_within(root, root) is True  # root itself counts
    assert is_within(outside, root) is False
