"""Tests for the perf/UX batch changes: lazy OfflineGeocoder, thumbnail cache key,
parallel `_gather` ordering, read-only /settings, and the cancel flag."""

from __future__ import annotations

from pathlib import Path

from adapters.geocode import OfflineGeocoder
from api.media import _cache_path


def test_offline_geocoder_is_lazy():
    """The reverse_geocoder KDTree (scipy + CSV) is NOT built at construction —
    only on first reverse_place() — so startup pays nothing unless geocoding runs."""
    geo = OfflineGeocoder()
    assert geo._geocoder is None  # not loaded yet
    geo.reverse_place(40.7128, -74.0060)  # first use triggers the load
    assert geo._geocoder is not None


def test_thumbnail_cache_key_is_deterministic_and_mtime_sensitive():
    """Cache path is stable for identical inputs, but changes with mtime or size."""

    class _Settings:
        history_db_path = Path("/tmp/mo-home/history.db")

    resolved = Path("/library/a.jpg")
    a = _cache_path(_Settings, resolved, 1000.0, 256)
    b = _cache_path(_Settings, resolved, 1000.0, 256)
    diff_mtime = _cache_path(_Settings, resolved, 2000.0, 256)
    diff_size = _cache_path(_Settings, resolved, 1000.0, 128)

    assert a == b  # deterministic
    assert a != diff_mtime  # source changed → regenerate (no stale thumb)
    assert a != diff_size  # different requested size → separate entry
    assert a.parent.name == "thumbs"  # lives under a thumbs/ dir
    assert a.suffix == ".jpg"


def test_gather_preserves_order_through_parallelism(stores, os_gateway, fixed_clock):
    """`_gather` runs work in parallel but returns results in input order, with
    None placeholders for skipped items (#3)."""
    from config import load_settings
    from infra.jobs import JobManager, RunSnapshot, RunState

    jm = JobManager(load_settings(), stores, os_gateway, OfflineGeocoder(), fixed_clock)
    snap = RunSnapshot(run_id="t", source_tree="/")
    out = jm._gather(
        snap,
        RunState.SCANNING,
        5,
        [1, 2, 3, 4, 5],
        lambda x: None if x == 3 else x * 2,
        "x",
    )
    assert out == [2, 4, None, 8, 10]


def test_settings_endpoint_exposes_allowed_roots(client):
    """GET /settings returns the live runtime config (read-only) for the UI (#18)."""
    resp = client.get("/settings")
    assert resp.status_code == 200
    d = resp.json()
    assert isinstance(d["allowed_roots"], list)
    assert d["thumbnail_size"] > 0
    assert "history_db_path" in d


def test_cancel_unknown_run_returns_false(stores, os_gateway, fixed_clock):
    """Cancel is best-effort: an unknown run returns False (#12)."""
    from config import load_settings
    from infra.jobs import JobManager

    jm = JobManager(load_settings(), stores, os_gateway, OfflineGeocoder(), fixed_clock)
    assert jm.cancel("does-not-exist") is False
